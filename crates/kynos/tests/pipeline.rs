//! The route attribute, `routes!`, `mount` and `build` typecheck end to end.
//!
//! This is the hole the API-skeleton milestone existed to close. Before it,
//! `Handler` had no implementations and no way to acquire any, so an
//! attribute-annotated function produced a type that nothing could mount.
//!
//! What it proves is that the *types* line up: that an `async fn` is a
//! `Handler`, that `routes!` collects one, that `Endpoints` accepts what it
//! collects, and that a handler asking for a dependency reaches the context
//! that supplies it. The handlers are given real bodies so the collection
//! assertions can count what actually landed, which is the part a typecheck
//! cannot say.

#![cfg(all(feature = "macros", feature = "json"))]
#![allow(dead_code)]

use kynos::{
    Provider, Schema,
    di::inject::Inject,
    error::rejection::AuthRejection,
    extract::{body::json::Json, params::path::Path},
    handler::Handler,
    response::status::{Created, NoContent},
    router::endpoint::set::{Endpoints, IntoEndpoints},
    security::{
        Authenticates, Authenticator, Head,
        auth::Auth,
        carrier::{BearerToken, presented::Presented},
        schemes::Bearer,
    },
};

#[derive(Clone, Debug, PartialEq)]
struct Pool(u32);

#[derive(Provider)]
struct App {
    pool: Pool,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct User {
    id: u64,
    name: String,
}

#[derive(Schema, kynos::PathParams)]
struct UserPath {
    id: u64,
}

/// Nothing in, nothing out.
#[kynos::get("/health")]
async fn health() -> NoContent {
    NoContent
}

/// A head-only handler: every argument reads the request head.
#[kynos::get("/users/{id}")]
async fn get_user(Path(path): Path<UserPath>, Inject(pool): Inject<Pool>) -> Json<User> {
    let _ = pool;
    Json(User {
        id: path.id,
        name: "Ada Lovelace".to_owned(),
    })
}

/// A body-consuming handler: the last argument takes the body.
#[kynos::post("/users")]
async fn create_user(Inject(pool): Inject<Pool>, Json(user): Json<User>) -> Created<Json<User>> {
    let _ = pool;
    Created::at(get_user::relative_uri(UserPath { id: user.id }), Json(user))
}

/// A route in a module with no prelude, where `Clone` names another derive:
/// an expansion naming a prelude item unqualified resolves against the user's
/// scope, and here that holds nothing or the wrong thing.
#[no_implicit_prelude]
mod prelude_free {
    #[allow(unused_imports)]
    use ::kynos::Tag as Clone;

    #[::kynos::get("/ping", catch_panics)]
    pub(super) async fn ping() -> ::kynos::response::status::NoContent {
        ::kynos::response::status::NoContent
    }
}

/// It is a handler, and its endpoint the standard library's `Clone` and `Copy`
/// nonetheless.
#[test]
fn a_route_declared_without_a_prelude_derives_the_standard_traits() {
    fn is_standard<T: Clone + Copy + std::fmt::Debug + Default>() {}

    is_handler::<App, _, _>(prelude_free::ping);
    is_standard::<prelude_free::ping>();
}

fn is_handler<C, A, H: Handler<C, A>>(_: H) {}

#[test]
fn an_async_fn_is_a_handler() {
    is_handler::<App, _, _>(health);
    is_handler::<App, _, _>(get_user);
    is_handler::<App, _, _>(create_user);
}

/// `routes!` yields a tuple, not an already-erased collection.
///
/// That is what keeps each operation's own interceptors visible at the mount
/// site: an `Endpoints` cannot say what its members carry, so building one here
/// would erase the stacks `Router::mount` has to check.
#[test]
fn routes_collects_every_operation() {
    let mut sink = Endpoints::<App>::new();
    kynos::routes![health, get_user, create_user].into_endpoints(&mut sink);

    assert_eq!(sink.len(), 3);
}

/// A tuple, an array and a vector are all one `mount` argument, which is what
/// lets a router be assembled from several `routes!` calls.
///
/// Each form is spelled out because each resolves to a different
/// implementation, and each is counted: an implementation that collected the
/// outer container and dropped what it held would still typecheck.
#[test]
fn endpoint_collections_compose() {
    let mut sink = Endpoints::<App>::new();
    (
        kynos::routes![health],
        kynos::routes![get_user, create_user],
    )
        .into_endpoints(&mut sink);
    assert_eq!(sink.len(), 3);

    // An array or a vector still composes, but only over one element type --
    // and two `routes!` calls naming different handlers are different tuples.
    // Nesting them in a tuple is the general form.
    let mut sink = Endpoints::<App>::new();
    [kynos::routes![health], kynos::routes![health]].into_endpoints(&mut sink);
    assert_eq!(sink.len(), 2);

    let mut sink = Endpoints::<App>::new();
    vec![kynos::routes![health]].into_endpoints(&mut sink);
    assert_eq!(sink.len(), 1);
}

/// An empty set is a real value, and the only thing here that needs no builder.
#[test]
fn an_empty_collection_is_empty() {
    let sink = Endpoints::<App>::new();
    assert_eq!(sink.len(), 0);
    assert!(sink.is_empty());
}

/// Mounting is where the context type becomes concrete, so it is where a
/// handler asking for a dependency the context lacks would fail to compile.
#[test]
fn a_router_accepts_what_routes_produces() {
    fn build() -> kynos::Router<App> {
        kynos::Router::<App>::new().mount(kynos::routes![health, get_user, create_user])
    }
    let _ = build;
}

/// The one tag written on the attribute rather than on a builder.
#[derive(kynos::Tag)]
struct Users;

/// Listed under a tag.
#[kynos::get("/users/tagged", tag = Users)]
async fn tagged_list() -> NoContent {
    NoContent
}

/// A tag on the attribute is a compile-time fact about the operation, so it
/// belongs to the same constant set as the method, the path and the summary.
///
/// The three builder levels — `Router::tag`, `Group::tag` and
/// `EndpointBuilder::tag` — apply a tag to whatever they enclose. This is the
/// fourth, and it is the only one readable *without building a router*, which
/// is all this asserts. What the description does with it goes through
/// `from_meta` and the describe walk, and is pinned in `description.rs`: a
/// constant assertion is what let the attribute's tag reach no document at all
/// for as long as it did, so nothing further is asserted here.
#[test]
fn a_route_tag_reaches_the_endpoint_metadata() {
    use kynos::router::endpoint::meta::EndpointMeta;

    // A handler as well as a carrier of a constant, for the reason
    // `each_route_attribute_writes_its_own_method` gives: a tag written onto
    // something unmountable would pass the assertion below unnoticed.
    is_handler::<App, _, _>(tagged_list);

    assert_eq!(<tagged_list as EndpointMeta>::TAGS.len(), 1);
    assert_eq!(<tagged_list as EndpointMeta>::TAGS[0].name(), "Users");
    assert!(<health as EndpointMeta>::TAGS.is_empty());
}

// --- The arity list ------------------------------------------------------

// `Handler` is implemented by a macro run once per arity, four times each: the
// last argument consumes the body or every argument reads only the head, each
// with and without a guard in front. Sixty-six implementations in all, with the
// two that take nothing but a guard or nothing at all, and
// `an_async_fn_is_a_handler` reaches three of them.
//
// A macro list is not a thing a reader checks by eye, and the arity that
// breaks when one is dropped is the last one. So the bounds are witnessed:
// nothing in between can be missing while both ends are present, because they
// are all written by the same expansion.

/// One argument, reading the head. The first entry in the list.
async fn one_part(a1: Inject<Pool>) -> NoContent {
    let _ = a1;
    NoContent
}

/// One argument, consuming the body.
async fn one_body(body: Json<User>) -> NoContent {
    let _ = body;
    NoContent
}

/// Sixteen arguments, reading the head. The last entry in the list.
#[allow(clippy::too_many_arguments)]
async fn sixteen_parts(
    a1: Inject<Pool>,
    a2: Inject<Pool>,
    a3: Inject<Pool>,
    a4: Inject<Pool>,
    a5: Inject<Pool>,
    a6: Inject<Pool>,
    a7: Inject<Pool>,
    a8: Inject<Pool>,
    a9: Inject<Pool>,
    a10: Inject<Pool>,
    a11: Inject<Pool>,
    a12: Inject<Pool>,
    a13: Inject<Pool>,
    a14: Inject<Pool>,
    a15: Inject<Pool>,
    a16: Inject<Pool>,
) -> NoContent {
    let _ = (
        a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15, a16,
    );
    NoContent
}

/// Sixteen arguments, the last consuming the body.
#[allow(clippy::too_many_arguments)]
async fn sixteen_with_body(
    a1: Inject<Pool>,
    a2: Inject<Pool>,
    a3: Inject<Pool>,
    a4: Inject<Pool>,
    a5: Inject<Pool>,
    a6: Inject<Pool>,
    a7: Inject<Pool>,
    a8: Inject<Pool>,
    a9: Inject<Pool>,
    a10: Inject<Pool>,
    a11: Inject<Pool>,
    a12: Inject<Pool>,
    a13: Inject<Pool>,
    a14: Inject<Pool>,
    a15: Inject<Pool>,
    body: Json<User>,
) -> NoContent {
    let _ = (
        a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15, body,
    );
    NoContent
}

/// The one token `Tokens` accepts.
const VALID_TOKEN: &str = "valid";

/// Accepts `VALID_TOKEN` and refuses every other: the witnesses below need only
/// a context that can check one, and the ordering case a token that passes.
///
/// Only on a head carrying the router's `Forwarded` resolution, which every
/// request the router routes does, so the ordering case's control also
/// witnesses that the head an authenticator receives is the routed one.
struct Tokens;

impl<C: Sync> Authenticator<Bearer, C> for Tokens {
    type Error = AuthRejection;

    fn authenticate(
        &self,
        presented: Presented<BearerToken>,
        head: Head<'_>,
        _: &C,
    ) -> impl Future<Output = Result<String, AuthRejection>> {
        std::future::ready(presented.require().and_then(|token| {
            if head.forwarded().is_none() {
                Err(AuthRejection::forbidden())
            } else if token.as_str() == VALID_TOKEN {
                Ok(token.into_inner())
            } else {
                Err(AuthRejection::unauthenticated())
            }
        }))
    }
}

impl Authenticates<Bearer> for App {
    type Authenticator = Tokens;

    fn authenticator(&self) -> &Tokens {
        &Tokens
    }
}

/// A guard and nothing else. Its own implementation, beside the empty one.
async fn guard_only(caller: Auth<Bearer>) -> NoContent {
    let _ = caller;
    NoContent
}

/// A guard, then one argument reading the head.
async fn guard_one_part(caller: Auth<Bearer>, a1: Inject<Pool>) -> NoContent {
    let _ = (caller, a1);
    NoContent
}

/// A guard, then one argument consuming the body.
async fn guard_one_body(caller: Auth<Bearer>, body: Json<User>) -> NoContent {
    let _ = (caller, body);
    NoContent
}

/// A guard, then sixteen arguments reading the head.
#[allow(clippy::too_many_arguments)]
async fn guard_sixteen_parts(
    caller: Auth<Bearer>,
    a1: Inject<Pool>,
    a2: Inject<Pool>,
    a3: Inject<Pool>,
    a4: Inject<Pool>,
    a5: Inject<Pool>,
    a6: Inject<Pool>,
    a7: Inject<Pool>,
    a8: Inject<Pool>,
    a9: Inject<Pool>,
    a10: Inject<Pool>,
    a11: Inject<Pool>,
    a12: Inject<Pool>,
    a13: Inject<Pool>,
    a14: Inject<Pool>,
    a15: Inject<Pool>,
    a16: Inject<Pool>,
) -> NoContent {
    let _ = (
        caller, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15, a16,
    );
    NoContent
}

/// A guard, then sixteen arguments, the last consuming the body.
#[allow(clippy::too_many_arguments)]
async fn guard_sixteen_with_body(
    caller: Auth<Bearer>,
    a1: Inject<Pool>,
    a2: Inject<Pool>,
    a3: Inject<Pool>,
    a4: Inject<Pool>,
    a5: Inject<Pool>,
    a6: Inject<Pool>,
    a7: Inject<Pool>,
    a8: Inject<Pool>,
    a9: Inject<Pool>,
    a10: Inject<Pool>,
    a11: Inject<Pool>,
    a12: Inject<Pool>,
    a13: Inject<Pool>,
    a14: Inject<Pool>,
    a15: Inject<Pool>,
    body: Json<User>,
) -> NoContent {
    let _ = (
        caller, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15, body,
    );
    NoContent
}

#[test]
fn both_ends_of_the_arity_list_are_handlers() {
    // Zero takes neither marker: there is nothing to tell apart.
    is_handler::<App, _, _>(health);

    is_handler::<App, _, _>(one_part);
    is_handler::<App, _, _>(one_body);
    is_handler::<App, _, _>(sixteen_parts);
    is_handler::<App, _, _>(sixteen_with_body);

    // The guard's slot is in addition to the sixteen, at both ends.
    is_handler::<App, _, _>(guard_only);
    is_handler::<App, _, _>(guard_one_part);
    is_handler::<App, _, _>(guard_one_body);
    is_handler::<App, _, _>(guard_sixteen_parts);
    is_handler::<App, _, _>(guard_sixteen_with_body);
}

/// A guard, then the body, mounted so a request reaches it.
#[kynos::post("/guarded")]
async fn guarded_create(caller: Auth<Bearer>, Json(user): Json<User>) -> NoContent {
    let _ = (caller, user);
    NoContent
}

/// Sends a malformed JSON body to `guarded_create`, with `authorization` when
/// given one, through `Service::call` for the reason `cors.rs`'s `send` gives.
async fn send_malformed(authorization: Option<&str>) -> kynos::http::Response {
    use kynos::http::{HeaderValue, Method, Request, header};

    let service = kynos::Router::<App>::new()
        .mount(kynos::routes![guarded_create])
        .build(App { pool: Pool(1) })
        .expect("a describable router");

    let mut request = Request::new(kynos::http::body::Body::from("{"));
    *request.method_mut() = Method::POST;
    *request.uri_mut() = "/guarded".parse().expect("a usable path");
    request.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Some(value) = authorization {
        request.headers_mut().insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(value).expect("a usable field value"),
        );
    }

    service.call(request).await
}

/// The guard runs before every other argument, so a request both
/// unauthenticated and malformed is refused for its credential: 401 with the
/// challenge RFC 9110 section 11.6.1 requires, never the 400 the body earns,
/// which would tell a caller with no credential how the operation parses.
///
/// The control sends the same body under a token the guard accepts, and is
/// refused for the body, so the 401 is the guard's and not a refusal of
/// everything.
#[tokio::test]
async fn the_guard_refuses_before_the_body_is_read() {
    use kynos::http::{StatusCode, header};

    let refused = send_malformed(None).await;
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused
            .headers()
            .get(header::WWW_AUTHENTICATE)
            .map(|value| value.to_str().expect("a visible challenge")),
        Some("Bearer"),
    );

    let control = send_malformed(Some(&format!("Bearer {VALID_TOKEN}"))).await;
    assert_eq!(control.status(), StatusCode::BAD_REQUEST);
    assert_eq!(control.headers().get(header::WWW_AUTHENTICATE), None);
}

/// A malformed credential reaches the authenticator, and the refusal it
/// answers with is sent as any refusal is: a 401 carrying the scheme's
/// challenge, ahead of the body.
#[tokio::test]
async fn an_authenticators_refusal_of_a_malformed_credential_carries_the_challenge() {
    use kynos::http::{StatusCode, header};

    let refused = send_malformed(Some("Basic dTpw")).await;
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        refused
            .headers()
            .get(header::WWW_AUTHENTICATE)
            .map(|value| value.to_str().expect("a visible challenge")),
        Some("Bearer"),
    );
}

/// What `Accounts` fails with: the guard's own refusals, held transparently,
/// a 401 of the application's own, and a lookup failing in a way that is no
/// verdict on the token and no outage either.
#[derive(Debug, thiserror::Error, kynos::ApiError)]
#[problem(base = "https://errors.example.test/")]
enum AccountError {
    #[error(transparent)]
    Rejected(#[from] AuthRejection),

    #[error("no account holds this token")]
    #[problem(status = 401)]
    UnknownToken,

    #[error("the account could not be read")]
    #[problem(status = 500)]
    Unreadable,
}

/// A context whose authenticator fails with `AccountError`.
struct Accounts;

impl Authenticator<Bearer, Accounts> for Accounts {
    type Error = AccountError;

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "`?` refuses early, which `async fn` states plainly"
    )]
    async fn authenticate(
        &self,
        presented: Presented<BearerToken>,
        _: Head<'_>,
        _: &Self,
    ) -> Result<String, AccountError> {
        match presented.require()?.as_str() {
            "broken" => Err(AccountError::Unreadable),
            "unknown" => Err(AccountError::UnknownToken),
            token => Ok(token.to_owned()),
        }
    }
}

impl Authenticates<Bearer> for Accounts {
    type Authenticator = Self;

    fn authenticator(&self) -> &Self {
        self
    }
}

#[kynos::get("/account")]
async fn account(caller: Auth<Bearer>) -> NoContent {
    let _ = caller;
    NoContent
}

/// `/account` mounted over `Accounts`.
fn accounts() -> kynos::router::service::Service<Accounts> {
    kynos::Router::<Accounts>::new()
        .mount(kynos::routes![account])
        .build(Accounts)
        .expect("a describable router")
}

/// Sends `GET /account` to `service`, with `authorization` when given one.
async fn send_account(
    service: &kynos::router::service::Service<Accounts>,
    authorization: Option<&str>,
) -> kynos::http::Response {
    use kynos::http::{HeaderValue, Request, header};

    let mut request = Request::new(kynos::http::body::Body::empty());
    *request.uri_mut() = "/account".parse().expect("a usable path");
    if let Some(value) = authorization {
        request.headers_mut().insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(value).expect("a usable field value"),
        );
    }
    service.call(request).await
}

/// The status, `WWW-Authenticate` and problem `type` of `response`.
async fn refusal(response: kynos::http::Response) -> (u16, Option<String>, String) {
    use http_body_util::BodyExt;
    use kynos::http::header;

    let status = response.status().as_u16();
    let challenge = response
        .headers()
        .get(header::WWW_AUTHENTICATE)
        .map(|value| value.to_str().expect("a visible challenge").to_owned());
    let body = response
        .into_body()
        .collect()
        .await
        .expect("a readable body")
        .to_bytes();
    let problem: serde_json::Value = serde_json::from_slice(&body).expect("a problem document");
    let type_uri = problem["type"].as_str().expect("a problem type").to_owned();
    (status, challenge, type_uri)
}

/// An authenticator failing with its own error answers with that error: a 500
/// as the application's problem, which no `AuthRejection` can be. Every 401
/// still carries the scheme's challenge RFC 9110 section 11.6.1 requires,
/// whether the application's own variant or the guard's, which `?` carried in
/// through the transparent variant, sent it; and no 500 carries one.
#[tokio::test]
async fn an_authenticators_own_error_reaches_the_wire_with_the_guards_challenge() {
    let service = accounts();
    let challenge = Some("Bearer".to_owned());

    assert_eq!(
        refusal(send_account(&service, Some("Bearer broken")).await).await,
        (
            500,
            None,
            "https://errors.example.test/unreadable".to_owned()
        )
    );
    assert_eq!(
        refusal(send_account(&service, Some("Bearer unknown")).await).await,
        (
            401,
            challenge.clone(),
            "https://errors.example.test/unknown-token".to_owned()
        )
    );
    assert_eq!(
        refusal(send_account(&service, None).await).await,
        (401, challenge, "about:blank".to_owned())
    );

    let admitted = send_account(&service, Some("Bearer someone")).await;
    assert_eq!(admitted.status().as_u16(), 204);
}

/// Every status the authenticator's error can answer with is declared on the
/// operation the guard covers, beside the guard's own: the 500 no scheme
/// constrains, and both 401s, which share the challenge every 401 is sent with,
/// still required.
#[test]
fn an_authenticators_own_error_is_declared_where_its_guard_is() {
    let document = kynos::Router::<Accounts>::new()
        .mount(kynos::routes![account])
        .openapi()
        .expect("a describable router");
    let described = serde_json::to_value(&document).expect("a serializable document");
    let responses = &described["paths"]["/account"]["get"]["responses"];

    assert!(responses.get("500").is_some(), "{responses}");
    let unauthorized = &responses["401"];
    assert_eq!(
        unauthorized["headers"]["WWW-Authenticate"]["required"],
        serde_json::json!(true),
        "{unauthorized}"
    );
    let types = unauthorized.to_string();
    assert!(
        types.contains("about:blank")
            && types.contains("https://errors.example.test/unknown-token"),
        "{unauthorized}"
    );
}

/// What `Accounts` decides of a token, under any scheme carrying one.
fn look_up(presented: Presented<BearerToken>) -> Result<String, AccountError> {
    match presented.require()?.as_str() {
        "broken" => Err(AccountError::Unreadable),
        "unknown" => Err(AccountError::UnknownToken),
        token => Ok(token.to_owned()),
    }
}

/// The scope `/account/admin` demands.
#[derive(Clone, Copy)]
enum Grant {
    Admin,
}

impl kynos::security::Scope for Grant {
    fn name(&self) -> &'static str {
        "admin"
    }
}

/// The scope set `/account/admin` demands, naming its refusal.
struct Admins;

impl kynos::security::auth::Scopes for Admins {
    type Scope = Grant;
    const REQUIRED: &'static [Grant] = &[Grant::Admin];
    const FORBIDDEN_TYPE: Option<&'static str> = Some(NOT_AN_ADMIN);
}

/// The problem type `Accounts` refuses a missing `admin` scope with.
const NOT_AN_ADMIN: &str = "https://errors.example.test/not-an-admin";

/// A bearer token an operation may demand `Grant` of.
type Granted = Bearer<String, Grant>;

impl Authenticator<Granted, Accounts> for Accounts {
    type Error = AccountError;

    fn authenticate(
        &self,
        presented: Presented<BearerToken>,
        _: Head<'_>,
        _: &Self,
    ) -> impl Future<Output = Result<String, AccountError>> {
        std::future::ready(look_up(presented))
    }
}

/// Admits `admin`, fails with the application's own 500 on `unauthorizable`,
/// and refuses every other caller with the named 403.
impl kynos::security::Authorizer<Granted, Accounts, Grant> for Accounts {
    fn authorize(
        &self,
        credential: &String,
        _: &[Grant],
        _: &Self,
    ) -> impl Future<Output = Result<(), AccountError>> {
        std::future::ready(match credential.as_str() {
            "admin" => Ok(()),
            "unauthorizable" => Err(AccountError::Unreadable),
            _ => Err(AuthRejection::forbidden_as(NOT_AN_ADMIN).into()),
        })
    }
}

impl Authenticates<Granted> for Accounts {
    type Authenticator = Self;

    fn authenticator(&self) -> &Self {
        self
    }
}

/// A key `Accounts` reads beside its bearer token, which challenges with
/// nothing, so a combination's challenge is the bearer's.
#[derive(kynos::SecurityScheme)]
#[security(api_key(in = "header", name = "X-Api-Key"))]
struct AccountKey;

impl Authenticator<AccountKey, Accounts> for Accounts {
    type Error = AccountError;

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "`?` refuses early, which `async fn` states plainly"
    )]
    async fn authenticate(
        &self,
        presented: Presented<kynos::security::carrier::ApiKey>,
        _: Head<'_>,
        _: &Self,
    ) -> Result<String, AccountError> {
        match presented.require()?.into_inner().as_str() {
            "broken" => Err(AccountError::Unreadable),
            key => Ok(key.to_owned()),
        }
    }
}

impl Authenticates<AccountKey> for Accounts {
    type Authenticator = Self;

    fn authenticator(&self) -> &Self {
        self
    }
}

#[kynos::get("/account/admin")]
async fn account_admin(caller: kynos::security::auth::Scoped<Granted, Admins>) -> NoContent {
    let _ = caller;
    NoContent
}

#[kynos::get("/account/either")]
async fn account_either(
    caller: Auth<kynos::security::requirement::AnyOf<(Bearer, AccountKey)>>,
) -> NoContent {
    let _ = caller;
    NoContent
}

#[kynos::get("/account/both")]
async fn account_both(
    caller: Auth<kynos::security::requirement::AllOf<(Bearer, AccountKey)>>,
) -> NoContent {
    let _ = caller;
    NoContent
}

/// The operations guarded beyond a single scheme, over `Accounts`.
fn guarded_accounts() -> kynos::Router<Accounts> {
    kynos::Router::<Accounts>::new().mount(kynos::routes![
        account_admin,
        account_either,
        account_both
    ])
}

/// Sends `GET path` to `service` with each of `headers`.
async fn send_guarded(
    service: &kynos::router::service::Service<Accounts>,
    path: &str,
    headers: &[(&'static str, &str)],
) -> kynos::http::Response {
    use kynos::http::{HeaderValue, Request};

    let mut request = Request::new(kynos::http::body::Body::empty());
    *request.uri_mut() = path.parse().expect("a usable path");
    for (name, value) in headers {
        request.headers_mut().insert(
            *name,
            HeaderValue::from_str(value).expect("a usable field value"),
        );
    }
    service.call(request).await
}

/// `Scoped`, `AnyOf` and `AllOf` answer with the authenticator's own error as
/// `Auth` over one scheme does, and `Authorizer::authorize` fails with it too:
/// its 500 reaches the wire as the application's problem with no challenge,
/// and the named 403 it carried in through the transparent variant keeps the
/// scope challenge the guard owes on it.
#[tokio::test]
async fn an_authenticators_own_error_reaches_the_wire_under_every_guard() {
    let service = guarded_accounts()
        .build(Accounts)
        .expect("a describable router");
    let unreadable = "https://errors.example.test/unreadable".to_owned();
    let bearer = |token: &'static str| ("authorization", token);

    let admin = "/account/admin";
    assert_eq!(
        refusal(send_guarded(&service, admin, &[bearer("Bearer broken")]).await).await,
        (500, None, unreadable.clone())
    );
    assert_eq!(
        refusal(send_guarded(&service, admin, &[bearer("Bearer unauthorizable")]).await).await,
        (500, None, unreadable.clone())
    );
    assert_eq!(
        refusal(send_guarded(&service, admin, &[bearer("Bearer someone")]).await).await,
        (
            403,
            Some(r#"Bearer error="insufficient_scope""#.to_owned()),
            NOT_AN_ADMIN.to_owned()
        )
    );
    let admitted = send_guarded(&service, admin, &[bearer("Bearer admin")]).await;
    assert_eq!(admitted.status().as_u16(), 204);

    let key = |value: &'static str| ("x-api-key", value);
    assert_eq!(
        refusal(send_guarded(&service, "/account/either", &[key("broken")]).await).await,
        (500, None, unreadable.clone())
    );
    assert_eq!(
        refusal(send_guarded(&service, "/account/either", &[]).await).await,
        (401, Some("Bearer".to_owned()), "about:blank".to_owned())
    );

    assert_eq!(
        refusal(
            send_guarded(
                &service,
                "/account/both",
                &[bearer("Bearer someone"), key("broken")]
            )
            .await
        )
        .await,
        (500, None, unreadable)
    );
    assert_eq!(
        refusal(send_guarded(&service, "/account/both", &[bearer("Bearer someone")]).await).await,
        (401, Some("Bearer".to_owned()), "about:blank".to_owned())
    );
}

/// The error's 500 is declared under `Scoped`, `AnyOf` and `AllOf` as under
/// `Auth`, beside each guard's own 401.
#[test]
fn an_authenticators_own_error_is_declared_under_every_guard() {
    let document = guarded_accounts().openapi().expect("a describable router");
    let described = serde_json::to_value(&document).expect("a serializable document");

    for path in ["/account/admin", "/account/either", "/account/both"] {
        let responses = &described["paths"][path]["get"]["responses"];
        assert!(responses.get("500").is_some(), "{path}: {responses}");
        assert!(responses.get("401").is_some(), "{path}: {responses}");
    }
}

/// The witnessed top arity, counted against the list that produces it.
///
/// Witnessing both ends says nothing about where the list ends, so this is what
/// notices the list growing: extend it to twenty and the top witness above is
/// no longer the top.
#[test]
fn the_arity_list_ends_where_its_witness_does() {
    const SOURCE: &str = include_str!("../src/handler/impls.rs");
    const WITNESSED: usize = 16;

    let arities = SOURCE.matches("impl_handler!(").count();
    assert_eq!(
        arities, WITNESSED,
        "`impls.rs` implements {arities} arities and the top one witnessed is {WITNESSED}; \
         an arity added without a witness is one nothing asks to typecheck"
    );
}

// --- The route attributes ------------------------------------------------

// Nine attributes write a method into `EndpointMeta::METHOD`, and two of them
// were exercised. `patch`, `head`, `options` and `trace` appeared in no test
// and no example anywhere in the workspace, and `put` and `delete` only in
// examples, which are built rather than asserted. Six of the nine could have
// written any method at all.

#[kynos::put("/things")]
async fn put_thing() -> NoContent {
    NoContent
}

#[kynos::patch("/things")]
async fn patch_thing() -> NoContent {
    NoContent
}

#[kynos::delete("/things")]
async fn delete_thing() -> NoContent {
    NoContent
}

#[kynos::head("/things")]
async fn head_thing() -> NoContent {
    NoContent
}

#[kynos::options("/things")]
async fn options_thing() -> NoContent {
    NoContent
}

#[kynos::trace("/things")]
async fn trace_thing() -> NoContent {
    NoContent
}

/// `QUERY` has no Path Item field before OpenAPI 3.2, so the attribute that
/// writes it is gated the same way.
#[cfg(feature = "openapi32")]
#[kynos::query("/things")]
async fn query_thing() -> NoContent {
    NoContent
}

/// The escape hatch for a method with no attribute of its own, given one that
/// has: what is under test is that it writes what it was told. `PATCH` rather
/// than `GET`, the method its own documentation example and `#[kynos::get]`
/// write, so an expansion that wrote `GET` whatever it was told would fail.
#[kynos::operation(method = "PATCH", path = "/things/described")]
async fn described_thing() -> NoContent {
    NoContent
}

#[test]
fn each_route_attribute_writes_its_own_method() {
    use kynos::router::endpoint::meta::EndpointMeta;

    // Also handlers, not only carriers of a constant: an attribute that wrote
    // the right method onto something unmountable would pass the assertions
    // below and nothing else here would notice.
    is_handler::<App, _, _>(put_thing);
    is_handler::<App, _, _>(patch_thing);
    is_handler::<App, _, _>(delete_thing);
    is_handler::<App, _, _>(head_thing);
    is_handler::<App, _, _>(options_thing);
    is_handler::<App, _, _>(trace_thing);
    #[cfg(feature = "openapi32")]
    is_handler::<App, _, _>(query_thing);
    is_handler::<App, _, _>(described_thing);

    assert_eq!(<health as EndpointMeta>::METHOD, "GET");
    assert_eq!(<create_user as EndpointMeta>::METHOD, "POST");
    assert_eq!(<put_thing as EndpointMeta>::METHOD, "PUT");
    assert_eq!(<patch_thing as EndpointMeta>::METHOD, "PATCH");
    assert_eq!(<delete_thing as EndpointMeta>::METHOD, "DELETE");
    assert_eq!(<head_thing as EndpointMeta>::METHOD, "HEAD");
    assert_eq!(<options_thing as EndpointMeta>::METHOD, "OPTIONS");
    assert_eq!(<trace_thing as EndpointMeta>::METHOD, "TRACE");
    #[cfg(feature = "openapi32")]
    assert_eq!(<query_thing as EndpointMeta>::METHOD, "QUERY");
    assert_eq!(<described_thing as EndpointMeta>::METHOD, "PATCH");
}

/// Declared public above its route attribute.
#[kynos::public]
#[kynos::post("/sessions")]
async fn create_session() -> NoContent {
    NoContent
}

/// Declared public below its route attribute.
#[kynos::get("/status")]
#[kynos::public]
async fn status() -> NoContent {
    NoContent
}

/// `#[kynos::public]` reaches `EndpointMeta::PUBLIC` written on either side of
/// the route attribute, and through `routes!` lets a group holding a guarded
/// operation build, where an unmarked sibling does not.
#[test]
fn the_public_attribute_declares_an_operation_unguarded_on_purpose() {
    use kynos::router::{endpoint::meta::EndpointMeta, group::Group};

    const {
        assert!(<create_session as EndpointMeta>::PUBLIC);
        assert!(<status as EndpointMeta>::PUBLIC);
        assert!(!<health as EndpointMeta>::PUBLIC);
    };

    let marked = kynos::Router::<App>::new().group(Group::new("/v1").mount(kynos::routes![
        guarded_create,
        create_session,
        status
    ]));
    assert!(marked.build(App { pool: Pool(1) }).is_ok());

    let unmarked = kynos::Router::<App>::new()
        .group(Group::new("/v1").mount(kynos::routes![guarded_create, health]));
    assert!(matches!(
        unmarked.build(App { pool: Pool(1) }),
        Err(kynos::Error::Invalid { .. })
    ));
}

// The count that ties the cases above to the attributes `kynos-macros`
// actually declares lives in `ledger.rs`, for the reason stated there: reading
// the sibling crate's source leaves this package, so the target carrying that
// read is excluded from the published archive.
