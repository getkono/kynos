//! Driving a router in-process, without a socket.
//!
//! The client also checks that the responses a test observed match what the
//! description promises, so a suite exercising every operation proves the
//! document truthful — see [`TestClient::assert_conformance`]. Where the
//! declared responses need several differently built services to produce, a
//! [`Coverage`] shared between their clients checks them together, for
//! coverage and for conformance.

mod body;
mod conformance;
#[cfg(feature = "cookie")]
pub mod cookie;
pub mod document;
#[cfg(feature = "multipart")]
pub mod multipart;
mod rejections;
pub mod view;

#[cfg(test)]
mod tests;

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use bytes::{Bytes, BytesMut};
use http_body_util::BodyExt;
use kynos_openapi::{
    Document, Method, OperationAt, StatusPattern,
    model::body::mime_names::APPLICATION_PROBLEM_JSON as PROBLEM_JSON,
};
use serde_json::{Map, Value};

#[cfg(all(feature = "server", feature = "http1"))]
use crate::server::connection::test_client::Stalled;
use crate::{
    extract::connection::Connection,
    http::{
        HeaderMap, HeaderName, HeaderValue, Method as HttpMethod, Request, Response, StatusCode,
        Uri, body::Body,
    },
    router::service::Service,
    test::{
        body::{Framed, RequestBody},
        conformance::{conformance, declared_keys, declared_response, matched_template},
    },
};

/// One response, as it was received, with the request target; the template is
/// matched against the description when an assertion runs.
#[derive(Clone, Debug)]
struct Observed {
    method: HttpMethod,
    /// The target as the test wrote it, for reporting.
    target: String,
    /// The target the service routed, which the template is matched by.
    uri: Uri,
    status: StatusCode,
    headers: HeaderMap,
    /// The whole body, or `None` while a [`TestStream`] has not read to its
    /// end, which it never will once dropped.
    body: Option<Bytes>,
}

/// Sends requests to a [`Service`] directly, through a configured
/// [`Server`](crate::server::Server) with
/// [`through_server`](Self::through_server), or to a spawned one over its
/// listener with [`connect`](Self::connect).
#[derive(Debug)]
pub struct TestClient<C> {
    transport: Transport<C>,
    /// Behind a lock because [`TestRequest::send`] borrows the client shared.
    observed: Mutex<Vec<Observed>>,
    /// Where every exchange is also recorded, when the client shares one.
    coverage: Option<Arc<Mutex<Vec<Exchange>>>>,
    /// The peer every request starts from.
    peer: Option<std::net::SocketAddr>,
    /// The fields every request starts from.
    headers: HeaderMap,
    /// The cookies every request sends beside its own, by name.
    cookies: Vec<(String, String)>,
    /// What a problem type with no scheme is joined to, for every response.
    problem_base: Option<Arc<str>>,
    /// Whether each response is checked for conformance as it arrives.
    strict: bool,
    /// What [`Transport::Direct`] holds a request body to between frames.
    #[cfg(feature = "server")]
    request_body_idle_timeout: IdleTimeout,
}

/// What a [`TestClient`] holds a request body to between frames.
#[cfg(feature = "server")]
#[derive(Clone, Copy, Debug)]
enum IdleTimeout {
    /// A server's default, and a moment for a
    /// [`stalled_body`](TestRequest::stalled_body).
    Default,
    /// What [`TestClient::with_request_body_idle_timeout`] set, for every
    /// body.
    Set(Option<std::time::Duration>),
}

impl<C> TestClient<C> {
    /// Wraps a built service.
    ///
    /// Every request arrives on a connection from the peer
    /// [`with_peer`](Self::with_peer) documents, as a served one does, so
    /// the extractors reading a peer read the same one whichever transport
    /// a test is moved to. With the `server` feature, every request body is held to the idle
    /// timeout a server holds it to,
    /// [`Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT`](crate::server::Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT),
    /// unless [`with_request_body_idle_timeout`](Self::with_request_body_idle_timeout)
    /// says otherwise.
    #[must_use]
    pub fn new(service: Service<C>) -> Self {
        Self::over(Transport::Direct(Box::new(service)))
    }

    fn over(transport: Transport<C>) -> Self {
        Self {
            transport,
            observed: Mutex::new(Vec::new()),
            coverage: None,
            peer: None,
            headers: HeaderMap::new(),
            cookies: Vec::new(),
            problem_base: None,
            strict: false,
            #[cfg(feature = "server")]
            request_body_idle_timeout: IdleTimeout::Default,
        }
    }

    /// Checks each response for conformance as it arrives, as
    /// [`assert_conformance`](Self::assert_conformance) checks every one, and
    /// panics at the request that received it, naming the exchange, so no
    /// test needs to remember the assertion and a failure points at the
    /// request that caused it.
    ///
    /// [`send`](TestRequest::send) checks the whole response.
    /// [`send_streaming`](TestRequest::send_streaming) checks its status and
    /// fields as the head arrives, and its body once the stream reads it to
    /// its end; a stream dropped before then has its body checked by
    /// nothing, as `assert_conformance` would not check it either. Every
    /// exchange is still recorded, so the client's and a shared
    /// [`Coverage`]'s own assertions read it as before.
    ///
    /// Until this is called, a client only records, so a test can inspect a
    /// response the description does not declare.
    ///
    /// ```
    /// # async fn run(service: kynos::router::service::Service<()>) {
    /// use kynos::test::TestClient;
    ///
    /// let client = TestClient::new(service).strict();
    /// // Panics here if the response is not one the description declares.
    /// client.get("/health").send().await;
    /// # }
    /// ```
    #[must_use]
    pub fn strict(mut self) -> Self {
        self.strict = true;
        self
    }

    /// The description a strict client checks each response against, or
    /// `None` for one that only records.
    fn checked_against(&self) -> Option<&Document> {
        self.strict.then(|| self.openapi())
    }

    /// Holds every request body to `timeout` between frames, as a server
    /// built with
    /// [`Server::request_body_idle_timeout(timeout)`](crate::server::Server::request_body_idle_timeout)
    /// does, so a stalled body is answered by whichever bound that server
    /// would answer it with. `None` holds it to nothing, leaving the
    /// operation's own bounds to answer.
    ///
    /// Until this is called, a body is held to
    /// [`Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT`](crate::server::Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT),
    /// and a [`stalled_body`](TestRequest::stalled_body) to a millisecond;
    /// once it is, `timeout` holds both. A second call replaces the first.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use kynos::{Router, test::TestClient};
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let service = Router::<()>::new().build(())?;
    /// // As served by a server whose bodies have no idle timeout.
    /// let client = TestClient::new(service).with_request_body_idle_timeout(None);
    /// # let _ = client.with_request_body_idle_timeout(Some(Duration::from_secs(5)));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `timeout` is `Some(Duration::ZERO)`, which a server
    /// refuses too, and on a client built
    /// [`through_server`](Self::through_server) or
    /// [`connect`](Self::connect), whose server's own setting holds its
    /// bodies.
    #[cfg(feature = "server")]
    #[must_use]
    #[track_caller]
    pub fn with_request_body_idle_timeout(mut self, timeout: Option<std::time::Duration>) -> Self {
        if let Some(built) = self.transport.served_by() {
            panic!(
                "a client built `{built}` holds a body to its server's \
                 `request_body_idle_timeout`; set it there"
            );
        }
        if let Err(error) = crate::server::request_body::validate_request_body_idle_timeout(timeout)
        {
            panic!("{error}");
        }
        self.request_body_idle_timeout = IdleTimeout::Set(timeout);
        self
    }

    /// The idle timeout [`Transport::Direct`] holds a request's body to.
    /// `stalled` says the body is
    /// [`stalled_body`](TestRequest::stalled_body)'s.
    #[cfg(feature = "server")]
    fn request_body_idle_limit(&self, stalled: bool) -> Option<std::time::Duration> {
        match self.request_body_idle_timeout {
            IdleTimeout::Set(timeout) => timeout,
            IdleTimeout::Default if stalled => Some(STALLED_BODY_IDLE_TIMEOUT),
            IdleTimeout::Default => Some(crate::server::Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT),
        }
    }

    /// The description the answering service serves, which this client's
    /// own assertions read: the document to give a [`Coverage`] assertion
    /// without building the router a second time.
    ///
    /// ```
    /// use kynos::{Router, test::{Coverage, TestClient}};
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let coverage = Coverage::new();
    /// let client = TestClient::new(Router::<()>::new().build(())?).with_coverage(&coverage);
    /// // ... exercise the client, then:
    /// coverage.assert_declared_responses_covered(client.openapi());
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn openapi(&self) -> &Document {
        self.service().openapi()
    }

    /// The service that answers, whose description assertions read.
    fn service(&self) -> &Service<C> {
        match &self.transport {
            Transport::Direct(service) => service,
            #[cfg(feature = "server")]
            Transport::Served { server, .. } => server.served(),
            #[cfg(feature = "server")]
            Transport::Connected { service, .. } => service,
        }
    }

    /// Panics, naming `setter`, on a client built
    /// [`connect`](Self::connect), whose requests leave from their own
    /// socket's address.
    #[cfg(feature = "server")]
    #[track_caller]
    fn refuse_peer_over_a_socket(&self, setter: &str) {
        if let Transport::Connected { .. } = self.transport {
            panic!(
                "a client built `connect` sends from its own socket's address, \
                 which `{setter}` cannot set; use `through_server` to test a peer"
            );
        }
    }

    /// Records every response this client receives into `coverage` as well.
    ///
    /// The client's own assertions still read only what it received; the
    /// shared record is read by [`Coverage`]'s own: coverage, such as
    /// [`Coverage::assert_covered`], and conformance,
    /// [`Coverage::assert_conformance`].
    /// A second call replaces the first.
    #[must_use]
    pub fn with_coverage(mut self, coverage: &Coverage) -> Self {
        self.coverage = Some(Arc::clone(&coverage.exchanges));
        self
    }

    /// Sends every request from `peer`, unless the request sets its own with
    /// [`TestRequest::peer`].
    ///
    /// For a service every request of a suite reaches through the same
    /// client address: a rate limiter keyed by client, or a trusted-proxy
    /// policy. A second call replaces the first.
    ///
    /// Until this is called, a request a client built [`new`](Self::new) or
    /// [`through_server`](Self::through_server) sends comes from
    /// `127.0.0.1:0`, over a connection whose local address is `127.0.0.1:0`
    /// too: the loopback a request [`connect`](Self::connect) sends comes
    /// from, so a test reads the same client whichever transport carries it.
    /// Either way the request arrived on a connection:
    /// [`Connection::is_in_process`](crate::extract::connection::Connection::is_in_process)
    /// is `false`, and a trusted-proxy policy trusting loopback reads its
    /// forwarding fields.
    ///
    /// # Panics
    ///
    /// Panics on a client built [`connect`](Self::connect), whose requests
    /// leave from their own socket's address.
    #[must_use]
    #[track_caller]
    pub fn with_peer(mut self, peer: std::net::SocketAddr) -> Self {
        #[cfg(feature = "server")]
        self.refuse_peer_over_a_socket("with_peer");
        self.peer = Some(peer);
        self
    }

    /// Sends the field `name: value` on every request, unless the request
    /// sets a field of the same name itself.
    ///
    /// A request's own field replaces the default whole, whichever setter
    /// wrote it: [`TestRequest::header`], [`bearer`](TestRequest::bearer) for
    /// `Authorization`, a body's `Content-Type`, or the `Cookie` field
    /// [`cookie`](TestRequest::cookie) assembles. A second call naming the
    /// same field replaces the first. A default cookie that a request's own
    /// cookies should join rather than replace is
    /// [`with_default_cookie`](Self::with_default_cookie).
    ///
    /// # Panics
    ///
    /// Panics when `name` or `value` is not one HTTP can carry, and when
    /// `name` is `Cookie` on a client given a
    /// [`with_default_cookie`](Self::with_default_cookie), whose cookies the
    /// field would silently replace.
    #[must_use]
    #[track_caller]
    pub fn with_default_header(mut self, name: &str, value: &str) -> Self {
        let (name, value) = field(name, value);
        assert!(
            name != crate::http::header::COOKIE || self.cookies.is_empty(),
            "a `Cookie` default header would replace the client's `with_default_cookie`s; \
             give the client each cookie by `with_default_cookie` instead"
        );
        self.headers.insert(name, value);
        self
    }

    /// Sends the cookie `name=value` on every request, beside the request's
    /// own [`cookie`](TestRequest::cookie)s.
    ///
    /// The cookies join one `Cookie` field (RFC 6265 section 5.4), the
    /// client's first, in the order they were given. A request's own cookie
    /// of the same name is sent instead of the client's, so a signed-in
    /// client can still send one request as another user. A second call
    /// naming the same cookie replaces the first. A request that writes the
    /// `Cookie` field itself, through [`TestRequest::header`], sends that
    /// field and none of these.
    ///
    /// ```
    /// # async fn run(service: kynos::router::service::Service<()>) {
    /// use kynos::test::TestClient;
    ///
    /// let client = TestClient::new(service).with_default_cookie("session", "abc123");
    /// // Sends `Cookie: session=abc123; theme=dark`.
    /// client.get("/me").cookie("theme", "dark").send().await;
    /// // Sends `Cookie: session=other`.
    /// client.get("/me").cookie("session", "other").send().await;
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `name=value` is not a header value, and on a client given
    /// a `Cookie` [`with_default_header`](Self::with_default_header), which
    /// these would silently replace.
    #[must_use]
    #[track_caller]
    pub fn with_default_cookie(mut self, name: &str, value: &str) -> Self {
        assert!(
            !self.headers.contains_key(crate::http::header::COOKIE),
            "`with_default_cookie` would replace the client's `Cookie` default header; \
             give the client each cookie by `with_default_cookie` instead"
        );
        let pair = format!("{name}={value}");
        assert!(
            HeaderValue::from_str(&pair).is_ok(),
            "`{pair}` is not a header value"
        );
        match self.cookies.iter_mut().find(|(set, _)| set == name) {
            Some((_, set)) => value.clone_into(set),
            None => self.cookies.push((name.to_owned(), value.to_owned())),
        }
        self
    }

    /// Joins `base` to every problem type given to
    /// [`TestResponse::assert_problem`] and
    /// [`TestResponse::assert_problem_type`] as a slug, one with no URI
    /// scheme, so an API whose types share one prefix names each by its
    /// slug. A type with a scheme, `about:blank` or a full URI, is compared
    /// as given. A second call replaces the first.
    ///
    /// `base` and the slug are joined verbatim, as
    /// [`problem_type!`](crate::problem_type) joins them, so the base is the
    /// string the application's [`problem_base!`](crate::problem_base)
    /// declares, its trailing `/` included.
    ///
    /// ```
    /// # async fn run(service: kynos::router::service::Service<()>) {
    /// use kynos::test::TestClient;
    ///
    /// let client = TestClient::new(service).with_problem_base("https://errors.example.com/");
    /// // Compared against `https://errors.example.com/insufficient-scope`.
    /// client
    ///     .get("/admin")
    ///     .send()
    ///     .await
    ///     .assert_problem(403, "insufficient-scope");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `base` has no URI scheme (RFC 3986 section 3.1), so that
    /// no type it is joined to could be absolute.
    #[must_use]
    #[track_caller]
    pub fn with_problem_base(mut self, base: &str) -> Self {
        assert!(
            has_scheme(base),
            "`{base}` is not a problem base: one begins with a URI scheme, as \
             `https://errors.example.com/` does"
        );
        self.problem_base = Some(Arc::from(base));
        self
    }

    /// Begins a `GET` request.
    #[must_use]
    pub fn get(&self, path: &str) -> TestRequest<'_, C> {
        self.request(HttpMethod::GET, path)
    }

    /// Begins a `POST` request.
    #[must_use]
    pub fn post(&self, path: &str) -> TestRequest<'_, C> {
        self.request(HttpMethod::POST, path)
    }

    /// Begins a `PUT` request.
    #[must_use]
    pub fn put(&self, path: &str) -> TestRequest<'_, C> {
        self.request(HttpMethod::PUT, path)
    }

    /// Begins a `PATCH` request.
    #[must_use]
    pub fn patch(&self, path: &str) -> TestRequest<'_, C> {
        self.request(HttpMethod::PATCH, path)
    }

    /// Begins a `DELETE` request.
    #[must_use]
    pub fn delete(&self, path: &str) -> TestRequest<'_, C> {
        self.request(HttpMethod::DELETE, path)
    }

    /// Begins a `HEAD` request.
    #[must_use]
    pub fn head(&self, path: &str) -> TestRequest<'_, C> {
        self.request(HttpMethod::HEAD, path)
    }

    /// Begins an `OPTIONS` request.
    #[must_use]
    pub fn options(&self, path: &str) -> TestRequest<'_, C> {
        self.request(HttpMethod::OPTIONS, path)
    }

    /// Begins a `TRACE` request.
    #[must_use]
    pub fn trace(&self, path: &str) -> TestRequest<'_, C> {
        self.request(HttpMethod::TRACE, path)
    }

    /// Begins a `QUERY` request.
    ///
    /// The method `#[kynos::query]` registers. Behind `openapi32`, the only
    /// build that can route `QUERY`; [`method`](Self::method) still sends it
    /// in any build.
    #[cfg(feature = "openapi32")]
    #[must_use]
    pub fn query(&self, path: &str) -> TestRequest<'_, C> {
        self.request(
            HttpMethod::from_bytes(b"QUERY").expect("`QUERY` is a method token"),
            path,
        )
    }

    /// Begins a request with any method, given as a
    /// [`Method`](crate::http::Method) or by its name.
    ///
    /// For a method Kynos routes that this type has no shortcut for, and for
    /// a table of cases that names each method as text.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// use kynos::http::Method;
    ///
    /// for (method, path, status) in [("GET", "/v1/status", 200), ("DELETE", "/v1/status", 405)] {
    ///     client.method(method, path).send().await.assert_status(status);
    /// }
    /// client.method(Method::PUT, "/v1/status").send().await;
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics as [`IntoMethod::into_method`] does: when a name is not a
    /// method token, or spells a method RFC 9110 registers in another case.
    #[must_use]
    #[track_caller]
    pub fn method(&self, method: impl IntoMethod, path: &str) -> TestRequest<'_, C> {
        self.request(method.into_method(), path)
    }

    fn request(&self, method: HttpMethod, path: &str) -> TestRequest<'_, C> {
        self.begin(method, path.to_owned(), self.headers.clone(), self.peer)
    }

    /// Begins a request to `target`, starting from `headers` and `peer`.
    fn begin(
        &self,
        method: HttpMethod,
        target: String,
        headers: HeaderMap,
        peer: Option<std::net::SocketAddr>,
    ) -> TestRequest<'_, C> {
        TestRequest {
            client: self,
            method,
            path: target,
            headers,
            body: RequestBody::Whole(Bytes::new()),
            content_length: None,
            peer,
            cookies: Vec::new(),
        }
    }

    /// Begins a [`ClientView`](view::ClientView) of this client: requests
    /// sent through it reach this client's transport and records, under the
    /// defaults the view adds to this client's own.
    ///
    /// For what a client cannot be given as it is built: a credential a
    /// login request through it mints, or two users' credentials
    /// interleaved in one test.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// let token = client.post("/login").send().await.text().to_owned();
    /// let user = client.view().bearer(&token);
    /// user.get("/me").send().await.assert_status(200);
    /// # }
    /// ```
    #[must_use]
    pub fn view(&self) -> view::ClientView<'_, C> {
        view::ClientView::of(self)
    }

    /// Begins a [`ClientView`](view::ClientView) of this client mounted at
    /// `prefix`, as [`view().at(prefix)`](view::ClientView::at) does, so a
    /// suite names its API's mount prefix once.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// let api = client.at("/api/v1");
    /// // Requests `/api/v1/reports`.
    /// api.get("/reports").send().await;
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics as [`ClientView::at`](view::ClientView::at) does.
    #[must_use]
    #[track_caller]
    pub fn at(&self, prefix: &str) -> view::ClientView<'_, C> {
        self.view().at(prefix)
    }

    /// Records one exchange as its head arrived, into the shared coverage
    /// too, and returns where it was filed in each, for a [`TestStream`] to
    /// file the body under once it ends.
    fn record(
        &self,
        method: &HttpMethod,
        target: &str,
        uri: Uri,
        parts: &::http::response::Parts,
        body: Option<Bytes>,
    ) -> (usize, Option<usize>) {
        let observed = Observed {
            method: method.clone(),
            target: target.to_owned(),
            uri,
            status: parts.status,
            headers: parts.headers.clone(),
            body,
        };
        let shared = self
            .coverage
            .as_ref()
            .map(|coverage| push(coverage, Exchange::Received(observed.clone())));

        let mut recorded = self.recorded();
        recorded.push(observed);
        (recorded.len() - 1, shared)
    }

    /// Reads back what has been observed so far.
    #[track_caller]
    fn recorded(&self) -> std::sync::MutexGuard<'_, Vec<Observed>> {
        self.observed
            .lock()
            .expect("a test client whose recorder panicked cannot be asserted on")
    }

    /// Asserts that every response this client has seen conforms to the
    /// description.
    ///
    /// Each observed response is checked against the `Responses` entry for its
    /// operation and status: that the status is declared at all, that the body
    /// validates against the declared schema, and that every declared required
    /// header was sent.
    ///
    /// A body or a `Content-Type` arriving under a response that declares no
    /// representation is reported too.
    ///
    /// A `HEAD` is checked against the operation that answered it: its own
    /// `head`, or the `get` of a path declaring none. It carries no content,
    /// so only its `Content-Type` is held to the declared representation.
    ///
    /// # Panics
    ///
    /// Panics listing every response that did not conform.
    #[track_caller]
    pub fn assert_conformance(&self) {
        assert_conforms(self.openapi(), self.recorded().iter());
    }

    /// Asserts that every declared response was exercised at least once.
    ///
    /// Coverage over the *contract* rather than over the code: it finds the 409
    /// that the description promises and no test has ever produced. A `HEAD`
    /// answered by a path's `get` does not count toward that operation.
    ///
    /// # Panics
    ///
    /// Panics listing every declared response that was never seen.
    #[track_caller]
    pub fn assert_declared_responses_covered(&self) {
        let recorded = self.recorded();
        assert_covered(
            self.openapi(),
            |_| true,
            recorded
                .iter()
                .map(|record| (&record.method, &record.uri, record.status)),
            &[],
        );
    }

    /// Sends one request for each body refusal the operation `template`
    /// targets declares, each begun by `template`, and asserts each is
    /// answered with that refusal as a problem the description declares.
    ///
    /// The operation is the one the description serves for the template's
    /// method and target, and its `requestBody` decides each body; the
    /// template's own fields, a credential among them, reach every request,
    /// and its body is replaced. Of the five refusals an operation reading a
    /// body declares, each one this operation declares is sent, in this
    /// order:
    ///
    /// | Status | Request |
    /// | --- | --- |
    /// | 415 | a media type no `requestBody` key covers, or, where `*/*` covers every one, a declared one under a content coding nothing decodes |
    /// | 400 | malformed JSON |
    /// | 413 | a body declaring no length and never ending, so the operation's own limit, whatever covers it, stops the read one octet past it |
    /// | 408 | with the `server` feature, a `stalled_body`, held to the idle timeout every stalled body this client sends is |
    /// | 422 | well-formed JSON the declared schema refuses, or the test's own body, by [`assert_body_rejections_violating`](Self::assert_body_rejections_violating) |
    ///
    /// The 400 and 422 are sent only where the `requestBody` declares JSON,
    /// `application/json` or a `+json` type, the one format whose malformed
    /// and schema-violating bodies hold for every operation; the others are
    /// sent under the first JSON key, else the first key. The 422's body is
    /// the first of `true`, `"kynos"`, `0`, `[]`, `{}` and `null` the
    /// declared schema refuses.
    ///
    /// Each response is asserted as
    /// [`assert_problem`](TestResponse::assert_problem) asserts one, with the
    /// declared response's schema in place of a type URI: the status, an
    /// `application/problem+json` body whose `status` member agrees, and
    /// conformance to the description, whether or not the client is
    /// [`strict`](Self::strict). Every exchange is recorded as
    /// [`send`](TestRequest::send) records one, so the five count toward
    /// [`assert_declared_responses_covered`](Self::assert_declared_responses_covered)
    /// and a shared [`Coverage`].
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>, token: &str) {
    /// client
    ///     .assert_body_rejections(|| client.post("/api/v1/reports").bearer(token))
    ///     .await;
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// When `template` begins a request on another client, or another
    /// request on a later call; when no operation is declared for its method
    /// and target, the one declared reads no `requestBody`, or it declares
    /// none of the refusals that can be sent it; when a 422 is declared for a
    /// JSON body whose schema every candidate satisfies, which
    /// [`assert_body_rejections_violating`](Self::assert_body_rejections_violating)
    /// sends a body of the test's own for; and when a response is not the
    /// refusal it was sent for, as above.
    pub async fn assert_body_rejections<'c>(&'c self, template: impl Fn() -> TestRequest<'c, C>) {
        rejections::assert(self, template, None).await;
    }

    /// [`assert_body_rejections`](Self::assert_body_rejections), sending
    /// `body`, as JSON, for the 422 in place of the candidate chosen from the
    /// declared schema: for a schema every candidate satisfies, or a refusal
    /// the schema does not state, such as one the handler makes.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// client
    ///     .assert_body_rejections_violating(
    ///         || client.post("/notes"),
    ///         &serde_json::json!({ "body": 7 }),
    ///     )
    ///     .await;
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// As [`assert_body_rejections`](Self::assert_body_rejections) does, and
    /// when `body` cannot be serialized to JSON, or the operation declares no
    /// 422 or reads no JSON body, so it would not be sent.
    pub async fn assert_body_rejections_violating<'c, T: serde::Serialize>(
        &'c self,
        template: impl Fn() -> TestRequest<'c, C>,
        body: &T,
    ) {
        let body = serde_json::to_value(body).expect("a serializable request body");
        rejections::assert(self, template, Some(body)).await;
    }
}

#[cfg(feature = "server")]
impl<C: 'static> TestClient<C> {
    /// Sends every request over a fresh
    /// [`Server::serve_io`](crate::server::Server::serve_io) connection on an
    /// in-memory duplex, so the server's transport settings apply: its
    /// protocol configs, header-read timeout and request-body idle timeout.
    /// Observation, conformance and coverage work as for [`new`](Self::new).
    ///
    /// The request is written as HTTP/1.1 where the `http1` feature is
    /// compiled, and as prior-knowledge HTTP/2 otherwise. What it inherits
    /// from `serve_io`:
    ///
    /// - Listener-only settings do not apply: the connection limit, TCP
    ///   keepalive, and graceful shutdown and its timeout.
    ///   [`connect`](Self::connect) sends to a listener, where they do.
    /// - Each connection carries one request and closes once its response
    ///   body has been read; a dropped [`send`](TestRequest::send) or
    ///   [`TestStream`] closes it without draining.
    /// - The connection is recorded between [`TestRequest::peer`], the
    ///   client's [`with_peer`](Self::with_peer), or `127.0.0.1:0` where
    ///   neither is set, and a local `127.0.0.1:0`, as a request
    ///   [`new`](Self::new)'s client sends arrives.
    /// - A body ending short of its
    ///   [`content_length`](TestRequest::content_length) aborts the message,
    ///   as a client whose connection broke does.
    ///
    /// ```
    /// use kynos::{Router, server::Server, test::TestClient};
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let service = Router::<()>::new().build(())?;
    /// let client = TestClient::through_server(Server::new(service));
    /// // No operation answers GET anywhere on an empty router.
    /// client.get("/").send().await.assert_status(501);
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `serve_io` refuses `server`: a value
    /// [`prepare`](crate::server::Server::prepare) refuses, or TLS.
    #[must_use]
    #[track_caller]
    pub fn through_server(server: crate::server::Server<C>) -> Self {
        if let Err(error) = server.check_servable() {
            panic!("a server `serve_io` refuses cannot be tested through: {error}");
        }
        Self::over(Transport::Served {
            server: Box::new(server),
            exchange: crate::server::Server::exchange,
            #[cfg(feature = "http1")]
            stall: crate::server::Server::stall,
        })
    }

    /// Sends every request over a fresh TCP connection to a spawned server's
    /// first [`local_addr`](crate::server::Running::local_addr), so every
    /// setting applies, the listener's included: the connection limit, TCP
    /// keepalive, and graceful shutdown. Conformance and coverage read the
    /// description of the service `running`
    /// [serves](crate::server::Running::service).
    ///
    /// An unspecified address, `0.0.0.0` or `::`, is reached through its
    /// family's loopback. The request is written as
    /// [`through_server`](Self::through_server) writes it, and its
    /// connection closes as that one does: once its response body has been
    /// read, or a dropped [`send`](TestRequest::send) or [`TestStream`] has
    /// hung up. The client borrows nothing from `running`, so
    /// [`Running::shutdown`](crate::server::Running::shutdown) may begin
    /// while it is held; a request sent once the listener has closed panics
    /// with the refusal.
    ///
    /// What a socket fixes for itself, the client cannot set: a request
    /// leaves from the connection's own address, loopback for a loopback
    /// listener, so
    /// [`with_peer`](Self::with_peer) and [`TestRequest::peer`] panic, and
    /// [`TestRequest::send_timed`] panics, since the real socket's
    /// readiness is not on the paused clock it measures. Nor does it write a
    /// PROXY protocol header, so a server trusting loopback as its proxy
    /// refuses every connection.
    ///
    /// ```
    /// use kynos::{Router, server::Server, test::TestClient};
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let running = Server::new(Router::<()>::new().build(())?)
    ///     .bind(("127.0.0.1", 0))
    ///     .prepare()
    ///     .await?
    ///     .spawn();
    /// let client = TestClient::connect(&running);
    /// client.get("/").send().await.assert_status(501);
    /// running.shutdown().await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `running` has no TCP listener, as one serving only Unix
    /// domain sockets has, and when its listeners speak TLS, since the
    /// client writes plaintext.
    #[must_use]
    #[track_caller]
    pub fn connect(running: &crate::server::Running<C>) -> Self {
        let Some(address) = running.local_addr() else {
            panic!("a server with no TCP listener cannot be connected to; `connect` sends over TCP")
        };
        assert!(
            !running.serves_tls(),
            "a server whose listeners speak TLS cannot be connected to; `connect` writes plaintext"
        );
        Self::over(Transport::Connected {
            address: reachable(address),
            service: running.shared_service(),
        })
    }
}

/// Where a client reaches a listener bound to `address`: its family's
/// loopback where `address` is unspecified, which names no host to connect
/// to, and `address` itself otherwise.
#[cfg(feature = "server")]
fn reachable(mut address: std::net::SocketAddr) -> std::net::SocketAddr {
    match address.ip() {
        std::net::IpAddr::V4(ip) if ip.is_unspecified() => {
            address.set_ip(std::net::Ipv4Addr::LOCALHOST.into());
        }
        std::net::IpAddr::V6(ip) if ip.is_unspecified() => {
            address.set_ip(std::net::Ipv6Addr::LOCALHOST.into());
        }
        _ => {}
    }
    address
}

/// Where a [`TestClient`] sends its requests. Each variant boxes what it
/// holds, since a service and a server differ widely in size.
#[derive(Debug)]
enum Transport<C> {
    /// To [`Service::call`].
    Direct(Box<Service<C>>),
    /// Over one fresh `serve_io` connection each.
    #[cfg(feature = "server")]
    Served {
        server: Box<crate::server::Server<C>>,
        /// `Server::exchange`, taken where `C: 'static` is known so sending
        /// needs no such bound.
        exchange: fn(&crate::server::Server<C>, Request, Connection) -> Exchanged,
        /// `Server::stall`, taken for the same reason.
        #[cfg(feature = "http1")]
        stall: fn(&crate::server::Server<C>, Bytes, Connection) -> Stalled,
    },
    /// Over one fresh TCP connection each, to a spawned server's listener.
    #[cfg(feature = "server")]
    Connected {
        address: std::net::SocketAddr,
        /// The service that listener serves, whose description assertions
        /// read.
        service: Arc<Service<C>>,
    },
}

impl<C> Transport<C> {
    /// The constructor of a client whose server holds its bodies to its own
    /// timer, or `None` for [`Self::Direct`].
    #[cfg(feature = "server")]
    fn served_by(&self) -> Option<&'static str> {
        match self {
            Self::Direct(_) => None,
            Self::Served { .. } => Some("through_server"),
            Self::Connected { .. } => Some("connect"),
        }
    }

    /// Sends `request` from `peer`, failing only where a connection ended
    /// without a response. [`Self::Direct`] holds the body to `idle` between
    /// frames, as a server would; a served one is held to its server's own.
    async fn answer(
        &self,
        mut request: Request,
        peer: Option<std::net::SocketAddr>,
        idle: Option<std::time::Duration>,
    ) -> std::io::Result<Response> {
        match self {
            Self::Direct(service) => {
                // The same extension the server inserts per connection, so
                // the request arrives from where a served one does.
                request.extensions_mut().insert(connection_from(peer));
                // Held as a server holds it, so a stalled body is answered as
                // a served one is.
                #[cfg(feature = "server")]
                let (request, stall) = {
                    let (parts, body) = request.into_parts();
                    let (body, stall) = crate::server::request_body::bounded(
                        body,
                        idle,
                        crate::http::Version::HTTP_11,
                        std::convert::identity,
                    );
                    (Request::from_parts(parts, body), stall)
                };
                // Only a server holds a body to a timer.
                #[cfg(not(feature = "server"))]
                let _ = idle;
                let method = request.method().clone();
                let response = service.call(request).await;
                #[cfg(feature = "server")]
                let response = crate::server::request_body::answer(response, stall);
                Ok(with_content_length(&method, response))
            }
            #[cfg(feature = "server")]
            Self::Served {
                server, exchange, ..
            } => exchange(server, request, connection_from(peer)).await,
            // The peer is the socket's own; `with_peer` and `peer` refuse
            // to set one.
            #[cfg(feature = "server")]
            Self::Connected { address, .. } => {
                crate::server::connection::test_client::exchange_at(*address, request).await
            }
        }
    }

    /// Writes `head` on a fresh connection from `peer`, and resolves once the
    /// server closes it, or `None` for [`Self::Direct`], which has no
    /// connection to write on.
    #[cfg(all(feature = "server", feature = "http1"))]
    fn stall(&self, head: Bytes, peer: Option<std::net::SocketAddr>) -> Option<Stalled> {
        match self {
            Self::Direct(_) => None,
            Self::Served { server, stall, .. } => Some(stall(server, head, connection_from(peer))),
            Self::Connected { address, .. } => Some(Box::pin(
                crate::server::connection::test_client::stall_at(*address, head),
            )),
        }
    }
}

/// `response` with the `Content-Length` a connection would frame it with,
/// so an in-process response carries the field a served one does.
///
/// Set only where the body states its exact length, as a connection learns
/// it, and never over a `Content-Length` or `Transfer-Encoding` already
/// there. RFC 9110 section 8.6 leaves a response to `HEAD` and a 304 the
/// length of the response they stand in for, which the body here is not, and
/// forbids one on a 1xx, a 204 and a 2xx to `CONNECT`.
fn with_content_length(method: &HttpMethod, mut response: Response) -> Response {
    let status = response.status();
    if *method == HttpMethod::HEAD
        || status.is_informational()
        || status == StatusCode::NO_CONTENT
        || status == StatusCode::NOT_MODIFIED
        || (*method == HttpMethod::CONNECT && status.is_success())
        || response
            .headers()
            .contains_key(crate::http::header::CONTENT_LENGTH)
        || response
            .headers()
            .contains_key(crate::http::header::TRANSFER_ENCODING)
    {
        return response;
    }
    if let Some(length) = response.body_mut().exact_length() {
        response.headers_mut().insert(
            crate::http::header::CONTENT_LENGTH,
            HeaderValue::from(length),
        );
    }
    response
}

/// How long [`Transport::Direct`] waits on a
/// [`stalled_body`](TestRequest::stalled_body) before failing its read: the
/// shortest wait a timer measures, since no frame can end it.
#[cfg(feature = "server")]
const STALLED_BODY_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1);

/// A response [`Transport::Served`] is answered with.
#[cfg(feature = "server")]
type Exchanged =
    std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<Response>> + Send>>;

/// Where a request comes from when neither the test nor its client says, and
/// where every request [`TestClient::new`] or
/// [`through_server`](TestClient::through_server) sends arrives: loopback,
/// as a request [`connect`](TestClient::connect) sends comes from, with port
/// zero, which no socket's own port is.
const DEFAULT_PEER: std::net::SocketAddr = std::net::SocketAddr::V4(std::net::SocketAddrV4::new(
    std::net::Ipv4Addr::LOCALHOST,
    0,
));

/// The connection a request from `peer`, or from [`DEFAULT_PEER`], arrives
/// on, whichever transport carries it in process.
fn connection_from(peer: Option<std::net::SocketAddr>) -> Connection {
    Connection::from_peer(peer.unwrap_or(DEFAULT_PEER), DEFAULT_PEER)
}

/// The responses any number of [`TestClient`]s received, checked together
/// against one description.
///
/// A description may declare responses no single service can produce: one
/// built with authentication and one without, or with an optional subsystem
/// present and absent. Each of those clients is built
/// [`with_coverage`](TestClient::with_coverage) over the same `Coverage`, and
/// the declared responses are asserted once, after all of them ran, against
/// the description that declares them all. The responses those clients
/// received are checked for conformance to it once too, with
/// [`assert_conformance`](Self::assert_conformance).
///
/// A clone is the same record, not a copy of it: what one clone's clients
/// record, every clone reads, and every clone is bound to the same document.
#[derive(Clone, Debug, Default)]
pub struct Coverage {
    exchanges: Arc<Mutex<Vec<Exchange>>>,
    document: Option<Arc<Document>>,
}

impl Coverage {
    /// A record no client has written to yet, bound to no document: it is
    /// asserted with
    /// [`assert_declared_responses_covered`](Self::assert_declared_responses_covered).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A record no client has written to yet, bound to `document`: it is
    /// asserted with [`assert_covered`](Self::assert_covered).
    ///
    /// `document` is usually the one the application publishes, built with
    /// every optional part present. An [`Arc<Document>`] is shared rather
    /// than copied.
    #[must_use]
    pub fn for_document(document: impl Into<Arc<Document>>) -> Self {
        Self {
            exchanges: Arc::default(),
            document: Some(document.into()),
        }
    }

    /// Records one exchange made outside a [`TestClient`], for
    /// [`assert_declared_responses_covered`](Self::assert_declared_responses_covered)
    /// or [`assert_covered`](Self::assert_covered) to count.
    ///
    /// `path` is the concrete request target, matched against the
    /// description when asserted, as a client's own exchanges are. No
    /// response is recorded with it, so
    /// [`assert_conformance`](Self::assert_conformance) has nothing of it to
    /// check.
    ///
    /// # Panics
    ///
    /// Panics when `path` is not a request target.
    #[track_caller]
    pub fn record(&self, method: &HttpMethod, path: &str, status: StatusCode) {
        let Ok(uri) = path.parse::<Uri>() else {
            panic!("`{path}` is not a request target")
        };
        push(
            &self.exchanges,
            Exchange::Recorded {
                method: method.clone(),
                uri,
                status,
            },
        );
    }

    /// Asserts that every response a client recording here received conforms
    /// to `document`, as [`TestClient::assert_conformance`] checks one
    /// client's against its own service's description.
    ///
    /// One assertion over every client sharing the record, so a client added
    /// to a suite is checked without a call of its own. Each response is
    /// held to its declared status, schema and required headers, whichever
    /// client received it. An exchange [`record`](Self::record)ed by hand
    /// carries no response, and is not checked.
    ///
    /// # Panics
    ///
    /// Panics listing every response that did not conform.
    #[track_caller]
    pub fn assert_conformance_to(&self, document: &Document) {
        let exchanges = self.exchanges();
        assert_conforms(document, exchanges.iter().filter_map(Exchange::received));
    }

    /// Asserts that every response a client recording here received conforms
    /// to the document given to [`for_document`](Self::for_document), as
    /// [`assert_conformance_to`](Self::assert_conformance_to) does for an
    /// explicit document.
    ///
    /// ```
    /// use kynos::{Router, test::{Coverage, TestClient}};
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let service = Router::<()>::new().build(())?;
    /// let coverage = Coverage::for_document(service.openapi().clone());
    /// let anonymous = TestClient::new(service.clone()).with_coverage(&coverage);
    /// let signed_in = TestClient::new(service)
    ///     .with_default_header("authorization", "Bearer token")
    ///     .with_coverage(&coverage);
    /// # let _ = (anonymous, signed_in);
    /// // ... exercise both clients, then check them together:
    /// coverage.assert_conformance();
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when this record was not built
    /// [`for_document`](Self::for_document), and otherwise listing every
    /// response that did not conform.
    #[track_caller]
    pub fn assert_conformance(&self) {
        self.assert_conformance_to(self.bound("assert_conformance_to"));
    }

    /// Asserts that every response `document` declares was exercised by at
    /// least one client recording here.
    ///
    /// A response is matched against `document` by its method, path and
    /// status, whichever client received it, so `document` may be any one
    /// service's description or one built for the purpose. As with
    /// [`TestClient::assert_declared_responses_covered`], a `HEAD` answered by
    /// a path's `get` does not count toward that operation.
    ///
    /// A 403 no test can provoke, from a scheme whose credential grants
    /// nothing beyond itself, is not declared once the scheme says so with
    /// [`FORBIDS`](crate::security::SecurityScheme::FORBIDS)
    /// (`#[security(forbids = false)]`), so it needs no exchange here. One
    /// that is declared and still unreachable, such as the 500 only a
    /// recovered panic answers with, is named in an [`Exemptions`] given to
    /// [`assert_declared_responses_covered_except`](Self::assert_declared_responses_covered_except).
    ///
    /// # Panics
    ///
    /// Panics listing every declared response that was never seen.
    #[track_caller]
    pub fn assert_declared_responses_covered(&self, document: &Document) {
        self.assert_against(document, |_| true);
    }

    /// Asserts that every response the document given to
    /// [`for_document`](Self::for_document) declares was exercised by at
    /// least one client recording here, as
    /// [`assert_declared_responses_covered`](Self::assert_declared_responses_covered)
    /// does for an explicit document.
    ///
    /// # Panics
    ///
    /// Panics when this record was not built
    /// [`for_document`](Self::for_document), and otherwise listing every
    /// declared response that was never seen.
    #[track_caller]
    pub fn assert_covered(&self) {
        self.assert_against(self.bound("assert_declared_responses_covered"), |_| true);
    }

    /// Asserts that every response declared by the operations of `document`
    /// that `keep` selects was exercised by at least one client recording
    /// here, as
    /// [`assert_declared_responses_covered`](Self::assert_declared_responses_covered)
    /// does for all of them.
    ///
    /// `keep` is asked of each operation under `document`'s `paths`, as
    /// [`Document::operations`] yields it, so it can select by tag, by path
    /// or by anything else the operation declares. One suite per area of an
    /// API asserts that area's responses alone:
    ///
    /// ```
    /// use kynos::{openapi::Document, test::Coverage};
    ///
    /// fn assert_lists_covered(coverage: &Coverage, document: &Document) {
    ///     coverage.assert_declared_responses_covered_where(document, |op| {
    ///         op.operation.tags.iter().any(|tag| tag == "lists")
    ///     });
    /// }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `keep` selects no operation, which would assert nothing,
    /// and otherwise listing every declared response of a selected operation
    /// that was never seen.
    #[track_caller]
    pub fn assert_declared_responses_covered_where(
        &self,
        document: &Document,
        keep: impl Fn(&OperationAt<'_>) -> bool,
    ) {
        assert!(
            routed(document).any(|(_, _, at)| keep(&at)),
            "the predicate selects no operation under the description's `paths`, \
             so there is nothing to assert"
        );
        self.assert_against(document, keep);
    }

    /// Asserts that every response declared by the operations that `keep`
    /// selects, of the document given to [`for_document`](Self::for_document),
    /// was exercised by at least one client recording here, as
    /// [`assert_declared_responses_covered_where`](Self::assert_declared_responses_covered_where)
    /// does for an explicit document.
    ///
    /// ```
    /// use kynos::test::Coverage;
    ///
    /// fn assert_lists_covered(coverage: &Coverage) {
    ///     coverage.assert_covered_where(|op| op.operation.tags.iter().any(|tag| tag == "lists"));
    /// }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when this record was not built
    /// [`for_document`](Self::for_document), when `keep` selects no
    /// operation, and otherwise listing every declared response of a
    /// selected operation that was never seen.
    #[track_caller]
    pub fn assert_covered_where(&self, keep: impl Fn(&OperationAt<'_>) -> bool) {
        self.assert_declared_responses_covered_where(
            self.bound("assert_declared_responses_covered_where"),
            keep,
        );
    }

    /// Asserts that every response `document` declares was exercised by at
    /// least one client recording here, except the ones `exempt` names, as
    /// [`assert_declared_responses_covered`](Self::assert_declared_responses_covered)
    /// does for all of them.
    ///
    /// For a response no test can honestly produce, such as the 500 only a
    /// recovered panic answers with. Each exemption is checked too, so none
    /// outlives its reason: one naming a response `document` does not
    /// declare, or one a client exercised after all, fails the assertion.
    ///
    /// ```
    /// use kynos::test::{Coverage, Exemptions, TestClient};
    ///
    /// fn assert_suite_covered<C>(coverage: &Coverage, client: &TestClient<C>) {
    ///     coverage.assert_declared_responses_covered_except(
    ///         client.openapi(),
    ///         &Exemptions::new().except("GET", "/health", 500, "only a panic answers 500"),
    ///     );
    /// }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics listing every declared response that was neither seen nor
    /// exempted, every exemption naming a response `document` does not
    /// declare, and every exemption of a response that was seen.
    #[track_caller]
    pub fn assert_declared_responses_covered_except(
        &self,
        document: &Document,
        exempt: &Exemptions,
    ) {
        let exchanges = self.exchanges();
        assert_covered(
            document,
            |_| true,
            exchanges.iter().map(Exchange::matched),
            &exempt.entries,
        );
    }

    /// Asserts that every response the document given to
    /// [`for_document`](Self::for_document) declares was exercised by at
    /// least one client recording here, except the ones `exempt` names, as
    /// [`assert_declared_responses_covered_except`](Self::assert_declared_responses_covered_except)
    /// does for an explicit document.
    ///
    /// # Panics
    ///
    /// Panics when this record was not built
    /// [`for_document`](Self::for_document), and otherwise as
    /// [`assert_declared_responses_covered_except`](Self::assert_declared_responses_covered_except)
    /// does.
    #[track_caller]
    pub fn assert_covered_except(&self, exempt: &Exemptions) {
        self.assert_declared_responses_covered_except(
            self.bound("assert_declared_responses_covered_except"),
            exempt,
        );
    }

    /// The document this record was built for, or a panic naming `explicit`,
    /// the assertion that takes one instead.
    #[track_caller]
    fn bound(&self, explicit: &str) -> &Document {
        let Some(document) = self.document.as_deref() else {
            panic!(
                "a Coverage built without a document has nothing to assert against; \
                 build it with `Coverage::for_document`, or name the document with \
                 `{explicit}`"
            )
        };
        document
    }

    /// Asserts the recorded exchanges cover what the operations of `document`
    /// that `keep` selects declare.
    #[track_caller]
    fn assert_against(&self, document: &Document, keep: impl Fn(&OperationAt<'_>) -> bool) {
        let exchanges = self.exchanges();
        assert_covered(document, keep, exchanges.iter().map(Exchange::matched), &[]);
    }

    /// Reads back what has been recorded so far.
    #[track_caller]
    fn exchanges(&self) -> std::sync::MutexGuard<'_, Vec<Exchange>> {
        self.exchanges
            .lock()
            .expect("a coverage record whose recorder panicked cannot be asserted on")
    }
}

/// Declared responses a coverage assertion leaves out, each with the reason
/// no test produces it, for
/// [`Coverage::assert_declared_responses_covered_except`] and
/// [`Coverage::assert_covered_except`].
///
/// Each entry names one response as the description declares it: the
/// operation's method, its path template exactly as it appears under
/// `paths`, such as `/users/{id}` rather than a request target, and the
/// response's key. The assertion refuses an entry that names no declared
/// response, and one whose response a test exercised after all, so the list
/// cannot outlive what it records.
///
/// ```
/// use kynos::{http::StatusCode, openapi::StatusPattern, test::Exemptions};
///
/// let exempt = Exemptions::new()
///     .except("GET", "/health", 500, "only a recovered panic answers 500")
///     .except("GET", "/ready", StatusCode::SERVICE_UNAVAILABLE, "the store never fails in a test")
///     .except("POST", "/users", StatusPattern::ServerError, "nothing upstream fails in a test")
///     .except("DELETE", "/users/{id}", "default", "a catch-all no handler returns");
/// # let _ = exempt;
/// ```
#[derive(Clone, Debug, Default)]
pub struct Exemptions {
    entries: Vec<Exemption>,
}

impl Exemptions {
    /// A list exempting nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Exempts the response `status` that `method` at `path` declares,
    /// because of `reason`.
    ///
    /// `path` is the template as the description declares it, and `status`
    /// the response's key: a [`StatusCode`] or its number for an exact key,
    /// a [`StatusPattern`] for a range, or the key's text, which is how
    /// `default` is written. `reason` is shown beside the exemption
    /// wherever an assertion reports it.
    ///
    /// # Panics
    ///
    /// Panics when `method` or `status` names no method or response key, as
    /// [`IntoMethod`] and [`IntoResponseKey`] say, when `reason` is blank,
    /// and when the same response is exempted twice.
    #[must_use]
    #[track_caller]
    pub fn except(
        mut self,
        method: impl IntoMethod,
        path: &str,
        status: impl IntoResponseKey,
        reason: &str,
    ) -> Self {
        let method = method.into_method();
        let key = status.into_response_key();
        assert!(
            !reason.trim().is_empty(),
            "the exemption of `{method} {path} -> {key}` gives no reason; say why no test \
             produces it"
        );
        assert!(
            !self
                .entries
                .iter()
                .any(|entry| entry.method == method && entry.template == path && entry.key == key),
            "`{method} {path} -> {key}` is exempted twice"
        );
        self.entries.push(Exemption {
            method,
            template: path.to_owned(),
            key,
            reason: reason.to_owned(),
        });
        self
    }
}

/// One response an [`Exemptions`] leaves out.
#[derive(Clone, Debug)]
struct Exemption {
    method: HttpMethod,
    template: String,
    key: String,
    reason: String,
}

impl Exemption {
    /// Whether this names the response `key` of `method` at `template`.
    fn names(&self, template: &str, method: Method, key: &str) -> bool {
        self.template == template && self.method.as_str() == method.as_wire_str() && self.key == key
    }

    /// The exemption as a failure lists it.
    fn line(&self) -> String {
        format!(
            "  {} {} -> {} ({})",
            self.method, self.template, self.key, self.reason
        )
    }
}

/// What a [`Coverage`] keeps of one exchange.
#[derive(Debug)]
enum Exchange {
    /// One a client received, kept whole, so it can be held to a
    /// description as the client's own record is.
    Received(Observed),
    /// One [`Coverage::record`] was told of, which carries no response.
    Recorded {
        method: HttpMethod,
        uri: Uri,
        status: StatusCode,
    },
}

impl Exchange {
    /// What a declared response is matched by: the method, the target and
    /// the status.
    fn matched(&self) -> (&HttpMethod, &Uri, StatusCode) {
        match self {
            Self::Received(observed) => (&observed.method, &observed.uri, observed.status),
            Self::Recorded {
                method,
                uri,
                status,
            } => (method, uri, *status),
        }
    }

    /// The response, where one was received.
    fn received(&self) -> Option<&Observed> {
        match self {
            Self::Received(observed) => Some(observed),
            Self::Recorded { .. } => None,
        }
    }
}

/// Adds `exchange` to a shared coverage record, returning where it was filed.
fn push(exchanges: &Mutex<Vec<Exchange>>, exchange: Exchange) -> usize {
    let mut exchanges = exchanges
        .lock()
        .expect("a coverage record whose recorder panicked cannot be written to");
    exchanges.push(exchange);
    exchanges.len() - 1
}

/// Asserts that each of `received` conforms to `document`.
#[track_caller]
fn assert_conforms<'r>(document: &Document, received: impl Iterator<Item = &'r Observed>) {
    let mut failures = Vec::new();

    for record in received {
        for reason in conformance(document, record) {
            failures.push(format!(
                "  {} {} -> {}: {reason}",
                record.method,
                record.target,
                record.status.as_u16()
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "{} did not conform to the description:\n{}",
        responses(failures.len()),
        failures.join("\n")
    );
}

/// Asserts that the exchange filed at `at` in `observed` conforms to
/// `document`, where a [`strict`](TestClient::strict) client names one.
///
/// The record is copied out first, so the panic leaves the lock unpoisoned.
fn check_strictly(document: Option<&Document>, observed: &Mutex<Vec<Observed>>, at: usize) {
    let Some(document) = document else {
        return;
    };
    let record = observed
        .lock()
        .expect("a test client whose recorder panicked cannot be asserted on")[at]
        .clone();
    assert_conforms(document, std::iter::once(&record));
}

/// Each operation under `document`'s `paths` that a request can name, with
/// its template and method: the operations a response is matched to, and
/// the only ones coverage asks of.
fn routed(document: &Document) -> impl Iterator<Item = (&str, Method, OperationAt<'_>)> {
    document.operations().filter_map(|at| {
        let template = at.path?;
        let method = Method::from_wire_str(at.method)?;
        Some((template, method, at))
    })
}

/// Asserts that every response the operations of `document` that `keep`
/// selects declare is among `received` or `exempt`, and that each of `exempt`
/// names a declared response none of `received` is.
#[track_caller]
fn assert_covered<'r>(
    document: &Document,
    keep: impl Fn(&OperationAt<'_>) -> bool,
    received: impl Iterator<Item = (&'r HttpMethod, &'r Uri, StatusCode)>,
    exempt: &[Exemption],
) {
    let exercised: BTreeSet<(&str, Method, String)> = received
        .filter_map(|(method, uri, status)| {
            let template = matched_template(document, uri)?;
            let method = Method::from_wire_str(method.as_str())?;
            let operation = document.paths.items.get(template)?.operation(method)?;
            let (key, _) = declared_response(&operation.responses, status.as_u16())?;
            Some((template, method, key))
        })
        .collect();

    let mut missing = Vec::new();
    let mut declared = vec![false; exempt.len()];
    let mut seen = Vec::new();
    for (template, method, at) in routed(document).filter(|(_, _, at)| keep(at)) {
        for key in declared_keys(&at.operation.responses) {
            let exercised = exercised.contains(&(template, method, key.clone()));
            match exempt
                .iter()
                .position(|entry| entry.names(template, method, &key))
            {
                Some(index) => {
                    declared[index] = true;
                    if exercised {
                        seen.push(exempt[index].line());
                    }
                }
                None if !exercised => {
                    missing.push(format!("  {} {template} -> {key}", method.as_wire_str()));
                }
                None => {}
            }
        }
    }
    let stale: Vec<String> = exempt
        .iter()
        .zip(declared)
        .filter(|(_, declared)| !declared)
        .map(|(entry, _)| format!("{}: {}", entry.line(), undeclared(document, entry)))
        .collect();

    let mut failures = Vec::new();
    if !missing.is_empty() {
        failures.push(format!(
            "{} declared but never exercised:\n{}",
            responses(missing.len()),
            missing.join("\n")
        ));
    }
    if !stale.is_empty() {
        failures.push(format!(
            "{} no declared response:\n{}",
            exemptions_naming(stale.len()),
            stale.join("\n")
        ));
    }
    if !seen.is_empty() {
        failures.push(format!(
            "{} a response a test exercised, which needs no exemption:\n{}",
            exemptions_naming(seen.len()),
            seen.join("\n")
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Why `entry` names no response `document` declares.
fn undeclared(document: &Document, entry: &Exemption) -> String {
    let Some(item) = document.paths.items.get(&entry.template) else {
        let target = entry.template.parse::<Uri>().ok();
        return match target
            .as_ref()
            .and_then(|uri| matched_template(document, uri))
        {
            Some(template) => format!(
                "`{}` is a request target; name the template it matches, `{template}`",
                entry.template
            ),
            None => format!("no path `{}` is declared", entry.template),
        };
    };
    let Some(operation) =
        Method::from_wire_str(entry.method.as_str()).and_then(|method| item.operation(method))
    else {
        return format!(
            "`{}` declares no `{}` operation",
            entry.template, entry.method
        );
    };
    let keys: Vec<String> = declared_keys(&operation.responses)
        .iter()
        .map(|key| format!("`{key}`"))
        .collect();
    format!(
        "the operation declares no `{}` response, only {}",
        entry.key,
        keys.join(", ")
    )
}

/// `count` exemptions, and the verb agreeing with them.
fn exemptions_naming(count: usize) -> String {
    if count == 1 {
        "1 exemption names".to_owned()
    } else {
        format!("{count} exemptions name")
    }
}

/// A request under construction.
#[derive(Debug)]
pub struct TestRequest<'a, C> {
    client: &'a TestClient<C>,
    method: HttpMethod,
    path: String,
    headers: HeaderMap,
    body: RequestBody,
    /// The length the body is framed by, when the test declared one.
    content_length: Option<u64>,
    /// Who the request came from, for a service that reads one.
    peer: Option<std::net::SocketAddr>,
    /// Cookies, accumulated so several become one `Cookie` field.
    cookies: Vec<(String, String)>,
}

impl<'a, C> TestRequest<'a, C> {
    /// Sets a header.
    ///
    /// A bearer token is [`bearer`](Self::bearer), a header every
    /// request carries is [`TestClient::with_default_header`], and one every
    /// request a view begins carries is
    /// [`ClientView::header`](view::ClientView::header).
    ///
    /// # Panics
    ///
    /// Panics when `name` or `value` is not one HTTP can carry.
    #[must_use]
    #[track_caller]
    pub fn header(mut self, name: &str, value: &str) -> Self {
        let (name, value) = field(name, value);
        self.headers.insert(name, value);
        self
    }

    /// Presents `token` as `Authorization: Bearer <token>` (RFC 6750
    /// section 2.1).
    ///
    /// The token is sent as written, not held to the section's `b64token`
    /// grammar, so a test can also send one a service must refuse.
    ///
    /// # Panics
    ///
    /// Panics when `token` leaves the field no header value.
    #[must_use]
    #[track_caller]
    pub fn bearer(self, token: &str) -> Self {
        self.header("authorization", &format!("Bearer {token}"))
    }

    /// Sets a header to a value given as octets.
    ///
    /// For a value [`header`](Self::header) cannot spell: one holding
    /// `obs-text` (RFC 9110 section 5.5), octets `0x80` to `0xFF` that need not
    /// be UTF-8, as a test of how a service treats an opaque `Host` sends.
    ///
    /// # Panics
    ///
    /// Panics when `name` is not a header name, or when `value` holds an octet
    /// no field value can: a control character other than horizontal tab.
    #[must_use]
    #[track_caller]
    pub fn header_bytes(mut self, name: &str, value: &[u8]) -> Self {
        let Ok(name) = HeaderName::from_bytes(name.as_bytes()) else {
            panic!("`{name}` is not a header name")
        };
        let Ok(value) = HeaderValue::from_bytes(value) else {
            panic!("`{}` is not a header value", value.escape_ascii())
        };
        self.headers.insert(name, value);
        self
    }

    /// Sets a JSON body.
    ///
    /// # Panics
    ///
    /// Panics when `body` cannot be serialized to JSON: a `Serialize`
    /// implementation that fails itself, or a map with a key JSON cannot spell
    /// as a string, such as a tuple, struct, `None` or unit key, or a NaN or
    /// infinite float (so a `HashMap<(u8, u8), _>` panics here).
    #[cfg(feature = "json")]
    #[must_use]
    #[track_caller]
    pub fn json<T: serde::Serialize>(mut self, body: &T) -> Self {
        self.body = RequestBody::Whole(Bytes::from(
            serde_json::to_vec(body).expect("a serializable request body"),
        ));
        self.headers.insert(
            crate::http::header::CONTENT_TYPE,
            HeaderValue::from_static(kynos_openapi::model::body::mime_names::APPLICATION_JSON),
        );
        self
    }

    /// Adds a query string to the target, encoded from a serializable value.
    ///
    /// Not `query`, which [`TestClient::query`] uses for the `QUERY` method.
    /// Appends to whatever query the path already carries.
    ///
    /// # Panics
    ///
    /// Panics when `value` cannot be a query string, which a test writing a
    /// struct of scalars cannot cause.
    #[cfg(feature = "form")]
    #[must_use]
    #[track_caller]
    pub fn query_string<T: serde::Serialize>(mut self, value: &T) -> Self {
        let encoded = serde_html_form::to_string(value).expect("a serializable query");
        if !encoded.is_empty() {
            let separator = if self.path.contains('?') { '&' } else { '?' };
            self.path.push(separator);
            self.path.push_str(&encoded);
        }
        self
    }

    /// Sends a cookie.
    ///
    /// Accumulated rather than set: RFC 6265 section 5.4 puts every cookie in
    /// one `Cookie` field separated by `; `. The client's
    /// [`with_default_cookie`](TestClient::with_default_cookie)s join it,
    /// less any this names.
    /// A name or value that leaves that field no header value panics in
    /// [`send`](Self::send), not here.
    #[must_use]
    pub fn cookie(mut self, name: &str, value: &str) -> Self {
        self.cookies.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Says who the request came from.
    ///
    /// Without one, a service reading a peer address sees the client's
    /// [`with_peer`](TestClient::with_peer), or the loopback default it
    /// documents where the client sets none; set it to test a rate limiter
    /// keyed by client, or
    /// a trusted-proxy policy.
    ///
    /// # Panics
    ///
    /// Panics on a client built [`connect`](TestClient::connect), whose
    /// requests leave from their own socket's address.
    #[must_use]
    #[track_caller]
    pub fn peer(mut self, address: std::net::SocketAddr) -> Self {
        #[cfg(feature = "server")]
        self.client.refuse_peer_over_a_socket("peer");
        self.peer = Some(address);
        self
    }

    /// Sets a raw body, and the media type it is in.
    ///
    /// # Panics
    ///
    /// Panics when `media_type` is not a header value.
    #[must_use]
    #[track_caller]
    pub fn body(mut self, media_type: &str, bytes: impl Into<Bytes>) -> Self {
        self.body = RequestBody::Whole(bytes.into());
        self.content_type(media_type)
    }

    /// Sets a body that arrives as `chunks` yields them, and the media type it
    /// is in.
    ///
    /// Each chunk reaches the service as one frame when the stream yields it,
    /// so a stream that waits between chunks is a slow client and one that
    /// never yields again is a stalled one. With the `server` feature, a read
    /// that waits as long as the client's
    /// [`request_body_idle_timeout`](TestClient::with_request_body_idle_timeout),
    /// a server's default unless set, fails as a served body's does, so the
    /// stall is answered with the operation's 408;
    /// [`stalled_body`](Self::stalled_body) reaches it at once. Without
    /// [`content_length`](Self::content_length) the body declares no length,
    /// as a chunked one does, and ends when the stream does.
    ///
    /// # Panics
    ///
    /// Panics when `media_type` is not a header value.
    #[must_use]
    #[track_caller]
    pub fn body_stream<S>(mut self, media_type: &str, chunks: S) -> Self
    where
        S: futures_core::Stream<Item = Bytes> + Send + 'static,
    {
        self.body = RequestBody::Streamed(Box::pin(chunks));
        self.content_type(media_type)
    }

    /// Sets a body that never arrives, declared one octet long, and the media
    /// type it would be in: a client that sent its head and stalled.
    ///
    /// The read fails with [`BodyStalled`](crate::http::body::BodyStalled)
    /// as a served one does, so an operation reading its body answers with its
    /// declared 408, carrying `Connection: close`. A client built with
    /// [`TestClient::new`] fails the read once the service has waited a
    /// millisecond, on the clock however it runs, so the 408 needs no paused
    /// clock and no wall-clock wait; one given
    /// [`with_request_body_idle_timeout`](TestClient::with_request_body_idle_timeout)
    /// waits that timeout instead, as a served body would. One built
    /// [`through_server`](TestClient::through_server) or
    /// [`connect`](TestClient::connect) sends it on the wire, where the
    /// server's own
    /// [`request_body_idle_timeout`](crate::server::Server::request_body_idle_timeout)
    /// ends the wait: give that server a short one, and with `None` the
    /// request is never answered.
    ///
    /// # Panics
    ///
    /// Panics when `media_type` is not a header value.
    #[cfg(feature = "server")]
    #[must_use]
    #[track_caller]
    pub fn stalled_body(mut self, media_type: &str) -> Self {
        self.body = RequestBody::Stalled;
        self.content_length(1).content_type(media_type)
    }

    /// Sets a body that sends `first` and then nothing, never ending, and
    /// the media type it is in: a client that sent part of its body and went
    /// quiet.
    ///
    /// Without [`content_length`](Self::content_length) the body declares no
    /// length, as a chunked one whose last chunk never comes. With one, it
    /// owes the octets `first` leaves; an empty `first` declares a body none
    /// of which arrives, which an operation refuses from the head where the
    /// length is past its limit.
    ///
    /// The stall is held to the client's
    /// [`request_body_idle_timeout`](TestClient::with_request_body_idle_timeout),
    /// a server's default unless set, so the bound that answers it is the
    /// one a served body meets: the server's 408, or the operation's own
    /// deadline where that comes first. Unlike
    /// [`stalled_body`](Self::stalled_body), it is never cut to a moment,
    /// so [`send_timed`](Self::send_timed) reads how long the answer took.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// let (reply, waited) = client
    ///     .post("/items")
    ///     .stalled_after("application/json", r#"{"name": "#)
    ///     .content_length(64)
    ///     .send_timed()
    ///     .await;
    /// reply.assert_status(408);
    /// assert!(waited >= kynos::server::Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `media_type` is not a header value, and in
    /// [`send`](Self::send) when `first` already fills the declared length,
    /// since such a body arrives whole rather than stalling.
    #[cfg(feature = "server")]
    #[must_use]
    #[track_caller]
    pub fn stalled_after(mut self, media_type: &str, first: impl Into<Bytes>) -> Self {
        self.body = RequestBody::StalledAfter(first.into());
        self.content_type(media_type)
    }

    /// Declares the body's length: sends it as `Content-Length`, and frames
    /// the body by it.
    ///
    /// The service reads the body as a server reads a framed message: it ends
    /// after `length` octets, and whatever a test sends past them is never
    /// read. A body that ends short of `length` fails part-way, as a
    /// connection closed mid-message does. So a test can declare 64 octets,
    /// send 10, and leave the service waiting for the rest.
    #[must_use]
    pub fn content_length(mut self, length: u64) -> Self {
        self.content_length = Some(length);
        self.headers.insert(
            crate::http::header::CONTENT_LENGTH,
            HeaderValue::from(length),
        );
        self
    }

    #[track_caller]
    fn content_type(mut self, media_type: &str) -> Self {
        let Ok(value) = HeaderValue::from_str(media_type) else {
            panic!("`{media_type}` is not a media type")
        };
        self.headers
            .insert(crate::http::header::CONTENT_TYPE, value);
        self
    }

    /// Sets a `text/plain` body.
    #[must_use]
    #[track_caller]
    pub fn text(self, body: &str) -> Self {
        self.body("text/plain; charset=utf-8", Bytes::from(body.to_owned()))
    }

    /// Sets a form-encoded body.
    ///
    /// # Panics
    ///
    /// Panics when `body` cannot be form-encoded.
    #[cfg(feature = "form")]
    #[must_use]
    #[track_caller]
    pub fn form<T: serde::Serialize>(self, body: &T) -> Self {
        let encoded = serde_html_form::to_string(body).expect("a serializable form body");
        self.body(
            kynos_openapi::model::body::mime_names::APPLICATION_FORM_URLENCODED,
            Bytes::from(encoded.into_bytes()),
        )
    }

    /// Sets a `multipart/form-data` body, and the `Content-Type` naming the
    /// delimiter it is framed by.
    ///
    /// `form` is a [`TestMultipart`](multipart::TestMultipart) assembled
    /// part by part, or a value of a type deriving `MultipartForm`, written as
    /// a [`MultipartForm`](crate::extract::body::multipart::MultipartForm)
    /// response writes it. The delimiter is one no part contains, so a part's
    /// octets are never mistaken for framing.
    #[cfg(feature = "multipart")]
    #[must_use]
    pub fn multipart(
        mut self,
        form: impl crate::response::codec::multipart::IntoMultipart,
    ) -> Self {
        let (content_type, body) = crate::response::codec::multipart::encode(form.into_parts());
        self.body = RequestBody::Whole(body);
        self.headers
            .insert(crate::http::header::CONTENT_TYPE, content_type);
        self
    }

    /// Sends the request.
    ///
    /// The response arrives with the `Content-Length` a connection would
    /// frame it with, by any client: one built
    /// [`through_server`](TestClient::through_server) or
    /// [`connect`](TestClient::connect) reads it off the wire,
    /// and one built with [`TestClient::new`] states the body's length where
    /// the body knows it and RFC 9110 section 8.6 allows one, keeping any the
    /// service set. A streamed body of unknown length states none, as a
    /// chunked message carries none.
    ///
    /// # Panics
    ///
    /// Panics when the path is not a request target, when a
    /// [`cookie`](Self::cookie) leaves the `Cookie` field no header value, or
    /// when the response body fails part-way through, or, for a client built
    /// [`through_server`](TestClient::through_server) or
    /// [`connect`](TestClient::connect), when the connection is refused or
    /// ends without a response, and, on a [`strict`](TestClient::strict)
    /// client, when the response does not conform to the description.
    pub async fn send(self) -> TestResponse {
        self.send_filed().await.0
    }

    /// [`send`](Self::send), also returning where the client's record filed
    /// the exchange.
    async fn send_filed(self) -> (TestResponse, usize) {
        let Answered {
            client,
            method,
            path,
            uri,
            response,
        } = self.answered().await;

        let (parts, body) = response.into_parts();
        let bytes = body
            .collect()
            .await
            .unwrap_or_else(|error| {
                panic!(
                    "{method} {path} -> {}: the response body failed part-way: {error}",
                    parts.status.as_u16()
                )
            })
            .to_bytes();

        let (at, _) = client.record(&method, &path, uri, &parts, Some(bytes.clone()));
        check_strictly(client.checked_against(), &client.observed, at);

        let response = TestResponse {
            method,
            path,
            response: Response::from_parts(parts, Body::from_bytes(bytes.clone())),
            body: bytes,
            problem_base: client.problem_base.clone(),
        };
        (response, at)
    }

    /// Sends the request, and returns as soon as the response head arrives,
    /// with the body still arriving.
    ///
    /// For a body that does not end on its own, an event stream or a long
    /// poll: a test reads an event, acts, and reads the next, then
    /// [`finish`](TestStream::finish)es the body or drops the stream, which
    /// hangs up as a departing client does.
    ///
    /// The exchange is recorded once its head arrives, so a dropped stream
    /// counts toward [`TestClient::assert_declared_responses_covered`] and a
    /// shared [`Coverage`]. [`TestClient::assert_conformance`] and
    /// [`Coverage::assert_conformance`] check its status and fields, and its
    /// body once the stream has read the body to its end, by
    /// [`finish`](TestStream::finish) or by reading until `None`.
    ///
    /// ```
    /// use kynos::{Router, test::TestClient};
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let client = TestClient::new(Router::<()>::new().build(())?);
    /// let mut stream = client.get("/").send_streaming().await;
    /// assert_eq!(stream.status(), 501);
    /// while let Some(chunk) = stream.next_chunk().await {
    ///     assert!(!chunk.is_empty());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics as [`send`](Self::send) does before the head arrives, and, on
    /// a [`strict`](TestClient::strict) client, when the status or fields do
    /// not conform.
    pub async fn send_streaming(self) -> TestStream<'a> {
        let Answered {
            client,
            method,
            path,
            uri,
            response,
        } = self.answered().await;

        let (parts, body) = response.into_parts();
        let (record, shared) = client.record(&method, &path, uri, &parts, None);
        let strict = client.checked_against();
        check_strictly(strict, &client.observed, record);

        TestStream {
            method,
            path,
            parts,
            body: Some(body),
            received: BytesMut::new(),
            read: 0,
            observed: &client.observed,
            record,
            coverage: client.coverage.as_deref().zip(shared),
            problem_base: client.problem_base.clone(),
            strict,
        }
    }

    /// The `Cookie` field this request sends in place of any it carries, or
    /// `None` to send the one it carries.
    ///
    /// The client's default cookies, less those the request names itself,
    /// then the request's own. Without cookies of its own, a `Cookie` field
    /// the request wrote itself wins whole: none of the client's is a
    /// default header, which [`TestClient::with_default_cookie`] refuses.
    fn cookie_field(&self) -> Option<String> {
        if self.cookies.is_empty()
            && (self.client.cookies.is_empty()
                || self.headers.contains_key(crate::http::header::COOKIE))
        {
            return None;
        }
        let defaults = self
            .client
            .cookies
            .iter()
            .filter(|(name, _)| !self.cookies.iter().any(|(own, _)| own == name));
        Some(
            defaults
                .chain(&self.cookies)
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }

    /// Sends the request, and returns once the response head arrives.
    async fn answered(mut self) -> Answered<'a, C> {
        #[cfg(feature = "server")]
        if let (RequestBody::StalledAfter(first), Some(length)) = (&self.body, self.content_length)
        {
            assert!(
                (first.len() as u64) < length,
                "{} {}: `stalled_after` sends {} octet(s) of a body declared {length} long, \
                 which then arrives whole rather than stalling",
                self.method,
                self.path,
                first.len()
            );
        }
        #[cfg(feature = "server")]
        let idle = self.client.request_body_idle_limit(self.body.is_stalled());
        #[cfg(not(feature = "server"))]
        let idle = None;
        let jar = self.cookie_field();
        let sent = format!("body {:?} headers {:?}", self.body, self.headers);
        let body = match (self.body, self.content_length) {
            (RequestBody::Whole(bytes), None) => Body::from_bytes(bytes),
            (body, remaining) => Body::from_body(Framed {
                body,
                remaining,
                failed: false,
            }),
        };
        let mut request = Request::new(body);
        *request.method_mut() = self.method.clone();
        let uri = self
            .path
            .parse::<Uri>()
            .unwrap_or_else(|_| panic!("`{}` is not a request target", self.path));
        *request.uri_mut() = uri.clone();
        if let Some(jar) = jar {
            self.headers.insert(
                crate::http::header::COOKIE,
                HeaderValue::from_str(&jar).expect("a cookie a test wrote"),
            );
        }

        *request.headers_mut() = std::mem::take(&mut self.headers);

        let response = self
            .client
            .transport
            .answer(request, self.peer, idle)
            .await
            .unwrap_or_else(|error| {
                let mut chain = String::new();
                let mut next: Option<&(dyn std::error::Error + 'static)> = Some(&error);
                while let Some(link) = next {
                    let io = link.downcast_ref::<std::io::Error>();
                    let code = io.and_then(std::io::Error::raw_os_error);
                    let kind = io.map(std::io::Error::kind);
                    let shown = format!("\n  DIAG1514 {link:?} / {link} / {kind:?} os {code:?}");
                    chain.push_str(&shown);
                    // `io::Error::source` skips the error it wraps.
                    next = match io.and_then(std::io::Error::get_ref) {
                        Some(inner) => Some(inner),
                        None => link.source(),
                    };
                }
                panic!(
                    "{} {}: no response arrived: {error}\n  DIAG1514 {sent}{chain}",
                    self.method, self.path
                )
            });

        Answered {
            client: self.client,
            method: self.method,
            path: self.path,
            uri,
            response,
        }
    }

    /// Sends the request on a paused clock, and returns the response with
    /// how long it took on that clock.
    ///
    /// The clock is paused for the exchange and resumed after it, so a
    /// timeout of any length answers at once in real time and on its
    /// deadline on the paused clock: a test asserts the 408 came at its own
    /// deadline, and a refusal from the head at none. A timer fires on
    /// tokio's millisecond tick, so a deadline reads as up to a millisecond
    /// past it. That needs tokio's `test-util` feature, which this crate's
    /// `test-util` enables.
    ///
    /// No answer for ten seconds of wall time fails the test rather than
    /// hanging it: a body nothing bounds, or a handler waiting on something
    /// other than a timer. The guard is a thread on the real clock, since
    /// the paused clock would jump to any tokio timer.
    ///
    /// ```
    /// use kynos::{Router, test::TestClient};
    ///
    /// #[tokio::main(flavor = "current_thread")]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let client = TestClient::new(Router::<()>::new().build(())?);
    ///     let (reply, waited) = client.get("/").send_timed().await;
    ///     reply.assert_status(501);
    ///     assert!(waited.is_zero());
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics as [`send`](Self::send) does; outside a current-thread tokio
    /// runtime, and where the clock is already paused, as under
    /// `#[tokio::test(start_paused = true)]`, both of which
    /// `tokio::time::pause` refuses; when no response arrives within the
    /// guard; and on a client built [`connect`](TestClient::connect), whose
    /// real socket is ready on the real clock, not the paused one, so the
    /// clock would leap to the server's timers while a write is in flight.
    #[cfg(feature = "server")]
    pub async fn send_timed(self) -> (TestResponse, std::time::Duration) {
        let exchange = format!("{} {}", self.method, self.path);
        assert!(
            !matches!(self.client.transport, Transport::Connected { .. }),
            "{exchange}: a client built `connect` cannot time on a paused clock, \
             which leaps past a real socket's wait; use `through_server`"
        );
        crate::server::request_body::on_paused_clock(self.send(), SEND_TIMED_GUARD)
            .await
            .unwrap_or_else(|| {
                panic!(
                    "{exchange}: no response arrived within {SEND_TIMED_GUARD:?} of wall time; \
                     nothing bounds the wait on the paused clock"
                )
            })
    }

    /// Writes the request's head up to, and not including, the blank line
    /// that ends it, then nothing more, and resolves once the server closes
    /// the connection: a client that stalled mid-head.
    ///
    /// The head is the HTTP/1.1 request line and every field the request
    /// carries, its cookies and the client's defaults included, each ended
    /// by its CRLF. A server holds it to its
    /// [`header_read_timeout`](crate::server::protocol::http1::Http1Config::header_read_timeout),
    /// or to an earlier first-head deadline where HTTP/2's idle timeout is
    /// shorter, and closes the connection without a response. With neither
    /// set, nothing closes it and the future never resolves.
    ///
    /// The wait is on tokio's clock, from before the connection opened, so
    /// [`TestClosed::after`] is never short of the server's deadline. A
    /// client built [`through_server`](TestClient::through_server) resolves
    /// at once in real time under
    /// `#[tokio::test(start_paused = true)]`, at the deadline on the paused
    /// clock; one built [`connect`](TestClient::connect) waits the
    /// deadline out on the real clock, so give its server a short one.
    ///
    /// Nothing is recorded: with no response, there is nothing to conform
    /// or to cover.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use kynos::{
    ///     Router,
    ///     server::{Server, protocol::http1::Http1Config},
    ///     test::TestClient,
    /// };
    ///
    /// #[tokio::main(flavor = "current_thread", start_paused = true)]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let timeout = Duration::from_secs(5);
    ///     let server = Server::new(Router::<()>::new().build(())?)
    ///         .http1(Http1Config::default().header_read_timeout(Some(timeout)));
    ///     let client = TestClient::through_server(server);
    ///     let closed = client
    ///         .get("/health")
    ///         .header("host", "example.test")
    ///         .send_stalled_head()
    ///         .await;
    ///     assert!(closed.after() >= timeout);
    ///     assert!(closed.received().is_empty());
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics on a client built with [`TestClient::new`], which has no
    /// connection to write a head on; when the request was given a body,
    /// which a head that never ends never reaches; when the path is not a
    /// request target; and when the connection is refused or fails for any
    /// reason other than the server closing it.
    #[cfg(all(feature = "server", feature = "http1"))]
    #[track_caller]
    pub fn send_stalled_head(self) -> impl std::future::Future<Output = TestClosed> {
        let exchange = format!("{} {}", self.method, self.path);
        assert!(
            matches!(&self.body, RequestBody::Whole(bytes) if bytes.is_empty()),
            "{exchange}: a stalled head never ends, so the body set on it is never sent"
        );
        assert!(
            self.path.parse::<Uri>().is_ok(),
            "`{}` is not a request target",
            self.path
        );
        let (client, peer) = (self.client, self.peer);
        let Some(stalled) = client.transport.stall(self.stalled_head(), peer) else {
            panic!(
                "{exchange}: a client built with `TestClient::new` has no connection to stall a \
                 head on; build it `through_server` or `connect`"
            )
        };
        async move {
            stalled.await.unwrap_or_else(|error| {
                panic!("{exchange}: the connection failed before the server closed it: {error}")
            })
        }
    }

    /// The octets [`send_stalled_head`](Self::send_stalled_head) writes: the
    /// request line and every field, each ended by its CRLF, and no blank
    /// line after them.
    #[cfg(all(feature = "server", feature = "http1"))]
    fn stalled_head(mut self) -> Bytes {
        if let Some(jar) = self.cookie_field() {
            self.headers.insert(
                crate::http::header::COOKIE,
                HeaderValue::from_str(&jar).expect("a cookie a test wrote"),
            );
        }
        let mut head = BytesMut::new();
        head.extend_from_slice(format!("{} {} HTTP/1.1\r\n", self.method, self.path).as_bytes());
        for (name, value) in &self.headers {
            head.extend_from_slice(name.as_str().as_bytes());
            head.extend_from_slice(b": ");
            head.extend_from_slice(value.as_bytes());
            head.extend_from_slice(b"\r\n");
        }
        head.freeze()
    }
}

/// How a connection ended that
/// [`TestRequest::send_stalled_head`] left waiting mid-head.
#[cfg(all(feature = "server", feature = "http1"))]
#[derive(Debug)]
pub struct TestClosed {
    pub(crate) after: std::time::Duration,
    pub(crate) received: Bytes,
    pub(crate) reset: bool,
}

#[cfg(all(feature = "server", feature = "http1"))]
impl TestClosed {
    /// How long after the connection opened the server closed it, on tokio's
    /// clock: the server's deadline, or later by the time the close took.
    #[must_use]
    pub fn after(&self) -> std::time::Duration {
        self.after
    }

    /// The octets the server wrote before it closed the connection: empty
    /// where it closed at its header-read deadline, which answers nothing.
    #[must_use]
    pub fn received(&self) -> &[u8] {
        &self.received
    }

    /// Whether the server ended the connection abortively, rather than with
    /// an orderly close after reading the head: a TCP reset, or a write it
    /// refused because it had already hung up. A server closing at its
    /// header-read deadline has read the whole head, so it closes in order
    /// and this is `false`; one that answers an oversized head and hangs up
    /// with the rest of it unread makes it `true`.
    #[must_use]
    pub fn is_reset(&self) -> bool {
        self.reset
    }
}

/// A request answered as far as its head, with the client that sent it.
struct Answered<'a, C> {
    client: &'a TestClient<C>,
    method: HttpMethod,
    path: String,
    uri: Uri,
    response: Response,
}

/// A response whose body a test reads as it arrives, from
/// [`TestRequest::send_streaming`].
///
/// [`next_chunk`](Self::next_chunk) and [`next_event`](Self::next_event)
/// read from one position, so each octet is returned once, by whichever
/// reads it first. Dropping the stream closes the body unread, as a client
/// that hangs up does: an operation's stream is dropped, and a connection
/// built [`through_server`](TestClient::through_server) or
/// [`connect`](TestClient::connect) closes.
///
/// Every panic a method here raises opens with the request and its status,
/// as [`TestResponse`]'s do.
#[derive(Debug)]
pub struct TestStream<'a> {
    method: HttpMethod,
    /// The target as the test wrote it.
    path: String,
    parts: ::http::response::Parts,
    /// `None` once the body has ended.
    body: Option<Body>,
    /// Every octet that has arrived, read or not, for [`Self::finish`].
    received: BytesMut,
    /// Where in `received` the octets nothing has read yet begin.
    read: usize,
    /// The client's record, where the body is filed once it ends.
    observed: &'a Mutex<Vec<Observed>>,
    /// This exchange's place in `observed`.
    record: usize,
    /// The shared [`Coverage`] the client records into, and this exchange's
    /// place in it, where the body is filed too.
    coverage: Option<(&'a Mutex<Vec<Exchange>>, usize)>,
    /// The client's [`with_problem_base`](TestClient::with_problem_base),
    /// for the response [`finish`](Self::finish) returns.
    problem_base: Option<Arc<str>>,
    /// The description the body is checked against once it ends, where the
    /// client is [`strict`](TestClient::strict).
    strict: Option<&'a Document>,
}

impl TestStream<'_> {
    /// The status code.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.parts.status
    }

    /// The first value of a response header, as text.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.parts
            .headers
            .get(name)
            .and_then(|value| value.to_str().ok())
    }

    /// The octets that arrived next and nothing has read yet: the next body
    /// frame, or what is left of one [`next_event`](Self::next_event) read
    /// part of. `None` once the body has ended.
    ///
    /// # Panics
    ///
    /// Panics when the body fails part-way, and, from a
    /// [`strict`](TestClient::strict) client, when it ends not conforming.
    pub async fn next_chunk(&mut self) -> Option<Bytes> {
        if self.read == self.received.len() && !self.pull().await {
            return None;
        }
        let chunk = Bytes::copy_from_slice(&self.received[self.read..]);
        self.read = self.received.len();
        Some(chunk)
    }

    /// The next Server-Sent Event, parsed as [`TestResponse::events`] parses
    /// one, and skipping records that are only comments (keep-alives) as it
    /// does. Waits for as many frames as the event spans. `None` once the
    /// body has ended.
    ///
    /// Read to its end, a body yields the events `events` reads from the
    /// same octets, a record left unterminated at the end included.
    ///
    /// # Panics
    ///
    /// Panics when the body fails part-way, or a record is not UTF-8, and,
    /// from a [`strict`](TestClient::strict) client, when the body ends not
    /// conforming.
    pub async fn next_event(&mut self) -> Option<TestEvent> {
        let delimiter = EVENT_DELIMITER.as_bytes();
        loop {
            let unread = &self.received[self.read..];
            if let Some(at) = unread
                .windows(delimiter.len())
                .position(|window| window == delimiter)
            {
                let start = self.read;
                self.read += at + delimiter.len();
                if let Some(event) = parse_event(self.record_text(start, start + at)) {
                    return Some(event);
                }
            } else if !self.pull().await {
                // The body ended: what is left is its last record.
                let start = self.read;
                self.read = self.received.len();
                return parse_event(self.record_text(start, self.read));
            }
        }
    }

    /// Reads the rest of the body, and returns the whole response, every
    /// octet [`next_chunk`](Self::next_chunk) and
    /// [`next_event`](Self::next_event) already read included, as
    /// [`TestRequest::send`] would have.
    ///
    /// # Panics
    ///
    /// Panics when the body fails part-way, and, from a
    /// [`strict`](TestClient::strict) client, when it ends not conforming.
    pub async fn finish(mut self) -> TestResponse {
        while self.pull().await {}
        let body = self.received.freeze();
        TestResponse {
            method: self.method,
            path: self.path,
            response: Response::from_parts(self.parts, Body::from_bytes(body.clone())),
            body,
            problem_base: self.problem_base,
        }
    }

    /// Waits for the next frame carrying octets and appends them, or files
    /// the whole body with the client and returns `false` once it ends.
    async fn pull(&mut self) -> bool {
        let Some(body) = &mut self.body else {
            return false;
        };
        loop {
            match body.frame().await {
                // A trailers frame, or an empty one, carries no octets.
                Some(Ok(frame)) => match frame.into_data() {
                    Ok(data) if !data.is_empty() => {
                        self.received.extend_from_slice(&data);
                        return true;
                    }
                    _ => {}
                },
                Some(Err(error)) => panic!(
                    "{}: the response body failed part-way: {error}",
                    self.exchange()
                ),
                None => break,
            }
        }
        self.body = None;
        let body = Bytes::copy_from_slice(&self.received);
        if let Some((coverage, at)) = self.coverage {
            let mut exchanges = coverage
                .lock()
                .expect("a coverage record whose recorder panicked cannot be written to");
            if let Exchange::Received(shared) = &mut exchanges[at] {
                shared.body = Some(body.clone());
            }
        }
        self.observed
            .lock()
            .expect("a test client whose recorder panicked cannot be written to")[self.record]
            .body = Some(body);
        check_strictly(self.strict, self.observed, self.record);
        false
    }

    /// The record between `start` and `end` of what arrived, as text.
    fn record_text(&self, start: usize, end: usize) -> &str {
        std::str::from_utf8(&self.received[start..end])
            .unwrap_or_else(|_| panic!("{}: an event record is not text", self.exchange()))
    }

    /// The request and the status it received, as every panic here opens.
    fn exchange(&self) -> String {
        format!(
            "{} {} -> {}",
            self.method,
            self.path,
            self.parts.status.as_u16()
        )
    }
}

/// How much wall time [`TestRequest::send_timed`] gives an exchange.
#[cfg(feature = "server")]
const SEND_TIMED_GUARD: std::time::Duration = std::time::Duration::from_secs(10);

/// A response received by a [`TestClient`], with the request it answers.
///
/// Every panic a method here raises opens with that request and the status it
/// received, as `GET /v1/items -> 404: `, so a failure in a loop over
/// operations names the one that failed.
#[derive(Debug)]
pub struct TestResponse {
    method: HttpMethod,
    /// The target as the test wrote it.
    path: String,
    response: Response,
    /// The drained body, kept so the response stays readable after assertions.
    body: Bytes,
    /// The client's [`with_problem_base`](TestClient::with_problem_base).
    problem_base: Option<Arc<str>>,
}

impl TestResponse {
    /// The method the request was sent with.
    #[must_use]
    pub fn method(&self) -> &HttpMethod {
        &self.method
    }

    /// The request target as the test wrote it: the path given to the
    /// [`TestClient`], with whatever
    /// [`query_string`](TestRequest::query_string) appended.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The status code.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.response.status()
    }

    /// Deserializes the body as JSON.
    ///
    /// # Panics
    ///
    /// Panics when the body is not valid JSON for `T`.
    #[cfg(feature = "json")]
    #[must_use]
    #[track_caller]
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> T {
        match serde_json::from_slice(&self.body) {
            Ok(value) => value,
            Err(error) => panic!(
                "{}: the body is not valid JSON for `{}`: {error}\n{}",
                self.exchange(),
                std::any::type_name::<T>(),
                self.rendered_body()
            ),
        }
    }

    /// The body as bytes.
    #[must_use]
    pub fn bytes(&self) -> &bytes::Bytes {
        &self.body
    }

    /// Asserts the status, given as a [`StatusCode`] or as its number.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// use kynos::http::StatusCode;
    ///
    /// let reply = client.get("/items/7").send().await;
    /// reply.assert_status(StatusCode::NOT_FOUND).assert_status(404);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics, with the body included, when the status differs, and when a
    /// number is outside 100 to 999, which no status can be.
    #[track_caller]
    pub fn assert_status(&self, expected: impl IntoStatus) -> &Self {
        self.check_status(expected, None)
    }

    /// [`assert_status`](Self::assert_status), saying which rule the status
    /// checks: `reason` follows the exchange at the head of the failure
    /// message, before the statuses and the body.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// client
    ///     .get("/sessions/current")
    ///     .bearer("revoked")
    ///     .send()
    ///     .await
    ///     .assert_status_because(401, "a revoked token is dead");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics as [`assert_status`](Self::assert_status) does, naming
    /// `reason`.
    #[track_caller]
    pub fn assert_status_because(
        &self,
        expected: impl IntoStatus,
        reason: impl std::fmt::Display,
    ) -> &Self {
        self.check_status(expected, Some(&reason))
    }

    /// Asserts the status, `reason` leading the failure where there is one.
    #[track_caller]
    fn check_status(
        &self,
        expected: impl IntoStatus,
        reason: Option<&dyn std::fmt::Display>,
    ) -> &Self {
        let head = match reason {
            Some(reason) => format!("{}: {reason}", self.exchange()),
            None => self.exchange(),
        };
        let expected = match expected.status() {
            Ok(expected) => expected,
            Err(code) => panic!("{head}: `{code}` is not a status code, which is 100 to 999"),
        };
        let actual = self.status();
        assert!(
            actual == expected,
            "{head}: expected {expected}, received {actual}\n{}",
            self.rendered_body()
        );
        self
    }

    /// [`assert_status`](Self::assert_status), taking the response and
    /// handing it back, so a helper can send, assert and return in one
    /// expression.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// use kynos::test::{IntoStatus, TestClient, TestResponse};
    ///
    /// async fn profile(client: &TestClient<()>, expected: impl IntoStatus) -> TestResponse {
    ///     client.get("/profile").send().await.expect_status(expected)
    /// }
    /// # let _ = profile(&client, 200).await;
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics as [`assert_status`](Self::assert_status) does.
    #[must_use = "a response nothing reads again is asserted with `assert_status`"]
    #[track_caller]
    pub fn expect_status(self, expected: impl IntoStatus) -> Self {
        self.assert_status(expected);
        self
    }

    /// Asserts that the body is an RFC 9457 problem document of a given type.
    ///
    /// A problem document that omits `type` means `about:blank`, which RFC 9457
    /// section 3.1.1 makes the default rather than an absence. A slug is
    /// joined to the client's
    /// [`with_problem_base`](TestClient::with_problem_base) first.
    ///
    /// # Panics
    ///
    /// Panics when the body is not a problem document, or its `type` differs.
    #[track_caller]
    pub fn assert_problem_type(&self, expected: &str) -> &Self {
        let expected = self.problem_type(expected);
        let expected = expected.as_ref();
        let document: Value = match serde_json::from_slice(&self.body) {
            Ok(document) => document,
            Err(error) => panic!(
                "{}: the body is not a problem document: {error}\n{}",
                self.exchange(),
                self.rendered_body()
            ),
        };

        let Some(actual) = document
            .get("type")
            .map_or(Some("about:blank"), Value::as_str)
        else {
            panic!(
                "{}: the problem document's `type` is not a string\n{}",
                self.exchange(),
                self.rendered_body()
            )
        };

        assert!(
            actual == expected,
            "{}: expected problem type `{expected}`, received `{actual}`\n{}",
            self.exchange(),
            self.rendered_body()
        );
        self
    }

    /// Asserts that this response is an RFC 9457 problem of a given status and
    /// type, whole.
    ///
    /// Checks, in order: the status, as
    /// [`assert_status`](Self::assert_status) does; that `Content-Type` is
    /// `application/problem+json` (RFC 9457 section 6.1), its parameters aside;
    /// that the body's `type` is `type_uri`, an omitted one being
    /// `about:blank` (section 3.1.1), and a slug being joined to the client's
    /// [`with_problem_base`](TestClient::with_problem_base) first; and that a
    /// `status` member, where the
    /// document carries one, names the status line, which section 3.1.2 binds a
    /// generator to.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// client
    ///     .get("/items/7")
    ///     .send()
    ///     .await
    ///     .assert_problem(404, "https://errors.example.com/no-such-item");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when the status differs or names no status; when `Content-Type`
    /// is absent or another media type; when the body is not a problem
    /// document, as [`problem`](Self::problem) reads one; when its `type`
    /// differs; and when its `status` member disagrees with the status line.
    #[track_caller]
    pub fn assert_problem(&self, status: impl IntoStatus, type_uri: &str) -> &Self {
        let problem = self.assert_problem_of(status);
        let type_uri = self.problem_type(type_uri);
        let type_uri = type_uri.as_ref();
        assert!(
            problem.type_uri == type_uri,
            "{}: expected problem type `{type_uri}`, received `{}`\n{}",
            self.exchange(),
            problem.type_uri,
            self.rendered_body()
        );
        self.assert_status_member(&problem);
        self
    }

    /// [`assert_problem`](Self::assert_problem)'s checks before the type:
    /// the status, the media type, and a body that is a problem document,
    /// which it returns.
    #[track_caller]
    fn assert_problem_of(&self, status: impl IntoStatus) -> TestProblem {
        self.assert_status(status);
        self.assert_content_type(PROBLEM_JSON);
        self.problem()
    }

    /// Asserts that `problem`'s `status` member, where it carries one, names
    /// the status line, which RFC 9457 section 3.1.2 binds a generator to.
    #[track_caller]
    fn assert_status_member(&self, problem: &TestProblem) {
        if let Some(member) = problem.status {
            assert!(
                member == self.status().as_u16(),
                "{}: the problem document's `status` is {member}, and the status line {}\n{}",
                self.exchange(),
                self.status().as_u16(),
                self.rendered_body()
            );
        }
    }

    /// Asserts that this response is `status` as a problem document whose
    /// `status` member, where it carries one, agrees: what
    /// [`assert_problem`](Self::assert_problem) asserts but the type.
    #[track_caller]
    fn assert_untyped_problem(&self, status: StatusCode) {
        let problem = self.assert_problem_of(status);
        self.assert_status_member(&problem);
    }

    /// Asserts that this response is an RFC 9457 problem whose extension
    /// member `name` is `expected`.
    ///
    /// Checks that `Content-Type` is `application/problem+json`, as
    /// [`assert_problem`](Self::assert_problem) does, then compares the member
    /// with `expected` as JSON, so `"quota_exceeded"` matches the string and
    /// `3` the number. The status and the type are
    /// [`assert_problem`](Self::assert_problem)'s, which this chains after.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// client
    ///     .post("/uploads")
    ///     .send()
    ///     .await
    ///     .assert_problem(429, "https://errors.example.com/quota")
    ///     .assert_problem_extension("code", "quota_exceeded");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `name` is one of the five members RFC 9457 section 3.1
    /// registers, which are not extensions; when `Content-Type` is absent or
    /// another media type; when the body is not a problem document, as
    /// [`problem`](Self::problem) reads one; when the document does not carry
    /// `name`; and when it carries another value.
    #[track_caller]
    pub fn assert_problem_extension(&self, name: &str, expected: impl serde::Serialize) -> &Self {
        assert!(
            !REGISTERED_MEMBERS.contains(&name),
            "{}: `{name}` is a member RFC 9457 registers, not an extension; \
             assert it with `assert_problem` or read it from `problem()`",
            self.exchange()
        );
        let expected = match serde_json::to_value(expected) {
            Ok(expected) => expected,
            Err(error) => panic!(
                "{}: the expected `{name}` is not representable as JSON: {error}",
                self.exchange()
            ),
        };
        self.assert_content_type(PROBLEM_JSON);

        let problem = self.problem();
        match problem.extensions.get(name) {
            Some(actual) => assert!(
                *actual == expected,
                "{}: expected the problem's `{name}` to be `{expected}`, received `{actual}`\n{}",
                self.exchange(),
                self.rendered_body()
            ),
            None => panic!(
                "{}: expected the problem's `{name}` to be `{expected}`, and the document \
                 carries no `{name}`\n{}",
                self.exchange(),
                self.rendered_body()
            ),
        }
        self
    }

    /// The JSON value the RFC 6901 `pointer` names in the body, deserialized.
    ///
    /// The empty pointer names the whole document; `/items/0/id` the `id` of
    /// the first element of `items`; `~1` and `~0` stand for a `/` and a `~`
    /// inside a member name.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// let token: String = client.post("/sessions").send().await.json_at("/token");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `pointer` is not a JSON pointer, which is empty or opens
    /// with `/` and escapes only `~0` and `~1`; when the body is not JSON; when
    /// `pointer` names nothing in it; and when what it names is not a `T`.
    #[cfg(feature = "json")]
    #[must_use]
    #[track_caller]
    pub fn json_at<T: serde::de::DeserializeOwned>(&self, pointer: &str) -> T {
        assert!(
            is_json_pointer(pointer),
            "{}: `{pointer}` is not a JSON pointer (RFC 6901): one is empty or opens with `/`, \
             and escapes only `~0` and `~1`",
            self.exchange()
        );
        let document: Value = self.json();
        let Some(value) = document.pointer(pointer) else {
            panic!(
                "{}: `{pointer}` names nothing in the body\n{}",
                self.exchange(),
                self.rendered_body()
            )
        };
        match T::deserialize(value) {
            Ok(value) => value,
            Err(error) => panic!(
                "{}: `{pointer}` is not a `{}`: {error}\n{}",
                self.exchange(),
                std::any::type_name::<T>(),
                self.rendered_body()
            ),
        }
    }

    /// The body read as an RFC 9457 problem document.
    ///
    /// Reads the body alone: [`assert_problem`](Self::assert_problem) is what
    /// also holds the status and the media type.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// use kynos::error::problem::PointerError;
    ///
    /// let problem = client.post("/items").send().await.problem();
    /// assert_eq!(problem.detail.as_deref(), Some("the body is not valid"));
    /// let errors: Option<Vec<PointerError>> = problem.extension("errors");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when the body is not a JSON object, and when a member RFC 9457
    /// section 3.1 registers is not of the type it registers: a recipient
    /// ignores such a member, which in a test would hide the defect that
    /// produced it.
    #[must_use]
    #[track_caller]
    pub fn problem(&self) -> TestProblem {
        let mut members = match serde_json::from_slice(&self.body) {
            Ok(Value::Object(members)) => members,
            Ok(_) => panic!(
                "{}: the body is not a problem document, which is a JSON object\n{}",
                self.exchange(),
                self.rendered_body()
            ),
            Err(error) => panic!(
                "{}: the body is not a problem document: {error}\n{}",
                self.exchange(),
                self.rendered_body()
            ),
        };

        let type_uri = self
            .problem_string(&mut members, "type")
            .unwrap_or_else(|| "about:blank".to_owned());
        let title = self.problem_string(&mut members, "title");
        let detail = self.problem_string(&mut members, "detail");
        let instance = self.problem_string(&mut members, "instance");

        let status = match members.remove("status") {
            None => None,
            Some(value) => match value
                .as_u64()
                .and_then(|number| u16::try_from(number).ok())
                .filter(|number| StatusCode::from_u16(*number).is_ok())
            {
                Some(status) => Some(status),
                None => panic!(
                    "{}: the problem document's `status` is not a status code\n{}",
                    self.exchange(),
                    self.rendered_body()
                ),
            },
        };

        TestProblem {
            type_uri,
            title,
            status,
            detail,
            instance,
            extensions: members,
        }
    }

    /// The body as text.
    ///
    /// # Panics
    ///
    /// Panics when the body is not UTF-8.
    #[must_use]
    #[track_caller]
    pub fn text(&self) -> &str {
        let Ok(text) = std::str::from_utf8(&self.body) else {
            panic!(
                "{}: the body is not text\n{}",
                self.exchange(),
                self.rendered_body()
            )
        };
        text
    }

    /// The first value of a response header, as text.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
    }

    /// Every value filed under `name`, in order.
    ///
    /// `Set-Cookie` is the field this exists for: HTTP forbids comma-joining
    /// it, so a response may carry several and [`header`](Self::header) reports
    /// only the first.
    #[must_use]
    pub fn headers(&self, name: &str) -> Vec<&str> {
        self.response
            .headers()
            .get_all(name)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect()
    }

    /// Every response header, as received.
    ///
    /// For comparing two responses field for field, or enumerating them,
    /// without naming each one. `Content-Length` is among them, as
    /// [`TestRequest::send`] says.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// let unknown = client.get("/users/unknown").send().await;
    /// let wrong = client.get("/users/7").bearer("wrong").send().await;
    /// assert_eq!(unknown.header_map(), wrong.header_map());
    /// # }
    /// ```
    #[must_use]
    pub fn header_map(&self) -> &HeaderMap {
        self.response.headers()
    }

    /// The cookies this response set, by name.
    #[must_use]
    pub fn cookies(&self) -> Vec<(&str, &str)> {
        self.headers("set-cookie")
            .into_iter()
            .filter_map(|field| {
                let pair = field.split(';').next()?;
                let (name, value) = pair.split_once('=')?;
                Some((name.trim(), value.trim()))
            })
            .collect()
    }

    /// Asserts a response header has exactly this value.
    ///
    /// # Panics
    ///
    /// Panics when the field is absent or carries something else.
    #[track_caller]
    pub fn assert_header(&self, name: &str, expected: &str) -> &Self {
        match self.header(name) {
            Some(actual) => assert!(
                actual == expected,
                "{}: expected `{name}: {expected}`, received `{name}: {actual}`",
                self.exchange()
            ),
            None => panic!("{}: `{name}` is not on the response", self.exchange()),
        }
        self
    }

    /// Asserts no field `name` is on the response.
    ///
    /// # Panics
    ///
    /// Panics when `name` is not a header name, which no response could carry
    /// and so would pass whatever was sent, and when the response carries the
    /// field, naming every value it carries.
    #[track_caller]
    pub fn assert_no_header(&self, name: &str) -> &Self {
        let field = self.field_name(name);
        let values: Vec<String> = self
            .response
            .headers()
            .get_all(&field)
            .iter()
            .map(|value| format!("`{name}: {}`", value.as_bytes().escape_ascii()))
            .collect();
        assert!(
            values.is_empty(),
            "{}: expected no `{name}`, received {}",
            self.exchange(),
            values.join(", ")
        );
        self
    }

    /// Asserts a field `name` is on the response, whatever its value.
    ///
    /// # Panics
    ///
    /// Panics when `name` is not a header name, which no response could
    /// carry, and when the response carries no such field.
    #[track_caller]
    pub fn assert_has_header(&self, name: &str) -> &Self {
        let field = self.field_name(name);
        assert!(
            self.response.headers().contains_key(&field),
            "{}: `{name}` is not on the response",
            self.exchange()
        );
        self
    }

    /// Asserts the list-based field `name` lists `member` as one of its
    /// elements (RFC 9110 section 5.6.1).
    ///
    /// Every field line filed under `name` is read as one list, split at each
    /// comma outside a `quoted-string`, and each element is compared whole, its
    /// surrounding whitespace aside: `authorization` is listed by
    /// `Content-Type, Authorization` and not by `X-Authorization`. A `member`
    /// that is a `token` matches in any ASCII case, as field names, directives
    /// and codings compare; any other, such as a quoted entity tag or
    /// `max-age=60`, matches octet for octet, and so does every element of
    /// `Allow` and `Access-Control-Allow-Methods`, whose methods are
    /// case-sensitive (RFC 9110 section 9.1): `get` is not `GET`.
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// client
    ///     .options("/items")
    ///     .header("origin", "https://app.example.com")
    ///     .header("access-control-request-method", "POST")
    ///     .send()
    ///     .await
    ///     .assert_header_lists("access-control-allow-headers", "authorization")
    ///     .assert_header_lists("vary", "origin");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `name` is not a header name; when `member` is not one list
    /// element, being empty, padded with whitespace or holding a comma outside
    /// quotes, which no element could equal; when the response carries no such
    /// field; and when no element is `member`, naming every line received.
    #[track_caller]
    pub fn assert_header_lists(&self, name: &str, member: &str) -> &Self {
        let field = self.field_name(name);
        let mut elements = list_elements(member.as_bytes());
        assert!(
            elements.next() == Some(member.as_bytes()) && elements.next().is_none(),
            "{}: `{member}` is not one list element, so no `{name}` could list it",
            self.exchange()
        );

        let lines = self.response.headers().get_all(&field);
        assert!(
            lines.iter().next().is_some(),
            "{}: `{name}` is not on the response",
            self.exchange()
        );
        let methods = METHOD_LISTS.contains(&field);
        let listed = lines.iter().any(|line| {
            list_elements(line.as_bytes())
                .any(|element| lists_member(element, member.as_bytes(), methods))
        });
        assert!(
            listed,
            "{}: expected `{name}` to list `{member}`, received {}",
            self.exchange(),
            lines
                .iter()
                .map(|line| format!("`{name}: {}`", line.as_bytes().escape_ascii()))
                .collect::<Vec<_>>()
                .join(", ")
        );
        self
    }

    /// Asserts the `Content-Type` names the media type `essence`, its
    /// parameters aside: `text/plain` passes for `text/plain;
    /// charset=utf-8`. Type and subtype compare in any ASCII case (RFC 9110
    /// section 8.3.1).
    ///
    /// ```
    /// # async fn run(client: kynos::test::TestClient<()>) {
    /// client.get("/metrics").send().await.assert_content_type("text/plain");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `essence` is not a `type/subtype` pair of tokens, which a
    /// `Content-Type` carrying parameters to compare would not be either;
    /// when the response carries no `Content-Type`; and when it names
    /// another media type.
    #[track_caller]
    pub fn assert_content_type(&self, essence: &str) -> &Self {
        assert!(
            essence
                .split_once('/')
                .is_some_and(|(kind, subtype)| crate::http::is_token(kind.as_bytes())
                    && crate::http::is_token(subtype.as_bytes())),
            "{}: `{essence}` is not a media type's `type/subtype`; \
             `assert_content_type` compares no parameters, and \
             `assert_header` compares the field whole",
            self.exchange()
        );
        match self
            .response
            .headers()
            .get(crate::http::header::CONTENT_TYPE)
        {
            Some(value) => assert!(
                crate::http::eq_ignore_ascii_case(
                    crate::http::media::split_essence(value.as_bytes()).0,
                    essence.as_bytes()
                ),
                "{}: expected `Content-Type: {essence}`, received `Content-Type: {}`\n{}",
                self.exchange(),
                value.as_bytes().escape_ascii(),
                self.rendered_body()
            ),
            None => panic!(
                "{}: expected `Content-Type: {essence}`, and the response carries none\n{}",
                self.exchange(),
                self.rendered_body()
            ),
        }
        self
    }

    /// Asserts a cookie was set with this value.
    ///
    /// # Panics
    ///
    /// Panics when no `Set-Cookie` names `name`, or it carries something else.
    #[track_caller]
    pub fn assert_cookie(&self, name: &str, expected: &str) -> &Self {
        let cookies = self.cookies();
        match cookies.iter().find(|(set, _)| *set == name) {
            Some((_, actual)) => assert!(
                *actual == expected,
                "{}: expected cookie `{name}={expected}`, received `{name}={actual}`",
                self.exchange()
            ),
            None => panic!(
                "{}: no `Set-Cookie` names `{name}`; the response set {:?}",
                self.exchange(),
                cookies.iter().map(|(set, _)| *set).collect::<Vec<_>>()
            ),
        }
        self
    }

    /// Asserts this is a redirect to `location`.
    ///
    /// # Panics
    ///
    /// Panics when the status is not a redirect, or `Location` names something
    /// else.
    #[track_caller]
    pub fn assert_redirect(&self, location: &str) -> &Self {
        assert!(
            self.status().is_redirection(),
            "{}: expected a redirect, received {}",
            self.exchange(),
            self.status()
        );
        self.assert_header("location", location);
        self
    }

    /// Asserts this is a 206 enclosing exactly `range` of `complete_length`.
    ///
    /// Checks the field *and* that the body length matches it (RFC 9110
    /// section 14.4).
    ///
    /// # Panics
    ///
    /// Panics when `last` precedes `first`, which names no octets; when the
    /// status is not 206, the field is absent or names another span, or the
    /// body is not the length the field claims.
    #[track_caller]
    pub fn assert_part(&self, first: u64, last: u64, complete_length: u64) -> &Self {
        assert!(
            first <= last,
            "{}: `bytes {first}-{last}` names no octets: its last position precedes its first",
            self.exchange()
        );
        assert!(
            self.status() == StatusCode::PARTIAL_CONTENT,
            "{}: expected 206, received {}",
            self.exchange(),
            self.status()
        );

        let expected = format!("bytes {first}-{last}/{complete_length}");
        self.assert_header("content-range", &expected);

        // Wider than `u64`, which `0-18446744073709551615` overflows by one.
        let enclosed = u128::from(last - first) + 1;
        assert!(
            self.body.len() as u128 == enclosed,
            "{}: `Content-Range` names {enclosed} octet(s) and the body carries {}",
            self.exchange(),
            self.body.len()
        );
        self
    }

    /// The Server-Sent Events this response carries, parsed.
    ///
    /// The body is already drained, so the feed under test must be bounded;
    /// [`TestRequest::send_streaming`] reads one that is not as it arrives.
    /// Comment lines (keep-alives) are dropped, as a client ignores them.
    #[must_use]
    #[track_caller]
    pub fn events(&self) -> Vec<TestEvent> {
        self.text()
            .split(EVENT_DELIMITER)
            .filter_map(parse_event)
            .collect()
    }

    /// The underlying response.
    #[must_use]
    pub fn into_inner(self) -> Response {
        self.response
    }

    /// The request and the status it received, as every panic here opens.
    fn exchange(&self) -> String {
        format!(
            "{} {} -> {}",
            self.method,
            self.path,
            self.status().as_u16()
        )
    }

    /// `name` as a header name.
    ///
    /// # Panics
    ///
    /// Panics when `name` is not one, which no response could carry.
    #[track_caller]
    fn field_name(&self, name: &str) -> HeaderName {
        let Ok(field) = HeaderName::from_bytes(name.as_bytes()) else {
            panic!("{}: `{name}` is not a header name", self.exchange())
        };
        field
    }

    /// Takes the string member `name` out of a problem document's `members`.
    #[track_caller]
    fn problem_string(&self, members: &mut Map<String, Value>, name: &str) -> Option<String> {
        match members.remove(name) {
            None => None,
            Some(Value::String(value)) => Some(value),
            Some(_) => panic!(
                "{}: the problem document's `{name}` is not a string\n{}",
                self.exchange(),
                self.rendered_body()
            ),
        }
    }

    /// `type_uri` joined to the problem base where it is a slug, and as
    /// given where it has a scheme or the client set no base.
    fn problem_type<'t>(&self, type_uri: &'t str) -> std::borrow::Cow<'t, str> {
        match &self.problem_base {
            Some(base) if !has_scheme(type_uri) => format!("{base}{type_uri}").into(),
            _ => type_uri.into(),
        }
    }

    /// The body as an assertion message shows it.
    fn rendered_body(&self) -> String {
        match std::str::from_utf8(&self.body) {
            Ok(text) => format!("body: {text}"),
            Err(_) => format!("body: {} bytes, not UTF-8", self.body.len()),
        }
    }
}

/// A status [`TestResponse::assert_status`] expects: a [`StatusCode`], or its
/// number, which a table of expected outcomes holds more naturally.
///
/// Sealed: implemented for [`StatusCode`] and [`u16`], so an integer literal
/// is inferred as a `u16` without a suffix.
pub trait IntoStatus: sealed::Sealed {
    /// The status this names.
    ///
    /// # Panics
    ///
    /// Panics when a number is outside 100 to 999, which no status can be.
    fn into_status(self) -> StatusCode;
}

mod sealed {
    use crate::http::StatusCode;

    pub trait Sealed: Sized {
        /// The status, or the number that names none.
        fn status(self) -> Result<StatusCode, u16>;
    }

    /// What closes [`IntoMethod`](super::IntoMethod) to the types here.
    pub trait SealedMethod {}

    /// What closes [`IntoResponseKey`](super::IntoResponseKey) to the types
    /// here.
    pub trait SealedKey {}
}

/// A response key an [`Exemptions`] entry names: a [`StatusCode`] or its
/// number for an exact key such as `500`, a [`StatusPattern`] for a range,
/// or the key as a description writes it, `5XX` and `default` included.
///
/// Sealed: implemented for `StatusCode`, `u16`, `StatusPattern` and `&str`.
pub trait IntoResponseKey: sealed::SealedKey {
    /// The key as a `Responses` object writes it.
    ///
    /// # Panics
    ///
    /// Panics when a status is not 100 to 599, and when text is neither such
    /// a status in three digits, a range from `1XX` to `5XX`, nor `default`.
    fn into_response_key(self) -> String;
}

impl sealed::SealedKey for StatusCode {}
impl sealed::SealedKey for u16 {}
impl sealed::SealedKey for StatusPattern {}
impl sealed::SealedKey for &str {}

impl IntoResponseKey for StatusCode {
    #[track_caller]
    fn into_response_key(self) -> String {
        self.as_u16().into_response_key()
    }
}

impl IntoResponseKey for u16 {
    #[track_caller]
    fn into_response_key(self) -> String {
        assert!(
            (100..600).contains(&self),
            "`{self}` is no response key, which is a status from 100 to 599"
        );
        StatusPattern::Code(self).to_string()
    }
}

impl IntoResponseKey for StatusPattern {
    #[track_caller]
    fn into_response_key(self) -> String {
        match self {
            Self::Code(code) => code.into_response_key(),
            range => range.to_string(),
        }
    }
}

impl IntoResponseKey for &str {
    #[track_caller]
    fn into_response_key(self) -> String {
        assert!(
            self == "default" || self.parse::<StatusPattern>().is_ok(),
            "`{}` is no response key: write a status such as `500`, a range from `1XX` \
             to `5XX`, or `default`",
            self.escape_debug()
        );
        self.to_owned()
    }
}

/// A method [`TestClient::method`] sends: a [`Method`](crate::http::Method),
/// or its name, which a table of cases holds more naturally.
///
/// Sealed: implemented for `Method`, `&Method` and `&str`.
pub trait IntoMethod: sealed::SealedMethod {
    /// The method this names.
    ///
    /// A name is case-sensitive, as RFC 9110 section 9.1 makes a method, so
    /// `"POST"` names `POST`. One that spells a registered method in another
    /// case, as `"post"` does, panics rather than sending the extension
    /// method it names; a test of that method sends
    /// `Method::from_bytes(b"post")`.
    ///
    /// # Panics
    ///
    /// Panics when a name is not a method token, and when it spells a
    /// registered method in another case.
    fn into_method(self) -> HttpMethod;
}

/// The methods RFC 9110 section 9.3, RFC 5789 and the `QUERY` draft
/// register, whose names a test spells in another case only by mistake.
const REGISTERED_METHODS: [&str; 10] = [
    "GET", "HEAD", "POST", "PUT", "DELETE", "CONNECT", "OPTIONS", "TRACE", "PATCH", "QUERY",
];

impl sealed::SealedMethod for HttpMethod {}
impl sealed::SealedMethod for &HttpMethod {}
impl sealed::SealedMethod for &str {}

impl IntoMethod for HttpMethod {
    fn into_method(self) -> HttpMethod {
        self
    }
}

impl IntoMethod for &HttpMethod {
    fn into_method(self) -> HttpMethod {
        self.clone()
    }
}

impl IntoMethod for &str {
    #[track_caller]
    fn into_method(self) -> HttpMethod {
        let Ok(method) = HttpMethod::from_bytes(self.as_bytes()) else {
            panic!(
                "`{}` is not a method, which is a token (RFC 9110 section 9.1)",
                self.escape_debug()
            )
        };
        if let Some(registered) = REGISTERED_METHODS
            .iter()
            .find(|registered| registered.eq_ignore_ascii_case(self) && **registered != self)
        {
            panic!(
                "`{self}` is not `{registered}`: a method is case-sensitive (RFC 9110 \
                 section 9.1); write `{registered}`, or pass `Method::from_bytes(b\"{self}\")` \
                 to send the extension method `{self}`"
            );
        }
        method
    }
}

impl sealed::Sealed for StatusCode {
    fn status(self) -> Result<StatusCode, u16> {
        Ok(self)
    }
}

impl sealed::Sealed for u16 {
    fn status(self) -> Result<StatusCode, u16> {
        StatusCode::from_u16(self).map_err(|_| self)
    }
}

impl IntoStatus for StatusCode {
    fn into_status(self) -> StatusCode {
        self
    }
}

impl IntoStatus for u16 {
    #[track_caller]
    fn into_status(self) -> StatusCode {
        match sealed::Sealed::status(self) {
            Ok(status) => status,
            Err(code) => panic!("`{code}` is not a status code, which is 100 to 999"),
        }
    }
}

/// A header field a test wrote as text.
///
/// # Panics
///
/// Panics when `name` or `value` is not one HTTP can carry.
#[track_caller]
fn field(name: &str, value: &str) -> (HeaderName, HeaderValue) {
    let Ok(name) = HeaderName::from_bytes(name.as_bytes()) else {
        panic!("`{name}` is not a header name")
    };
    let Ok(field_value) = HeaderValue::from_str(value) else {
        panic!("`{value}` is not a header value")
    };
    (name, field_value)
}

/// Whether `reference` opens with a URI scheme, `ALPHA *( ALPHA / DIGIT /
/// "+" / "-" / "." ) ":"` (RFC 3986 section 3.1): an absolute URI does, and
/// a relative reference cannot, since section 4.2 bars a colon from its
/// first segment.
fn has_scheme(reference: &str) -> bool {
    reference.split_once(':').is_some_and(|(scheme, _)| {
        let mut octets = scheme.bytes();
        octets
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && octets.all(|octet| octet.is_ascii_alphanumeric() || b"+-.".contains(&octet))
    })
}

/// The elements of one list-based field line (RFC 9110 section 5.6.1):
/// split at each comma outside a `quoted-string`, with the optional
/// whitespace around each trimmed and the empty ones a recipient ignores
/// dropped.
fn list_elements(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = Some(line);
    std::iter::from_fn(move || {
        let piece = rest?;
        let Some(at) = crate::http::unquoted_position(piece, b',') else {
            return rest.take();
        };
        rest = Some(&piece[at + 1..]);
        Some(&piece[..at])
    })
    .map(<[u8]>::trim_ascii)
    .filter(|element| !element.is_empty())
}

/// The list fields whose elements are methods, which compare case-sensitively
/// (RFC 9110 section 9.1) where most listed tokens do not.
const METHOD_LISTS: [HeaderName; 2] = [
    crate::http::header::ALLOW,
    crate::http::header::ACCESS_CONTROL_ALLOW_METHODS,
];

/// Whether `element` is the list member `member`: in any ASCII case where
/// `member` is a `token` and the field lists no `methods`, as the tokens
/// most list fields carry compare (field names, connection options and
/// content codings: RFC 9110 sections 5.1, 7.6.1 and 8.4.1), and octet for
/// octet otherwise, as a method, a `quoted-string` or a parameter's value
/// does.
fn lists_member(element: &[u8], member: &[u8], methods: bool) -> bool {
    if !methods && crate::http::is_token(member) {
        crate::http::eq_ignore_ascii_case(element, member)
    } else {
        element == member
    }
}

/// Whether `pointer` is an RFC 6901 JSON pointer: empty, or `/`-prefixed
/// reference tokens in which every `~` opens `~0` or `~1`.
#[cfg(feature = "json")]
fn is_json_pointer(pointer: &str) -> bool {
    (pointer.is_empty() || pointer.starts_with('/'))
        && pointer
            .split('~')
            .skip(1)
            .all(|escaped| escaped.starts_with(['0', '1']))
}

/// `n responses`, or `1 response`, for an assertion message that counts them.
fn responses(count: usize) -> String {
    if count == 1 {
        "1 response".to_owned()
    } else {
        format!("{count} responses")
    }
}

/// What ends one Server-Sent Event record: the blank line after its fields.
const EVENT_DELIMITER: &str = "\n\n";

/// The event one record between [`EVENT_DELIMITER`]s carries, or `None` for
/// a record that is blank or only comments: a keep-alive, not an event.
fn parse_event(record: &str) -> Option<TestEvent> {
    let mut event = TestEvent::default();
    let mut data: Vec<&str> = Vec::new();
    let mut carried = false;

    for line in record.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.strip_prefix(' ').unwrap_or(value);

        match name {
            // Comments (empty name) and unknown fields fall to `_`.
            "data" => {
                data.push(value);
                carried = true;
            }
            "id" => {
                event.id = Some(value.to_owned());
                carried = true;
            }
            "event" => {
                event.event = Some(value.to_owned());
                carried = true;
            }
            "retry" => {
                event.retry = value.parse().ok();
                carried = true;
            }
            _ => {}
        }
    }

    carried.then(|| {
        event.data = data.join("\n");
        event
    })
}

/// One Server-Sent Event, parsed, as a test reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestEvent {
    /// The `data` value, with a multi-line one rejoined.
    pub data: String,
    /// The `event` name, which a client's listener matches on.
    pub event: Option<String>,
    /// The `id`, which a client returns as `Last-Event-ID` on reconnect.
    pub id: Option<String>,
    /// The `retry` advice, in milliseconds.
    pub retry: Option<u64>,
}

impl TestEvent {
    /// The `data` value parsed as JSON.
    ///
    /// # Panics
    ///
    /// Panics when `data` is not the JSON `T`.
    #[cfg(feature = "json")]
    #[must_use]
    #[track_caller]
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> T {
        match serde_json::from_str(&self.data) {
            Ok(value) => value,
            Err(error) => panic!("`{}` is not the expected JSON: {error}", self.data),
        }
    }
}

/// The members RFC 9457 section 3.1 registers, which no extension may be.
const REGISTERED_MEMBERS: [&str; 5] = ["type", "title", "status", "detail", "instance"];

/// An RFC 9457 problem document, as [`TestResponse::problem`] read it.
///
/// The members section 3.1 registers are typed; every other member is an
/// extension, read by [`extension`](Self::extension).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TestProblem {
    /// The `type` URI, `about:blank` where the document omits it (RFC 9457
    /// section 3.1.1).
    pub type_uri: String,
    /// The `title`.
    pub title: Option<String>,
    /// The `status` member, which is not necessarily the status line.
    pub status: Option<u16>,
    /// The `detail`.
    pub detail: Option<String>,
    /// The `instance` URI.
    pub instance: Option<String>,
    /// Every member the five above are not.
    extensions: Map<String, Value>,
}

impl TestProblem {
    /// The extension member `name`, deserialized; `None` when the document
    /// does not carry it.
    ///
    /// # Panics
    ///
    /// Panics when `name` is one of the five registered members, which are
    /// read from their fields and would otherwise read as absent here, and
    /// when the member is present but not a `T`.
    #[must_use]
    #[track_caller]
    pub fn extension<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        assert!(
            !REGISTERED_MEMBERS.contains(&name),
            "`{name}` is a member RFC 9457 registers, not an extension; read its field"
        );
        let value = self.extensions.get(name)?;
        match T::deserialize(value) {
            Ok(extension) => Some(extension),
            Err(error) => panic!(
                "the problem document's `{name}` is not a `{}`: {error}\n{name}: {value}",
                std::any::type_name::<T>()
            ),
        }
    }
}
