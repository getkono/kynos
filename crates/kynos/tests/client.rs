//! What a test can say about a request and about the response it got.
//!
//! One reason: `conformance.rs` proves the *harness* works by pointing it at a
//! service; this covers the client's own surface, which is the half a suite
//! actually writes against. A setter nobody exercises is a setter that compiles
//! and does nothing.

#![cfg(all(
    feature = "macros",
    feature = "json",
    feature = "form",
    feature = "cookie",
    feature = "test-util"
))]

use kynos::{
    Router,
    error::problem::PointerError,
    extract::params::header::Headers,
    http::{Method, StatusCode},
    prelude::*,
    response::{
        cookie::{Cookie, SameSite},
        headers::WithHeaders,
        status::{NoContent, Redirect},
    },
    test::TestClient,
};
use serde::{Deserialize, Serialize};

/// Echoed back so a test can see what arrived.
#[derive(Schema, Serialize, Deserialize)]
struct Seen {
    method: String,
    query: Option<String>,
    cookie: Option<String>,
    content_type: Option<String>,
    body: String,
    peer: String,
}

/// What `/echo` accepts as a query string.
#[allow(dead_code)]
#[derive(Schema, QueryParams, Serialize, Deserialize)]
struct Filter {
    limit: Option<u32>,
    label: Option<String>,
}

/// Reports what the request carried.
#[kynos::post("/echo")]
async fn echo(
    kynos::extract::connection::ConnectInfo(peer): kynos::extract::connection::ConnectInfo,
    Headers(head): Headers<Head>,
    body: kynos::extract::body::text::Text,
) -> Json<Seen> {
    Json(Seen {
        method: "POST".to_owned(),
        query: head.query.clone(),
        cookie: head.cookie.clone(),
        content_type: head.content_type.clone(),
        body: body.0,
        peer: peer.to_string(),
    })
}

/// The fields `/echo` reports back.
#[allow(dead_code)]
#[derive(HeaderParams)]
struct Head {
    #[header(rename = "X-Query")]
    query: Option<String>,
    #[header(rename = "Cookie")]
    cookie: Option<String>,
    #[header(rename = "X-Content-Type")]
    content_type: Option<String>,
}

/// Decodes a form body, so the setter is checked against a real decoder.
#[kynos::post("/form")]
async fn form(
    kynos::extract::body::form::Form(filter): kynos::extract::body::form::Form<Filter>,
) -> Json<Seen> {
    Json(Seen {
        method: "POST".to_owned(),
        query: filter.label,
        cookie: None,
        content_type: Some("application/x-www-form-urlencoded".to_owned()),
        body: filter
            .limit
            .map(|limit| limit.to_string())
            .unwrap_or_default(),
        peer: String::new(),
    })
}

/// Answers a HEAD, which the router routes separately from a GET.
#[kynos::head("/probe")]
async fn probe() -> NoContent {
    NoContent
}

/// Answers an OPTIONS.
#[kynos::options("/probe")]
async fn probe_options() -> NoContent {
    NoContent
}

/// Sets two cookies, which HTTP forbids comma-joining into one field.
#[kynos::get("/session")]
async fn session() -> WithHeaders<NoContent, kynos::response::cookie::SetCookieHeaders> {
    WithHeaders::new(
        NoContent,
        vec![
            Cookie::new("session", "abc123")
                .http_only()
                .same_site(SameSite::Strict),
            Cookie::new("theme", "dark").path("/"),
        ]
        .into(),
    )
}

/// The `X-Opaque` field's value as octets, which no derived group can hold,
/// since a derived field reads text.
struct Opaque(Vec<u8>);

impl kynos::extract::params::header::HeaderParams for Opaque {
    const NAMES: &'static [&'static str] = &["x-opaque"];
}

impl kynos::extract::params::header::DecodeHeaders for Opaque {
    const FALLIBLE: bool = false;

    fn decode(
        headers: &kynos::http::HeaderMap,
    ) -> Result<Self, kynos::error::rejection::HeaderRejection> {
        Ok(Self(
            headers
                .get("x-opaque")
                .map(|value| value.as_bytes().to_vec())
                .unwrap_or_default(),
        ))
    }
}

/// Reports the `X-Opaque` octets that arrived.
#[kynos::get("/opaque")]
async fn opaque(Headers(Opaque(octets)): Headers<Opaque>) -> Json<Vec<u8>> {
    Json(octets)
}

/// Sends the client somewhere else.
#[kynos::get("/old")]
async fn old() -> Redirect<308> {
    Redirect::to(Location::from_static("/new"))
}

fn service() -> kynos::router::service::Service<()> {
    Router::<()>::new()
        .mount(kynos::routes![
            echo,
            form,
            probe,
            probe_options,
            session,
            opaque,
            old
        ])
        .build(())
        .expect("a describable router")
}

fn client() -> TestClient<()> {
    TestClient::new(service())
}

// --- Methods the router accepted and nothing could send -------------------

#[tokio::test]
async fn head_and_options_are_reachable() {
    let client = client();

    assert_eq!(
        client.head("/probe").send().await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        client.options("/probe").send().await.status(),
        StatusCode::NO_CONTENT
    );
}

/// Reports the filter a `QUERY` carried as its content.
#[cfg(feature = "openapi32")]
#[kynos::query("/search")]
async fn search(Json(filter): Json<Filter>) -> Json<Filter> {
    Json(filter)
}

/// `query` sends a `QUERY` with its content, which reaches the operation
/// `#[kynos::query]` declared, and the response names the method it answers.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn query_is_reachable_with_its_content() {
    let client = TestClient::new(
        Router::<()>::new()
            .mount(kynos::routes![search])
            .build(())
            .expect("a describable router"),
    );

    let response = client
        .query("/search")
        .json(&Filter {
            limit: Some(3),
            label: Some("weekly".to_owned()),
        })
        .send()
        .await;

    response.assert_status(200);
    assert_eq!(response.method().as_str(), "QUERY");
    let echoed: Filter = response.json();
    assert_eq!(echoed.limit, Some(3));
    assert_eq!(echoed.label.as_deref(), Some("weekly"));
}

/// A method Kynos routes but this type does not name is still sendable.
#[tokio::test]
async fn any_method_can_be_sent() {
    let refused = client().method(Method::PUT, "/probe").send().await;

    // Reached the router, and declined for the right reason: nothing in this
    // service implements `PUT`.
    assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED);
}

/// A method named as text reaches the operation registered for it, as a
/// table of cases names one.
#[tokio::test]
async fn a_method_named_as_text_is_sent_as_that_method() {
    for (method, status) in [("HEAD", 204), ("OPTIONS", 204), ("PUT", 501)] {
        let response = client().method(method, "/probe").send().await;
        response.assert_status(status);
        assert_eq!(response.method().as_str(), method);
    }
}

// --- What a request can carry ---------------------------------------------

#[tokio::test]
async fn a_request_carries_a_query_a_cookie_a_body_and_a_peer() {
    let seen: Seen = client()
        .post("/echo")
        .query_string(&Filter {
            limit: Some(10),
            label: Some("a b".to_owned()),
        })
        .cookie("session", "abc123")
        .cookie("theme", "dark")
        .text("hello")
        .header("x-content-type", "text/plain; charset=utf-8")
        .header("x-query", "limit=10&label=a+b")
        .peer(([203, 0, 113, 7], 4242).into())
        .send()
        .await
        .json();

    assert_eq!(seen.body, "hello");
    // Section 5.4: several cookies are one field, separated by `; `.
    assert_eq!(seen.cookie.as_deref(), Some("session=abc123; theme=dark"));
    assert_eq!(seen.peer, "203.0.113.7:4242");
    assert_eq!(seen.query.as_deref(), Some("limit=10&label=a+b"));
}

/// What a client sets once reaches the service on each request, and the
/// `Cookie` field a request assembles replaces a default one whole.
#[tokio::test]
async fn client_defaults_reach_the_service_until_a_request_sets_its_own() {
    let client = client()
        .with_peer(([192, 0, 2, 10], 40000).into())
        .with_default_header("cookie", "session=default")
        .with_default_header("x-query", "from-client");

    let defaulted: Seen = client.post("/echo").text("").send().await.json();
    assert_eq!(defaulted.peer, "192.0.2.10:40000");
    assert_eq!(defaulted.cookie.as_deref(), Some("session=default"));
    assert_eq!(defaulted.query.as_deref(), Some("from-client"));

    let own: Seen = client
        .post("/echo")
        .text("")
        .cookie("session", "abc123")
        .peer(([203, 0, 113, 7], 4242).into())
        .send()
        .await
        .json();
    assert_eq!(own.peer, "203.0.113.7:4242");
    assert_eq!(own.cookie.as_deref(), Some("session=abc123"));
    assert_eq!(own.query.as_deref(), Some("from-client"));
}

/// The client the router resolved, or `none` when it resolved none.
#[kynos::get("/origin")]
async fn origin(forwarded: kynos::http::forwarded::Forwarded) -> kynos::extract::body::text::Text {
    kynos::extract::body::text::Text(
        forwarded
            .client()
            .map_or_else(|| "none".to_owned(), |client| client.to_string()),
    )
}

/// A client built `new` sends from loopback over a connection, so a policy
/// trusting `127.0.0.1` believes the forwarding field it relays, and with
/// none relayed resolves the loopback peer itself, as `with_peer` documents.
#[tokio::test]
async fn a_policy_trusting_loopback_reads_what_a_new_client_forwards() {
    use kynos::http::forwarded::{ProxyHeader, TrustedProxies};

    let client = TestClient::new(
        Router::<()>::new()
            .mount(kynos::routes![origin])
            .trusted_proxies(TrustedProxies::addresses(
                ProxyHeader::Forwarded,
                [std::net::Ipv4Addr::LOCALHOST.into()],
            ))
            .build(())
            .expect("a describable router"),
    );

    let forwarded = client
        .get("/origin")
        .header("forwarded", "for=203.0.113.7")
        .send()
        .await;
    assert_eq!(forwarded.text(), "203.0.113.7");

    let direct = client.get("/origin").send().await;
    assert_eq!(direct.text(), "127.0.0.1");
}

// --- Through a server -----------------------------------------------------

/// Through a server, a request reaches the handler with its fields, its body
/// and its peer; with no peer set, the connection is from loopback.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_request_through_a_server_carries_its_fields_body_and_peer() {
    let client = TestClient::through_server(kynos::server::Server::new(service()));

    let own: Seen = client
        .post("/echo")
        .cookie("session", "abc123")
        .header("x-query", "limit=10")
        .body_stream("text/plain; charset=utf-8", chunks(&["hel", "lo"]))
        .peer(([203, 0, 113, 7], 4242).into())
        .send()
        .await
        .json();
    assert_eq!(own.body, "hello");
    assert_eq!(own.cookie.as_deref(), Some("session=abc123"));
    assert_eq!(own.query.as_deref(), Some("limit=10"));
    assert_eq!(own.peer, "203.0.113.7:4242");

    let defaulted: Seen = client.post("/echo").text("").send().await.json();
    assert_eq!(defaulted.peer, "127.0.0.1:0");
}

/// With no peer set, a request arrives from the same loopback peer whether
/// the service is driven directly or through a server, so a test moved
/// between the two sees one client.
#[cfg(feature = "server")]
#[tokio::test]
async fn both_in_process_transports_default_to_one_loopback_peer() {
    let direct: Seen = client().post("/echo").text("").send().await.json();
    let served: Seen = TestClient::through_server(kynos::server::Server::new(service()))
        .post("/echo")
        .text("")
        .send()
        .await
        .json();

    assert_eq!(direct.peer, "127.0.0.1:0");
    assert_eq!(served.peer, direct.peer);
}

/// A body ending short of its declared length breaks the message off, as a
/// client whose connection broke does, so no response arrives to assert on.
#[cfg(feature = "server")]
#[tokio::test]
#[should_panic(expected = "POST /echo: no response arrived")]
async fn a_body_short_of_its_length_through_a_server_gets_no_response() {
    let _ = TestClient::through_server(kynos::server::Server::new(service()))
        .post("/echo")
        .body_stream("text/plain; charset=utf-8", chunks(&["hi"]))
        .content_length(5)
        .send()
        .await;
}

/// A server `serve_io` would refuse is refused when the client is built,
/// before any request is written.
#[cfg(feature = "server")]
#[test]
#[should_panic(expected = "a server `serve_io` refuses cannot be tested through: ")]
fn a_server_serve_io_refuses_cannot_be_tested_through() {
    let server = kynos::server::Server::new(service())
        .request_body_idle_timeout(Some(std::time::Duration::ZERO));
    let _ = TestClient::through_server(server);
}

// --- Over a socket ---------------------------------------------------------

/// `server` serving on a spawned task, on a loopback port.
#[cfg(feature = "server")]
async fn spawned(server: kynos::server::Server<()>) -> kynos::server::Running<()> {
    server
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn()
}

/// Over a socket, a request reaches the handler with its fields and its body
/// from the connection's own loopback address, and its response conforms to
/// the description of the service the server runs.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_request_over_a_socket_carries_its_fields_and_body_from_its_own_address() {
    let running = spawned(kynos::server::Server::new(service())).await;
    let client = TestClient::connect(&running);

    let seen: Seen = client
        .post("/echo")
        .cookie("session", "abc123")
        .header("x-query", "limit=10")
        .body_stream("text/plain; charset=utf-8", chunks(&["hel", "lo"]))
        .send()
        .await
        .expect_status(200)
        .json();
    assert_eq!(seen.body, "hello");
    assert_eq!(seen.cookie.as_deref(), Some("session=abc123"));
    assert_eq!(seen.query.as_deref(), Some("limit=10"));
    let peer: std::net::SocketAddr = seen.peer.parse().expect("a socket address");
    assert!(peer.ip().is_loopback(), "{peer}");
    assert_ne!(peer.port(), 0, "the peer is the socket's own port");

    client.assert_conformance();
    running
        .shutdown()
        .await
        .expect("an idle server drains cleanly");
}

/// Graceful shutdown is the listener's: once it ends, the listener is closed,
/// and a request the client still sends is refused rather than answered.
#[cfg(feature = "server")]
#[tokio::test]
#[should_panic(expected = "HEAD /probe: no response arrived: ")]
async fn a_request_over_a_socket_once_its_server_shut_down_is_refused() {
    let running = spawned(kynos::server::Server::new(service())).await;
    let client = TestClient::connect(&running);
    client.head("/probe").send().await.assert_status(204);
    running
        .shutdown()
        .await
        .expect("an idle server drains cleanly");

    let _ = client.head("/probe").send().await;
}

/// `client`'s answer to a stalled `POST /echo` on the real clock, or a panic
/// once five seconds pass: far past the millisecond the in-process client
/// waits, and far short of the 30 seconds a server waits by default.
#[cfg(feature = "server")]
async fn stalled(client: &TestClient<()>) -> kynos::test::TestResponse {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        client
            .post("/echo")
            .stalled_body("text/plain; charset=utf-8")
            .send(),
    )
    .await
    .expect("a stalled body is answered without waiting out the default limit")
}

/// In process, a stalled body's read fails after a millisecond, so the 408
/// arrives on the real clock with no pause, closing the connection as a
/// served one does.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_stalled_body_is_answered_408_at_once() {
    let reply = stalled(&client()).await;

    reply.assert_status(StatusCode::REQUEST_TIMEOUT);
    assert_eq!(reply.header("connection"), Some("close"));
    assert!(
        reply
            .text()
            .contains("the request body sent nothing for 1ms"),
        "{}",
        reply.text()
    );
}

/// Through a server, a stalled body is the server's to end, at its own limit
/// rather than the in-process one.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_stalled_body_through_a_server_is_answered_at_its_limit() {
    let server = kynos::server::Server::new(service())
        .request_body_idle_timeout(Some(std::time::Duration::from_millis(20)));
    let reply = stalled(&TestClient::through_server(server)).await;

    reply.assert_status(StatusCode::REQUEST_TIMEOUT);
    assert!(
        reply
            .text()
            .contains("the request body sent nothing for 20ms"),
        "{}",
        reply.text()
    );
}

/// Until told otherwise, a body that sent its first octets and stalled is
/// held to a server's default idle timeout, and answered exactly then.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_stalled_body_is_held_to_the_server_default() {
    let (reply, waited) = client()
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "hel")
        .send_timed()
        .await;

    reply.assert_status(StatusCode::REQUEST_TIMEOUT);
    assert_answered_at(
        waited,
        kynos::server::Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT,
    );
}

/// A stalled body meets the bound a server would answer it with: under a
/// server's default idle timeout, the transport's 408 comes before an
/// operation's own longer deadline; with none, that deadline answers, at its
/// own moment.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_stalled_body_is_answered_by_the_bound_a_server_would_meet_first() {
    const DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);
    let deadlined = || {
        TestClient::new(
            Router::<()>::new()
                .group(
                    kynos::router::group::Group::<()>::new("/")
                        .intercept(kynos::middleware::limits::timeout::Timeout::new(DEADLINE))
                        .mount(kynos::routes![echo]),
                )
                .build(())
                .expect("a describable router"),
        )
    };

    let (reply, waited) = deadlined()
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "hel")
        .send_timed()
        .await;
    reply.assert_status(StatusCode::REQUEST_TIMEOUT);
    assert!(
        reply
            .text()
            .contains("the request body sent nothing for 30s")
    );
    assert_answered_at(
        waited,
        kynos::server::Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT,
    );

    let (reply, waited) = deadlined()
        .with_request_body_idle_timeout(None)
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "hel")
        .send_timed()
        .await;
    reply.assert_status(StatusCode::REQUEST_TIMEOUT);
    assert!(
        reply
            .text()
            .contains("the handler did not finish within 60s")
    );
    assert_answered_at(waited, DEADLINE);
}

/// Through a server, a body that sent its first octets and stalled meets that
/// server's own idle timeout, and `send_timed` reads it answered at that
/// moment rather than at the default.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_stalled_body_through_a_server_is_answered_at_its_own_idle_timeout() {
    const IDLE: std::time::Duration = std::time::Duration::from_secs(45);
    let server = kynos::server::Server::new(service()).request_body_idle_timeout(Some(IDLE));

    let (reply, waited) = TestClient::through_server(server)
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "hel")
        .content_length(10)
        .send_timed()
        .await;

    reply.assert_status(StatusCode::REQUEST_TIMEOUT);
    assert!(
        reply
            .text()
            .contains("the request body sent nothing for 45s"),
        "{}",
        reply.text()
    );
    assert_answered_at(waited, IDLE);
}

/// That `waited` is `deadline`, as tokio's millisecond timer reaches it.
#[cfg(feature = "server")]
fn assert_answered_at(waited: std::time::Duration, deadline: std::time::Duration) {
    let resolution = std::time::Duration::from_millis(1);
    assert!(
        (deadline..=deadline + resolution).contains(&waited),
        "answered after {waited:?}, not at {deadline:?}"
    );
}

/// The idle timeout a client is given holds every body, a declared one, a
/// chunked one and a `stalled_body`, as a server given it would.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_client_holds_every_body_to_the_idle_timeout_it_was_given() {
    const IDLE: std::time::Duration = std::time::Duration::from_millis(20);
    let client = client().with_request_body_idle_timeout(Some(IDLE));

    let declared = client
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "hel")
        .content_length(10);
    let chunked = client
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "");
    let stalled = client
        .post("/echo")
        .stalled_body("text/plain; charset=utf-8");
    for request in [declared, chunked, stalled] {
        let (reply, waited) = request.send_timed().await;
        reply.assert_status(StatusCode::REQUEST_TIMEOUT);
        assert!(
            reply
                .text()
                .contains("the request body sent nothing for 20ms"),
            "{}",
            reply.text()
        );
        assert_answered_at(waited, IDLE);
    }
}

/// With no idle timeout, nothing in the transport answers a stalled body, so
/// only the operation's own bounds could: `/echo` has none, and an hour
/// passes unanswered.
#[cfg(feature = "server")]
#[tokio::test(start_paused = true)]
async fn without_an_idle_timeout_the_transport_never_answers_a_stall() {
    let client = client().with_request_body_idle_timeout(None);
    let sent = client
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "hel")
        .send();

    tokio::time::timeout(std::time::Duration::from_secs(60 * 60), sent)
        .await
        .expect_err("no bound answers the stall");
}

/// A declared length past the operation's limit is refused from the head,
/// with no time spent waiting on the body.
#[cfg(feature = "server")]
#[tokio::test]
async fn a_stalled_body_declared_past_the_limit_is_refused_at_once() {
    let (reply, waited) = client()
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "")
        .content_length(kynos::extract::body::limit::DEFAULT_LIMIT + 1)
        .send_timed()
        .await;

    reply.assert_status(StatusCode::PAYLOAD_TOO_LARGE);
    assert!(waited.is_zero(), "{waited:?}");
}

/// First octets that fill the declared length are a whole body, not a
/// stalled one, so the request is refused rather than sent.
#[cfg(feature = "server")]
#[tokio::test]
#[should_panic(expected = "POST /echo: `stalled_after` sends 3 octet(s) of a body declared 3 long")]
async fn a_stalled_body_its_first_octets_fill_is_refused() {
    let _ = client()
        .post("/echo")
        .stalled_after("text/plain; charset=utf-8", "hel")
        .content_length(3)
        .send()
        .await;
}

/// A zero idle timeout is refused, as a server refuses it.
#[cfg(feature = "server")]
#[test]
#[should_panic(expected = "request_body_idle_timeout must be non-zero when enabled")]
fn a_zero_idle_timeout_is_refused() {
    let _ = client().with_request_body_idle_timeout(Some(std::time::Duration::ZERO));
}

/// A client sent through a server holds bodies to that server's setting, so
/// setting another on the client is refused rather than ignored.
#[cfg(feature = "server")]
#[test]
#[should_panic(expected = "a client built `through_server` holds a body to its server's")]
fn a_served_client_refuses_an_idle_timeout_of_its_own() {
    let _ = TestClient::through_server(kynos::server::Server::new(service()))
        .with_request_body_idle_timeout(None);
}

// --- A stalled head ----------------------------------------------------------

/// `service` behind a server whose header-read timeout is `timeout`.
#[cfg(all(feature = "server", feature = "http1"))]
fn reading_heads_for(timeout: std::time::Duration) -> kynos::server::Server<()> {
    kynos::server::Server::new(service()).http1(
        kynos::server::protocol::http1::Http1Config::default().header_read_timeout(Some(timeout)),
    )
}

/// Through a server, a head missing only its blank line is never read as
/// complete: the server closes the connection at its header-read deadline,
/// on the paused clock, having written nothing. Ten seconds is short of
/// HTTP/2's 30-second idle timeout, which bounds the first head too.
#[cfg(all(feature = "server", feature = "http1"))]
#[tokio::test(start_paused = true)]
async fn a_stalled_head_through_a_server_is_closed_at_its_header_read_timeout() {
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
    let closed = TestClient::through_server(reading_heads_for(TIMEOUT))
        .get("/probe")
        .header("host", "example.test")
        .send_stalled_head()
        .await;

    assert_answered_at(closed.after(), TIMEOUT);
    assert!(closed.received().is_empty(), "{:?}", closed.received());
    assert!(!closed.is_reset(), "a deadline close is an orderly one");
}

/// Over a real socket, the listener's connection is closed at the same
/// deadline, never before it, and with nothing written.
#[cfg(all(feature = "server", feature = "http1"))]
#[tokio::test]
async fn a_stalled_head_over_a_socket_is_closed_at_its_header_read_timeout() {
    const TIMEOUT: std::time::Duration = std::time::Duration::from_millis(20);
    let running = spawned(reading_heads_for(TIMEOUT)).await;

    let closed = TestClient::connect(&running)
        .get("/probe")
        .send_stalled_head()
        .await;

    assert!(
        closed.after() >= TIMEOUT,
        "closed after {:?}",
        closed.after()
    );
    assert!(closed.received().is_empty(), "{:?}", closed.received());
    assert!(!closed.is_reset(), "a deadline close is an orderly one");
    running
        .shutdown()
        .await
        .expect("an idle server drains cleanly");
}

/// A head past the server's buffer is answered `431` and hung up on with the
/// rest of it unread, so the close is a reset rather than an orderly one: the
/// write the server stopped reading is refused. A megabyte is past both
/// HTTP/1's default buffer and what the duplex holds beside it.
#[cfg(all(feature = "server", feature = "http1"))]
#[tokio::test]
async fn a_stalled_head_past_the_servers_buffer_is_answered_and_reset() {
    let closed = TestClient::through_server(kynos::server::Server::new(service()))
        .get("/probe")
        .header("x-padding", &"a".repeat(1 << 20))
        .send_stalled_head()
        .await;

    assert!(closed.is_reset());
    assert!(
        closed
            .received()
            .starts_with(b"HTTP/1.1 431 Request Header Fields Too Large\r\n"),
        "{:?}",
        String::from_utf8_lossy(closed.received())
    );
}

/// Once the listener is closed, the connection is refused, which is a failure
/// rather than a close the server chose.
#[cfg(all(feature = "server", feature = "http1"))]
#[tokio::test]
#[should_panic(expected = "GET /probe: the connection failed before the server closed it: ")]
async fn a_stalled_head_once_its_server_shut_down_is_refused() {
    let running = spawned(kynos::server::Server::new(service())).await;
    let client = TestClient::connect(&running);
    running
        .shutdown()
        .await
        .expect("an idle server drains cleanly");

    let _ = client.get("/probe").send_stalled_head().await;
}

/// A client with no connection has no head to stall, so the request is
/// refused rather than answered some other way.
#[cfg(all(feature = "server", feature = "http1"))]
#[test]
#[should_panic(
    expected = "GET /probe: a client built with `TestClient::new` has no connection to stall a head on"
)]
fn a_stalled_head_without_a_connection_is_refused() {
    drop(client().get("/probe").send_stalled_head());
}

/// A body never follows a head that never ends, so setting one is refused
/// rather than silently dropped.
#[cfg(all(feature = "server", feature = "http1"))]
#[test]
#[should_panic(
    expected = "POST /echo: a stalled head never ends, so the body set on it is never sent"
)]
fn a_stalled_head_with_a_body_is_refused() {
    drop(
        TestClient::through_server(kynos::server::Server::new(service()))
            .post("/echo")
            .text("hello")
            .send_stalled_head(),
    );
}

/// A value `header` cannot spell, `obs-text` that is not UTF-8, reaches the
/// service octet for octet.
#[tokio::test]
async fn an_opaque_header_value_arrives_as_sent() {
    let octets: Vec<u8> = client()
        .get("/opaque")
        .header_bytes("x-opaque", b"caf\xe9\xff")
        .send()
        .await
        .json();

    assert_eq!(octets, b"caf\xe9\xff");
}

/// No field value holds a control character other than horizontal tab.
#[test]
#[should_panic(expected = "`a\\x00b` is not a header value")]
fn an_octet_no_field_value_can_hold_panics() {
    let _ = client().get("/opaque").header_bytes("x-opaque", b"a\0b");
}

/// A form body is encoded, labelled, and decodable by a handler that wants one.
///
/// Asserted against a real decoder rather than an echo, because the media type
/// is half of what the setter does: a body encoded correctly and labelled
/// `text/plain` is refused with a 415, and an echo would not have noticed.
#[tokio::test]
async fn a_form_body_is_sent_as_a_form() {
    let seen: Seen = client()
        .post("/form")
        .form(&Filter {
            limit: Some(3),
            label: Some("weekly".to_owned()),
        })
        .send()
        .await
        .json();

    assert_eq!(seen.body, "3");
    assert_eq!(seen.query.as_deref(), Some("weekly"));
}

/// A multipart body is framed, labelled with its delimiter, and decodable by
/// `MultipartForm`, whether assembled part by part or written from the type
/// the handler reads; a part holding what a hand-picked delimiter would be
/// arrives whole.
#[cfg(feature = "multipart")]
mod multipart {
    use kynos::{
        Router,
        extract::body::multipart::{FilePart, MultipartForm},
        prelude::*,
        test::{TestClient, multipart::TestMultipart},
    };
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Schema, kynos::MultipartForm)]
    struct Import {
        source: String,
        file: FilePart,
    }

    /// What arrived, as text.
    #[derive(Debug, PartialEq, Schema, Serialize, Deserialize)]
    struct Received {
        source: String,
        file_name: Option<String>,
        content_type: Option<String>,
        bytes: String,
    }

    #[kynos::post("/imports")]
    async fn import(MultipartForm(import): MultipartForm<Import>) -> Json<Received> {
        Json(Received {
            source: import.source,
            file_name: import.file.file_name,
            content_type: import.file.content_type,
            bytes: String::from_utf8(import.file.bytes.to_vec()).expect("UTF-8 octets"),
        })
    }

    fn client() -> TestClient<()> {
        TestClient::new(
            Router::<()>::new()
                .mount(kynos::routes![import])
                .build(())
                .expect("a describable router"),
        )
    }

    /// Octets that open with what the encoder's first delimiter would be.
    const FRAMING: &str = "--kynos-boundary-0000000000000000\r\n";

    #[tokio::test]
    async fn a_multipart_body_assembled_part_by_part_is_read_by_its_decoder() {
        let response = client()
            .post("/imports")
            .multipart(TestMultipart::new().text("source", "mal_xml").file(
                "file",
                "list.xml",
                "application/xml",
                FRAMING,
            ))
            .send()
            .await;

        response.assert_status(200);
        assert_eq!(
            response.json::<Received>(),
            Received {
                source: "mal_xml".to_owned(),
                file_name: Some("list.xml".to_owned()),
                content_type: Some("application/xml".to_owned()),
                bytes: FRAMING.to_owned(),
            }
        );
    }

    #[tokio::test]
    async fn a_multipart_body_written_from_its_type_is_read_by_its_decoder() {
        let sent = Import {
            source: "csv".to_owned(),
            file: FilePart {
                file_name: Some("list.csv".to_owned()),
                content_type: Some("text/csv".to_owned()),
                bytes: "a,b".into(),
            },
        };
        let response = client().post("/imports").multipart(sent).send().await;

        response.assert_status(200);
        assert_eq!(
            response.json::<Received>(),
            Received {
                source: "csv".to_owned(),
                file_name: Some("list.csv".to_owned()),
                content_type: Some("text/csv".to_owned()),
                bytes: "a,b".to_owned(),
            }
        );
    }
}

/// A refusal the framework renders is asserted as a problem whole, and its
/// `errors` extension read as the type that wrote it rather than as raw JSON.
#[tokio::test]
async fn a_problem_is_asserted_whole_and_read_typed() {
    let reply = client()
        .post("/form")
        .body("application/x-www-form-urlencoded", "limit=many")
        .send()
        .await;

    let problem = reply.assert_problem(422, "about:blank").problem();
    assert_eq!(problem.status, Some(422));
    let errors: Vec<PointerError> = problem.extension("errors").expect("an `errors` member");
    assert_eq!(errors.len(), 1, "{errors:?}");
}

// --- A body sent in parts -------------------------------------------------

/// Yields each chunk in turn, then ends.
struct Chunks(std::slice::Iter<'static, &'static str>);

impl futures_core::Stream for Chunks {
    type Item = bytes::Bytes;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<bytes::Bytes>> {
        std::task::Poll::Ready(
            self.get_mut()
                .0
                .next()
                .map(|part| bytes::Bytes::from_static(part.as_bytes())),
        )
    }
}

fn chunks(parts: &'static [&'static str]) -> Chunks {
    Chunks(parts.iter())
}

/// A streamed body arrives whole, under the media type `Text` accepts; an
/// empty chunk is no frame and ends nothing.
#[tokio::test]
async fn a_streamed_body_arrives_whole() {
    let seen: Seen = client()
        .post("/echo")
        .body_stream("text/plain; charset=utf-8", chunks(&["hel", "", "lo"]))
        .send()
        .await
        .json();

    assert_eq!(seen.body, "hello");
}

/// A declared length ends the body where it says, across a chunk boundary and
/// whether the body was streamed or whole.
#[tokio::test]
async fn a_declared_length_ends_the_body_there() {
    let streamed: Seen = client()
        .post("/echo")
        .body_stream("text/plain; charset=utf-8", chunks(&["hel", "lo world"]))
        .content_length(5)
        .send()
        .await
        .json();
    assert_eq!(streamed.body, "hello");

    let whole: Seen = client()
        .post("/echo")
        .text("hello world")
        .content_length(5)
        .send()
        .await
        .json();
    assert_eq!(whole.body, "hello");
}

/// A body that ends short of its declared length fails the read, as a
/// connection closed mid-message does, rather than arriving as a shorter body.
#[tokio::test]
async fn a_body_short_of_its_declared_length_is_refused() {
    let reply = client()
        .post("/echo")
        .body_stream("text/plain; charset=utf-8", chunks(&["hi"]))
        .content_length(5)
        .send()
        .await;

    reply.assert_status(StatusCode::BAD_REQUEST);
    assert!(
        reply.text().contains("3 octet(s) short"),
        "{}",
        reply.text()
    );
}

/// A query string appends rather than replacing what the path already carries.
#[tokio::test]
async fn a_query_appends_to_a_path_that_has_one() {
    let seen: Seen = client()
        .post("/echo?page=2")
        .query_string(&Filter {
            limit: Some(1),
            label: None,
        })
        .text("")
        .header("x-query", "page=2&limit=1")
        .send()
        .await
        .json();

    assert_eq!(seen.query.as_deref(), Some("page=2&limit=1"));
}

// --- What a response can be asked ----------------------------------------

/// Two cookies reach the client as two, and are readable by name.
#[tokio::test]
async fn two_cookies_are_read_as_two() {
    let reply = client().get("/session").send().await;

    assert_eq!(reply.headers("set-cookie").len(), 2);
    reply
        .assert_cookie("session", "abc123")
        .assert_cookie("theme", "dark");

    // And the attributes are still on the field they belong to.
    assert!(
        reply
            .headers("set-cookie")
            .iter()
            .any(|field| field.contains("HttpOnly")),
        "{:?}",
        reply.headers("set-cookie")
    );
}

#[tokio::test]
async fn a_redirect_is_asserted_by_where_it_goes() {
    client()
        .get("/old")
        .send()
        .await
        .assert_redirect("/new")
        .assert_status(StatusCode::PERMANENT_REDIRECT);
}

#[tokio::test]
async fn a_header_can_be_read_and_asserted() {
    let reply = client().get("/session").send().await;

    assert_eq!(reply.header("nonexistent"), None);
    assert!(reply.header("set-cookie").is_some());
    reply.assert_no_header("nonexistent").assert_status(204);
}

/// A response names the request it answers as sent: the method, and the target
/// with the query string appended.
#[tokio::test]
async fn a_response_names_the_request_it_answers() {
    let reply = client()
        .post("/echo?page=2")
        .query_string(&Filter {
            limit: Some(1),
            label: None,
        })
        .text("")
        .send()
        .await;

    assert_eq!(reply.method(), Method::POST);
    assert_eq!(reply.path(), "/echo?page=2&limit=1");
}

/// A failing assertion opens with the request, so a loop over operations
/// reports which one failed.
#[tokio::test]
#[should_panic(
    expected = "PUT /probe -> 501: expected 204 No Content, received 501 Not Implemented"
)]
async fn a_failed_assertion_names_the_request() {
    client()
        .method(Method::PUT, "/probe")
        .send()
        .await
        .assert_status(204);
}

// --- Ranged and streamed responses ----------------------------------------
//
// The two assertions an acceptance contract names outright, and the two a suite
// otherwise has to hand-roll: a 206 is a `Content-Range` *and* a body that fills
// it, and a finite number of events has to be assertable without the stream
// closing first.

/// A recording, ranged.
#[kynos::get("/recording")]
async fn recording(
    range: kynos::response::range::Range<
        kynos::extract::body::binary::Binary<kynos::http::media::OctetStream>,
    >,
) -> Result<
    kynos::response::range::Ranged<
        kynos::extract::body::binary::Binary<kynos::http::media::OctetStream>,
    >,
    kynos::error::rejection::RangeRejection,
> {
    range.apply(kynos::extract::body::binary::Binary::new(
        &b"0123456789abcdef"[..],
    ))
}

fn ranged() -> TestClient<()> {
    TestClient::new(
        Router::<()>::new()
            .mount(kynos::routes![recording])
            .build(())
            .expect("a describable router"),
    )
}

/// A 206 is the field and the body together, not either alone.
#[tokio::test]
async fn a_part_is_asserted_as_a_field_and_a_body() {
    let reply = ranged()
        .get("/recording")
        .header("range", "bytes=4-9")
        .send()
        .await;

    reply.assert_part(4, 9, 16);
    assert_eq!(reply.bytes(), &b"456789"[..]);
}

/// The whole representation is still the whole representation.
#[tokio::test]
async fn no_range_is_the_whole_representation() {
    let reply = ranged().get("/recording").send().await;

    assert_eq!(reply.status(), StatusCode::OK);
    assert_eq!(reply.bytes(), &b"0123456789abcdef"[..]);
}

// --- Incremental SSE parsing ----------------------------------------------

/// A bounded feed, so a test can read every event without waiting for a close.
#[cfg(feature = "openapi32")]
struct Feed(u32);

#[cfg(feature = "openapi32")]
impl futures_core::Stream for Feed {
    type Item = Result<kynos::response::stream::sse::Event<Reading>, std::convert::Infallible>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        _context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        if self.0 >= 3 {
            return std::task::Poll::Ready(None);
        }
        let index = self.0;
        self.0 += 1;
        std::task::Poll::Ready(Some(Ok(kynos::response::stream::sse::Event::new(
            Reading {
                celsius: 20 + index,
            },
        )
        .event("reading")
        .id(format!("e{index}")))))
    }
}

/// The payload each event carries.
#[cfg(feature = "openapi32")]
#[derive(Schema, Serialize, Deserialize)]
struct Reading {
    celsius: u32,
}

#[cfg(feature = "openapi32")]
#[kynos::get("/feed")]
async fn feed() -> kynos::response::stream::sse::Sse<Feed> {
    kynos::response::stream::sse::Sse::new(Feed(0))
}

/// Three events are read as three, with their ids and names.
///
/// The assertion an acceptance contract names outright: "incremental test
/// parsing that can assert a finite number of events without waiting for the
/// stream to close". A suite without this counts `data:` lines by hand and gets
/// a multi-line value wrong the first time one appears.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_finite_feed_is_read_as_its_events() {
    let client = TestClient::new(
        Router::<()>::new()
            .mount(kynos::routes![feed])
            .build(())
            .expect("a describable router"),
    );

    let reply = client.get("/feed").send().await;
    let events = reply.events();

    assert_eq!(events.len(), 3);
    assert_eq!(events[0].event.as_deref(), Some("reading"));
    assert_eq!(events[0].id.as_deref(), Some("e0"));
    assert_eq!(events[0].json::<Reading>().celsius, 20);
    assert_eq!(events[2].id.as_deref(), Some("e2"));
    assert_eq!(events[2].json::<Reading>().celsius, 22);
}

// --- Body refusals driven from one template -------------------------------
//
// `assert_body_rejections` sends each refusal an operation reading a body
// declares, so a suite writes neither the five requests nor the limit.

/// What `POST /reports` reads.
#[allow(dead_code)]
#[derive(Schema, Deserialize)]
struct Report {
    title: String,
}

/// The field `POST /reports` refuses a request without, with a 400.
#[allow(dead_code)]
#[derive(HeaderParams)]
struct Tenant {
    #[header(rename = "X-Tenant")]
    tenant: String,
}

/// Files a report under a tenant.
#[kynos::post("/reports")]
async fn file_report(Headers(_tenant): Headers<Tenant>, Json(_report): Json<Report>) -> NoContent {
    NoContent
}

/// A service answering `POST /reports`, its body held to `limit` where one
/// is given.
fn reports(limit: Option<u64>) -> kynos::router::service::Service<()> {
    match limit {
        Some(limit) => Router::<()>::new()
            .mount(kynos::routes![file_report.intercept(
                kynos::middleware::limits::body_size::BodySize::new(limit)
            )])
            .build(()),
        None => Router::<()>::new()
            .mount(kynos::routes![file_report])
            .build(()),
    }
    .expect("a describable router")
}

/// Each refusal is sent with the template's field, answered as the
/// declared problem, and recorded: with the one success, every response the
/// operation declares is covered.
#[tokio::test]
async fn every_body_refusal_an_operation_declares_is_sent_from_one_template() {
    let client = TestClient::new(reports(None));

    client
        .assert_body_rejections(|| client.post("/reports").header("x-tenant", "acme"))
        .await;
    client
        .post("/reports")
        .header("x-tenant", "acme")
        .json(&serde_json::json!({ "title": "late" }))
        .send()
        .await
        .assert_status(204);

    client.assert_declared_responses_covered();
}

/// The 413 is sent past whatever limit covers the operation, here one above
/// the default, without the test stating it.
#[tokio::test]
async fn the_413_is_sent_past_the_operations_own_limit() {
    let client = TestClient::new(reports(Some(3 * 1024 * 1024)));

    client
        .assert_body_rejections(|| client.post("/reports").header("x-tenant", "acme"))
        .await;
}

/// Through a server, each refusal crosses the wire, the endless body
/// included, and the 408 is the server's own idle timeout's.
#[cfg(feature = "server")]
#[tokio::test]
async fn body_refusals_through_a_server_are_answered_on_the_wire() {
    let server = kynos::server::Server::new(reports(Some(64)))
        .request_body_idle_timeout(Some(std::time::Duration::from_millis(20)));
    let client = TestClient::through_server(server);

    client
        .assert_body_rejections(|| client.post("/reports").header("x-tenant", "acme"))
        .await;
}

/// Over a socket too, where the server stops reading the endless body at the
/// default limit and the 413 still arrives.
#[cfg(feature = "server")]
#[tokio::test]
async fn body_refusals_over_a_socket_are_answered() {
    let running = spawned(
        kynos::server::Server::new(reports(None))
            .request_body_idle_timeout(Some(std::time::Duration::from_millis(20))),
    )
    .await;
    let client = TestClient::connect(&running);

    client
        .assert_body_rejections(|| client.post("/reports").header("x-tenant", "acme"))
        .await;
    running
        .shutdown()
        .await
        .expect("an idle server drains cleanly");
}

/// A body the test names replaces the schema's candidate for the 422.
#[tokio::test]
async fn a_named_violating_body_is_sent_for_the_422() {
    let client = TestClient::new(reports(None));

    client
        .assert_body_rejections_violating(
            || client.post("/reports").header("x-tenant", "acme"),
            &serde_json::json!({ "title": 7 }),
        )
        .await;
}

/// A template missing what the operation reads first is answered with that
/// refusal instead, and the assertion names the request it sent.
#[tokio::test]
#[should_panic(expected = "POST /reports -> 400")]
async fn a_template_without_its_field_fails_at_the_first_refusal() {
    let client = TestClient::new(reports(None));

    client
        .assert_body_rejections(|| client.post("/reports"))
        .await;
}

/// A template beginning its request on another client is refused before
/// anything is sent, since that client's description and record are not the
/// ones asserted on.
#[tokio::test]
#[should_panic(
    expected = "POST /reports: the template begins its request on another client \
                           than the one asserting its refusals"
)]
async fn a_template_on_another_client_is_refused() {
    let client = TestClient::new(reports(None));
    let other = TestClient::new(reports(None));

    client
        .assert_body_rejections(|| other.post("/reports").header("x-tenant", "acme"))
        .await;
}

/// A template beginning another request on a later call is refused, since
/// the refusals were planned from the first.
#[tokio::test]
#[should_panic(
    expected = "POST /reports: the template began POST /reports?again on a later \
                           call; it must begin the same request each time"
)]
async fn a_template_beginning_another_request_later_is_refused() {
    let client = TestClient::new(reports(None));
    let calls = std::cell::Cell::new(0);

    client
        .assert_body_rejections(|| {
            calls.set(calls.get() + 1);
            let path = if calls.get() == 1 {
                "/reports"
            } else {
                "/reports?again"
            };
            client.post(path).header("x-tenant", "acme")
        })
        .await;
}

/// An operation reading no body has no body refusals to send.
#[tokio::test]
#[should_panic(expected = "HEAD /probe: `HEAD /probe` declares no `requestBody`")]
async fn an_operation_without_a_body_is_refused() {
    let client = client();

    client
        .assert_body_rejections(|| client.head("/probe"))
        .await;
}

/// Diagnostic for #1514, never merged: what a raw client reads once its write
/// of an over-limit body failed. Always panics, so the job log shows it.
#[cfg(feature = "server")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diag_1514_raw_client() {
    use std::{
        io::{Read, Write},
        net::{SocketAddr, TcpStream},
        time::Duration,
    };

    fn read_out(mut stream: &TcpStream) -> String {
        let (mut got, mut buffer) = (Vec::new(), vec![0; 65536]);
        let end = loop {
            match stream.read(&mut buffer) {
                Ok(0) => break "EOF".to_owned(),
                Ok(count) => got.extend_from_slice(&buffer[..count]),
                Err(error) => break format!("{:?} os {:?}", error.kind(), error.raw_os_error()),
            }
        };
        let head = String::from_utf8_lossy(&got[..got.len().min(40)]).into_owned();
        format!("{} octets {head:?} then {end}", got.len())
    }

    fn run(address: SocketAddr, label: &str, endless: bool, concurrent: bool) -> String {
        let mut stream = TcpStream::connect(address).expect("connects");
        let limit = Some(Duration::from_secs(5));
        stream.set_read_timeout(limit).expect("a read timeout");
        stream.set_write_timeout(limit).expect("a write timeout");
        let framing = if endless {
            "Transfer-Encoding: chunked"
        } else {
            "Content-Length: 5242880"
        };
        let head = format!(
            "POST /reports HTTP/1.1\r\nHost: x\r\nX-Tenant: acme\r\n\
             Content-Type: application/json\r\n{framing}\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).expect("writes the head");
        let reader = concurrent.then(|| {
            let stream = stream.try_clone().expect("clones");
            std::thread::spawn(move || read_out(&stream))
        });
        let spaces = vec![b' '; 65536];
        let chunk = if endless {
            [b"10000\r\n", &spaces[..], b"\r\n"].concat()
        } else {
            spaces
        };
        let cap = if endless { 1 << 29 } else { 5 << 20 };
        let (mut sent, mut failed) = (0, None);
        while sent < cap && failed.is_none() {
            match stream.write_all(&chunk) {
                Ok(()) => sent += chunk.len(),
                Err(error) => failed = Some((error.kind(), error.raw_os_error())),
            }
        }
        if failed.is_none() {
            std::thread::sleep(Duration::from_millis(500));
        }
        let read = match reader {
            Some(reader) => reader.join().expect("the reader ends"),
            None => read_out(&stream),
        };
        format!("DIAG1514 {label}: wrote {sent}, write error {failed:?}; read {read}")
    }

    let running = spawned(kynos::server::Server::new(reports(None))).await;
    let address = running.local_addrs()[0];
    let mut lines = Vec::new();
    for _ in 0..3 {
        for (label, endless, concurrent) in [
            ("endless, read after the write", true, false),
            ("5 MiB, read after the write", false, false),
            ("endless, read alongside", true, true),
            ("5 MiB, read alongside", false, true),
        ] {
            let ran = tokio::task::spawn_blocking(move || run(address, label, endless, concurrent));
            lines.push(ran.await.expect("a run"));
        }
    }
    panic!("DIAG1514, always a failure:\n{}", lines.join("\n"));
}
