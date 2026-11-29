//! The whole owned-layer matrix, checked against the description it emits.
//!
//! This is one of the few assertions in the workspace that fail when the
//! **document** is wrong rather than when the code is — `conformance.rs` checks
//! one service's observed responses against its description, and `flatten.rs`
//! validates serialized values against their emitted schemas. Most tests check
//! the framework's types; this checks the framework's claim across every owned
//! layer.
//!
//! Two assertions, opposite in direction and both needed:
//!
//! * `assert_conformance` — nothing happened that the document did not predict.
//!   Every observed response is checked against the `Responses` entry for its
//!   operation and status: that the status is declared, that the body validates
//!   against the declared schema, and that every declared required header was
//!   sent.
//! * `assert_declared_responses_covered` — nothing the document predicts has
//!   gone unexercised. This is coverage over the *contract*, and it is what
//!   makes the fixture below the shape it is: every interceptor sits on a group
//!   holding exactly one operation, because a limit mounted at the router would
//!   declare its status on all of them and every one would then have to be
//!   made to produce it.
//!
//! Its narrow sibling has already earned its keep once: `assert_conformance`
//! caught `BodyRejection` declaring a 413 no operation could produce, a class
//! of defect no line-coverage number shows. That 413 is declared again now,
//! because every buffering extractor enforces a default cap, and the exchange
//! past it below is what keeps the declaration honest.

#![cfg(all(
    feature = "macros",
    feature = "json",
    feature = "test-util",
    feature = "openapi31"
))]

use std::{num::NonZeroUsize, time::Duration};

use kynos::{
    Router,
    error::rejection::AuthRejection,
    http::StatusCode,
    middleware::{
        cors::Cors,
        limits::{body_size::BodySize, concurrency::Concurrency, timeout::Timeout},
        rate_limit::{
            RateLimit,
            decision::{Decision, QuotaPolicy, RateLimitPolicy, ServiceLimit},
            key::AdmittedReads,
        },
        request_id::RequestId,
    },
    prelude::*,
    response::{
        headers::WithHeaders,
        status::{NoContent, Redirect},
    },
    router::operation::Route,
    security::{
        Authenticates, Authenticator, Authorizer, Head, Scope,
        auth::{Auth, MaybeAuth, Scoped, Scopes},
        carrier::{ApiKey, BearerToken, presented::Presented},
        requirement::{AllOf, AnyOf, Either2},
        schemes::Bearer,
    },
    test::TestClient,
};
use serde::{Deserialize, Serialize};

// --- The types the operations exchange -----------------------------------

/// A user of the service.
#[derive(Schema, Serialize, Deserialize)]
struct User {
    id: u64,
    name: String,
}

/// What `/users/{id}` captures.
#[derive(Schema, PathParams)]
struct UserPath {
    #[allow(dead_code)]
    id: u64,
}

/// What `/users` reads from the request target.
#[derive(Schema, QueryParams)]
struct UserQuery {
    limit: Option<u32>,
}

/// A declared response header group, so a `WithHeaders` return has something
/// the description promises and the conformance check can look for.
#[derive(HeaderParams)]
struct Paging {
    #[header(rename = "X-Total-Count")]
    total: u64,
}

/// What creating a user can fail with.
///
/// Two variants answer with 400, which is a status the body extractor's
/// rejection already declares on this operation. That is the one case where two
/// declarations meet on one key, and the reason all three arms are driven
/// below: a client of `POST /users` meets a generic 400 and two named ones, and
/// the entry filed under `400` has to admit each of them.
///
/// Two rather than one on purpose. A single named 400 would meet the extractor
/// as one branch against one, and the union would never be asked to flatten a
/// side that is *already* a choice -- the arm a derive with two variants on one
/// status reaches, and the arm nothing else here would drive.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum StoreError {
    #[error("that name is already taken")]
    #[problem(status = 409, type = "https://errors.example.com/name-taken")]
    NameTaken,

    #[error("a user needs a name")]
    #[problem(
        status = 400,
        type = "https://errors.example.com/name-required",
        title = "Name required"
    )]
    Unnamed,

    #[error("that name is longer than the store accepts")]
    #[problem(
        status = 400,
        type = "https://errors.example.com/name-too-long",
        title = "Name too long"
    )]
    Overlong,
}

// --- Authentication -------------------------------------------------------

/// What a verified token yields.
#[derive(Clone, Debug)]
struct Caller {
    subject: String,
}

/// Verifies against a fixed table.
///
/// `Forbidden` for a known-but-banned caller, which is how one operation
/// reaches both statuses `Auth<S>` declares. Without it the 403 would be a
/// promise this fixture could not keep, which is the exact defect the second
/// assertion exists to find.
struct Tokens;

/// The problem type `Tokens` gives its own 403.
const BANNED: &str = "https://example.test/problems/account-banned";

/// The problem type a scope check refuses with, named twice: once on the scope
/// set, which is what the *description* narrows to, and once at the call site
/// in `authorize`, which is what reaches the wire.
const INSUFFICIENT_SCOPE: &str = "https://example.test/problems/insufficient-scope";

/// A scope set that names the refusal it can produce.
///
/// The declared 403 on the operation demanding it is a choice between this URI
/// and `about:blank` — both, because `authorize` below reaches
/// `AuthRejection::forbidden()` as well, and a description naming only this one
/// would be a promise the second body breaks.
struct ReadReports;

impl Scopes for ReadReports {
    type Scope = Grant;
    const REQUIRED: &'static [Grant] = &[Grant::ReadReports];
    const FORBIDDEN_TYPE: Option<&'static str> = Some(INSUFFICIENT_SCOPE);
}

/// The scopes an operation here may demand of a bearer token.
#[derive(Clone, Copy)]
enum Grant {
    ReadReports,
}

impl Scope for Grant {
    fn name(&self) -> &'static str {
        match self {
            Self::ReadReports => "reports:read",
        }
    }
}

impl<C: Sync, P: Scope> Authenticator<Bearer<Caller, P>, C> for Tokens {
    type Error = AuthRejection;

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "`?` refuses early, which `async fn` states plainly"
    )]
    async fn authenticate(
        &self,
        presented: Presented<BearerToken>,
        _: Head<'_>,
        _: &C,
    ) -> Result<Caller, AuthRejection> {
        // No `strip_prefix("Bearer ")` here, and that is the point: the scheme
        // said where its credential travels, so this only says what the token
        // means.
        match presented.require()?.as_str() {
            "tok_ok" => Ok(Caller {
                subject: "user-1".to_owned(),
            }),
            // Named, because only this application knows *which* refusal a
            // ban is. The type reaches the client verbatim, so it names a
            // class of refusal and not a fact about the caller.
            "tok_banned" => Err(AuthRejection::forbidden_as(BANNED)),
            // Two callers who authenticate and then fail the scope check, one
            // each way. Both bodies land on the same declared 403.
            "tok_unscoped" => Ok(Caller {
                subject: "user-unscoped".to_owned(),
            }),
            "tok_denied" => Ok(Caller {
                subject: "user-denied".to_owned(),
            }),
            _ => Err(AuthRejection::unauthenticated()),
        }
    }
}

impl<C: Sync> Authorizer<Bearer<Caller, Grant>, C, Grant> for Tokens {
    /// The pair that makes the union necessary rather than merely richer.
    ///
    /// `ReadReports` names `INSUFFICIENT_SCOPE`, so the operation's 403 is
    /// declared as a choice between that URI and `about:blank` — and this
    /// refuses one caller with each. `assert_conformance` checks both bodies
    /// against that one entry, so a declaration narrowed to either alone fails
    /// against the other.
    fn authorize(
        &self,
        credential: &Caller,
        _: &[Grant],
        _: &C,
    ) -> impl Future<Output = Result<(), AuthRejection>> {
        std::future::ready(match credential.subject.as_str() {
            "user-unscoped" => Err(AuthRejection::forbidden_as(INSUFFICIENT_SCOPE)),
            "user-denied" => Err(AuthRejection::forbidden()),
            _ => Ok(()),
        })
    }
}

/// The application context.
struct App;

impl<P: Scope> Authenticates<Bearer<Caller, P>> for App
where
    Tokens: Authorizer<Bearer<Caller, P>, Self, P>,
{
    type Authenticator = Tokens;

    fn authenticator(&self) -> &Self::Authenticator {
        &Tokens
    }
}

/// A machine key, carried in a field the *attribute* names.
///
/// `Bearer` above is a type Kynos ships, so its carrier is one Kynos wrote. This
/// one's carrier is emitted by the derive from `in` and `name`, which is the
/// half a hand-written finder could get wrong — and the half nothing else here
/// exercises end to end.
#[derive(kynos::SecurityScheme)]
#[security(api_key(in = "header", name = "X-Api-Key"))]
#[security(name = "ServiceKey", credential = Caller)]
struct ServiceKey;

/// Verifies an API key against one issued value.
struct Keys;

impl<C: Sync> Authenticator<ServiceKey, C> for Keys {
    type Error = AuthRejection;

    fn authenticate(
        &self,
        presented: Presented<ApiKey>,
        _: Head<'_>,
        _: &C,
    ) -> impl Future<Output = Result<Caller, AuthRejection>> {
        std::future::ready(presented.require().and_then(|presented| {
            // Constant time, because this is a shared secret compared against a
            // stored one — the case `constant_time_eq` exists for.
            let matches = |issued: &[u8]| {
                kynos::security::constant_time_eq(presented.as_str().as_bytes(), issued)
            };

            if matches(b"k_ok") {
                Ok(Caller {
                    subject: "integration-1".to_owned(),
                })
            } else if matches(b"k_revoked") {
                // A key that is known and no longer permitted, which is how this
                // operation reaches the 403 `Auth<S>` declares. Without it the
                // status would be a promise this fixture could not keep — and
                // `assert_declared_responses_covered` says so.
                Err(AuthRejection::forbidden())
            } else {
                Err(AuthRejection::unauthenticated())
            }
        }))
    }
}

impl Authenticates<ServiceKey> for App {
    type Authenticator = Keys;

    fn authenticator(&self) -> &Self::Authenticator {
        &Keys
    }
}

/// A rate limit that allows the first request and denies afterwards.
#[derive(Clone, Debug, Default)]
struct AllowsOnce {
    seen: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    policies: Vec<QuotaPolicy>,
}

impl AllowsOnce {
    fn new() -> Self {
        Self {
            seen: std::sync::Arc::default(),
            policies: vec![QuotaPolicy::new(
                "fixture",
                1,
                Some(Duration::from_secs(60)),
                kynos::middleware::rate_limit::decision::QuotaUnit::Requests,
            )],
        }
    }

    fn limit(remaining: u64) -> ServiceLimit {
        ServiceLimit::new("fixture", 1, remaining, Duration::from_secs(60))
    }
}

impl RateLimitPolicy<App> for AllowsOnce {
    fn advertised(&self) -> &[QuotaPolicy] {
        &self.policies
    }

    fn reads_admitted(&self) -> AdmittedReads {
        AdmittedReads::none()
    }

    fn check(
        &self,
        _: &kynos::http::Request,
        _: Route<'_>,
        _: &App,
    ) -> impl Future<Output = Decision> {
        let seen = self.seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        std::future::ready(if seen == 0 {
            Decision::allow(Self::limit(0))
        } else {
            Decision::deny(Duration::from_secs(60), Self::limit(0))
        })
    }
}

// --- The operations -------------------------------------------------------

/// Fetches one user. A path group, and the 400 a bad capture produces.
#[kynos::get("/users/{id}")]
async fn get_user(Path(path): Path<UserPath>) -> Json<User> {
    Json(User {
        id: path.id,
        name: "Ada Lovelace".to_owned(),
    })
}

/// Lists users. A query group, and a `WithHeaders` return.
#[kynos::get("/users")]
async fn list_users(Query(query): Query<UserQuery>) -> WithHeaders<Json<Vec<User>>, Paging> {
    let total = query.limit.unwrap_or(1);

    WithHeaders::new(
        Json(
            (0..total)
                .map(|id| User {
                    id: u64::from(id),
                    name: "Grace Hopper".to_owned(),
                })
                .collect(),
        ),
        Paging {
            total: u64::from(total),
        },
    )
}

/// Creates a user. A body codec, a `Created` wrapper and a declared failure.
#[kynos::post("/users")]
async fn create_user(Json(user): Json<User>) -> Result<Created<Json<User>>, StoreError> {
    if user.name == "taken" {
        return Err(StoreError::NameTaken);
    }

    if user.name.is_empty() {
        return Err(StoreError::Unnamed);
    }

    if user.name.len() > 32 {
        return Err(StoreError::Overlong);
    }

    Ok(Created::at(
        get_user::relative_uri(UserPath { id: user.id }),
        Json(user),
    ))
}

/// A permanent redirect, which is a status no handler body produces.
#[kynos::get("/old-users")]
async fn moved() -> Redirect<308> {
    Redirect::to(Location::from_static("/users"))
}

/// Guarded by a credential, and reaching both statuses the guard declares.
#[kynos::get("/me")]
async fn me(Auth(caller): Auth<Bearer<Caller>>) -> Json<User> {
    Json(User {
        id: 1,
        name: caller.subject,
    })
}

/// Guarded optionally, which declares a security shape `Auth` cannot.
///
/// `[{}, {Bearer: []}]` — the empty requirement first. Here because the
/// conformance harness reads what the *document* says as well as what the
/// service sends, and this is the one operation whose security list admits
/// anonymity.
#[kynos::get("/feed")]
async fn feed(caller: MaybeAuth<Bearer<Caller>>) -> Json<User> {
    Json(User {
        id: 2,
        name: caller
            .into_inner()
            .map_or_else(|| "anonymous".to_owned(), |caller| caller.subject),
    })
}

/// Guarded by a credential *and* a scope set that names its refusal.
///
/// The one operation whose 403 is narrowed: `ReadReports::FORBIDDEN_TYPE` is
/// what a description assembled from types can read of a URI an authorizer
/// chooses at run time.
#[kynos::get("/reports")]
async fn reports(caller: Scoped<Bearer<Caller, Grant>, ReadReports>) -> Json<User> {
    Json(User {
        id: 4,
        name: caller.into_inner().subject,
    })
}

/// Guarded by a credential the derive wrote the carrier for.
#[kynos::get("/usage")]
async fn usage(Auth(caller): Auth<ServiceKey>) -> Json<User> {
    Json(User {
        id: 3,
        name: caller.subject,
    })
}

/// Guarded by either credential, which declares `[{ServiceKey}, {Bearer}]`.
///
/// The first scheme that authenticates wins, so a refused key beside a valid
/// token is still a success — the description promised either.
#[kynos::get("/either")]
async fn either(Auth(caller): Auth<AnyOf<(ServiceKey, Bearer<Caller>)>>) -> Json<User> {
    let (Either2::First(caller) | Either2::Second(caller)) = caller;
    Json(User {
        id: 5,
        name: caller.subject,
    })
}

/// Guarded by both credentials, which declares `[{ServiceKey, Bearer}]`.
#[kynos::get("/both")]
async fn both(Auth((key, token)): Auth<AllOf<(ServiceKey, Bearer<Caller>)>>) -> Json<User> {
    Json(User {
        id: 6,
        name: format!("{} for {}", key.subject, token.subject),
    })
}

/// The one operation that sets a cookie.
///
/// On a group of its own like every other declaring interceptor, because
/// `SetCookieHeaders` is `DESCRIBED` and lands on the successful responses the
/// operation declares — at router scope it would ride on a handler-produced
/// 4xx that never declared it.
#[cfg(feature = "cookie")]
#[kynos::get("/visit")]
async fn visit() -> NoContent {
    NoContent
}

/// The one operation that negotiates a response language.
///
/// At router scope rather than on a group of its own, because `Localized`
/// declares no status: it adds a required `Content-Language` to the responses
/// its own body declares and nothing else. That is exactly what
/// `assert_conformance` is worth driving here -- a required response header the
/// service failed to send is the shape of defect this file exists to catch, and
/// no other target checks a declared language against a live exchange.
#[kynos::get("/greeting")]
async fn greeting(
    preferred: kynos::response::language::AcceptLanguage<Spoken>,
) -> kynos::response::language::Localized<kynos::extract::body::text::Text, Spoken> {
    preferred.respond_with(|language| {
        kynos::extract::body::text::Text(
            match language {
                "fr" => "Bonjour",
                _ => "Hello",
            }
            .to_owned(),
        )
    })
}

/// The languages the fixture answers in.
struct Spoken;

impl kynos::response::language::offer::Languages for Spoken {
    const TAGS: &'static [&'static str] = &["en", "fr"];
}

/// The one operation behind a conditional guard.
///
/// On a group of its own like every other declaring interceptor: `Conditional`
/// contributes a 304, and a status is a promise every covered operation has to
/// keep.
#[cfg(feature = "cache")]
#[kynos::get("/revalidated")]
async fn revalidated() -> WithHeaders<Json<User>, kynos::http::etag::ETag> {
    WithHeaders::new(
        Json(User {
            id: 9,
            name: "stable".to_owned(),
        }),
        kynos::http::etag::ETag::strong("v1"),
    )
}

/// The one operation under a body limit.
#[kynos::post("/limits/size")]
async fn under_size_limit(Json(user): Json<User>) -> NoContent {
    let _ = user;
    NoContent
}

/// The one operation under a timeout. Sleeps when asked to.
#[kynos::get("/limits/time")]
async fn under_timeout(Query(query): Query<UserQuery>) -> NoContent {
    if query.limit == Some(1) {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    NoContent
}

/// The one operation under a concurrency cap. Holds its slot when asked to.
#[kynos::get("/limits/slots")]
async fn under_capacity(Query(query): Query<UserQuery>) -> NoContent {
    if query.limit == Some(1) {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    NoContent
}

/// The one operation behind the cross-site guard.
#[kynos::post("/guarded/write")]
async fn under_csrf() -> NoContent {
    NoContent
}

/// The one operation under a rate limit.
#[kynos::get("/limits/rate")]
async fn under_rate_limit() -> NoContent {
    NoContent
}

/// The header [`Tenant`] reads, required so that its absence is a rejection.
#[derive(HeaderParams)]
struct TenantHeader {
    #[header(rename = "X-Tenant")]
    tenant: String,
}

/// An interceptor whose only answer of its own is none: the 400 it can send
/// is its `Reads` failing to decode, which no `Short` names.
struct Tenant;

impl kynos::middleware::Interceptor<App> for Tenant {
    type Reads = TenantHeader;
    type Adds = ();
    type Short = std::convert::Infallible;

    async fn intercept(
        &self,
        request: kynos::http::Request,
        reads: TenantHeader,
        context: &App,
        next: kynos::middleware::Next<'_, App>,
    ) -> Result<kynos::middleware::Continued<()>, std::convert::Infallible> {
        let _ = (context, reads.tenant);
        Ok(next.run(request).await)
    }
}

/// The one operation behind an interceptor that reads a required header.
#[kynos::get("/tenanted")]
async fn tenanted() -> NoContent {
    NoContent
}

/// The whole matrix: every owned layer, mounted where its declaration lands on
/// exactly the operations that can produce it.
fn service() -> kynos::Result<kynos::router::service::Service<App>> {
    let router = Router::<App>::new()
        // Router scope: two interceptors that add headers and declare no
        // status, so they cover every operation without adding a response any
        // of them would have to produce.
        .intercept(RequestId::new())
        .intercept(Cors::new().allow_origins(["https://app.example.com"]))
        .mount(kynos::routes![
            get_user,
            list_users,
            create_user,
            moved,
            me,
            feed,
            reports,
            usage,
            either,
            both,
            greeting
        ])
        // Group scope: one operation each, because a declared status is a
        // promise every covered operation has to keep.
        .group(
            kynos::router::group::Group::<App>::new("/")
                .intercept(BodySize::new(64))
                .mount(kynos::routes![under_size_limit]),
        )
        .group(
            kynos::router::group::Group::<App>::new("/")
                .intercept(Timeout::new(Duration::from_millis(30)))
                .mount(kynos::routes![under_timeout]),
        )
        .group(
            kynos::router::group::Group::<App>::new("/")
                .intercept(Concurrency::new(
                    NonZeroUsize::new(1).expect("one is not zero"),
                ))
                .mount(kynos::routes![under_capacity]),
        )
        .group(
            kynos::router::group::Group::<App>::new("/")
                .intercept(RateLimit::new(AllowsOnce::new()))
                .mount(kynos::routes![under_rate_limit]),
        )
        .group(
            kynos::router::group::Group::<App>::new("/")
                .intercept(kynos::middleware::csrf::Csrf::new())
                .mount(kynos::routes![under_csrf]),
        )
        .group(
            kynos::router::group::Group::<App>::new("/")
                .intercept(Tenant)
                .mount(kynos::routes![tenanted]),
        );

    // A ranged file, which is the one layer whose success has three statuses.
    // Mounted here rather than tested only in `tests/assets.rs`, because the
    // 206 and the 416 are a *document* claim about a response nothing else in
    // this workspace checks against a live exchange.
    #[cfg(feature = "assets")]
    let router = router.group(
        kynos::router::group::Group::<App>::new("/files")
            .mount(kynos::router::assets::AssetSet::embedded(DOWNLOAD).no_index()),
    );

    #[cfg(feature = "cache")]
    let router = router.group(
        kynos::router::group::Group::<App>::new("/")
            .intercept(kynos::middleware::conditional::Conditional::new())
            .mount(kynos::routes![revalidated]),
    );

    // Mounted here rather than only in `tests/docs.rs`, because the reference
    // page is the one described `text/html` 200 in the workspace and nothing
    // else checks a described HTML response against a live exchange.
    #[cfg(feature = "docs")]
    let router = router.docs(kynos::router::docs::Docs::scalar());

    #[cfg(feature = "cookie")]
    let router = router.group(
        kynos::router::group::Group::<App>::new("/")
            .intercept(kynos::middleware::cookies::SetCookies::new(vec![
                kynos::response::cookie::Cookie::new("kynos_locale", "en").path("/"),
                kynos::response::cookie::Cookie::new("kynos_seen", "1").path("/"),
            ]))
            .mount(kynos::routes![visit]),
    );

    router.build(App)
}

/// One file, embedded by hand rather than by `assets!`, so this target needs
/// no fixture directory of its own.
#[cfg(feature = "assets")]
const DOWNLOAD: &[kynos::router::assets::Asset] = &[kynos::router::assets::Asset::embedded(
    "report.bin",
    b"0123456789",
    "\"report-v1\"",
)];

// --- The two assertions ---------------------------------------------------

/// Every response this fixture produced is one the description declares, and
/// every response the description declares was produced.
///
/// One test rather than two, because the second assertion reads the *same*
/// recorded exchanges: splitting them would mean driving the whole matrix
/// twice, and a second client would record a second, different set.
///
/// The clock is paused, so the stalled bodies' idle timeout and the limits'
/// timers cost no real time.
#[tokio::test(start_paused = true)]
async fn the_owned_layer_matrix_matches_the_description_it_emits() {
    let client = TestClient::new(service().expect("a describable router"));

    exercise_the_operations(&client).await;
    exercise_the_rejections(&client).await;
    exercise_the_interceptor_reads(&client).await;
    exercise_the_combined_guards(&client).await;
    exercise_the_shared_status(&client).await;
    exercise_the_limits(&client).await;
    exercise_the_default_body_cap(&client).await;
    #[cfg(feature = "server")]
    exercise_the_stalled_bodies(&client).await;
    #[cfg(feature = "assets")]
    exercise_the_ranges(&client).await;

    #[cfg(feature = "docs")]
    exercise_the_reference(&client).await;

    client.assert_conformance();
    client.assert_declared_responses_covered();
}

/// Every operation's success.
async fn exercise_the_operations(client: &TestClient<App>) {
    client
        .get("/users/42")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .get("/users?limit=2")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .post("/users")
        .json(&User {
            id: 1,
            name: "fresh".to_owned(),
        })
        .send()
        .await
        .assert_status(StatusCode::CREATED);

    client
        .get("/old-users")
        .send()
        .await
        .assert_status(StatusCode::PERMANENT_REDIRECT);

    client
        .get("/me")
        .header("authorization", "Bearer tok_ok")
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Both arms of the negotiation, so `assert_conformance` sees each one's
    // status and body against the declaration. It checks only that a required
    // header was sent, not `Content-Language`'s value against the two tags its
    // schema enumerates. The second is the fallback: a language nobody offers
    // is a 200 rather than a 406, so the document had better not say otherwise.
    client
        .get("/greeting")
        .header("accept-language", "fr-CA")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .get("/greeting")
        .header("accept-language", "ja")
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Both halves of the optional guard: anonymity is a success, and so is a
    // credential. Without the first, `[{}, ...]` would be a declaration nothing
    // produced.
    client
        .get("/feed")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .get("/feed")
        .header("authorization", "Bearer tok_ok")
        .send()
        .await
        .assert_status(StatusCode::OK);

    // A caller whose scopes are accepted, so the scoped guard's 200 is a
    // response this fixture produced rather than a declaration nothing keeps.
    client
        .get("/reports")
        .header("authorization", "Bearer tok_ok")
        .send()
        .await
        .assert_status(StatusCode::OK);

    // The derived carrier, reading the field the attribute named.
    client
        .get("/usage")
        .header("x-api-key", "k_ok")
        .send()
        .await
        .assert_status(StatusCode::OK);

    #[cfg(feature = "cookie")]
    client
        .get("/visit")
        .send()
        .await
        .assert_status(StatusCode::NO_CONTENT);

    // Both statuses the conditional guard declares. Without the second the 304
    // would be a promise this fixture could not keep, which is what
    // `assert_declared_responses_covered` exists to find.
    #[cfg(feature = "cache")]
    {
        client
            .get("/revalidated")
            .send()
            .await
            .assert_status(StatusCode::OK);

        client
            .get("/revalidated")
            .header("if-none-match", "\"v1\"")
            .send()
            .await
            .assert_status(StatusCode::NOT_MODIFIED);
    }
}

/// Every branch of the one status two contributors declare.
///
/// Its own function rather than three more cases in `exercise_the_rejections`,
/// because these three are one assertion: `POST /users` files a single response
/// under `400`, and each of these bodies has to validate against it. A branch
/// this stopped driving would be a declaration nothing keeps.
async fn exercise_the_shared_status(client: &TestClient<App>) {
    // A body that is not JSON at all: the extractor's half of the 400 this
    // operation declares, carrying the type a rejection publishes.
    client
        .post("/users")
        .header("content-type", "application/json")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST)
        .assert_problem_type("about:blank");

    // The handler's half of the same 400, carrying the type its declaration
    // named. Both bodies are checked against the one schema declared under
    // `400`, which is what makes the union sound rather than merely richer: a
    // schema narrowed to either type alone fails against the other.
    client
        .post("/users")
        .json(&User {
            id: 3,
            name: String::new(),
        })
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST)
        .assert_problem_type("https://errors.example.com/name-required");

    // The second named 400, so every branch of the choice declared under that
    // key is one this fixture produced. A union that dropped the branches of a
    // side already holding a `oneOf` would leave this body matching nothing the
    // description declares.
    client
        .post("/users")
        .json(&User {
            id: 4,
            name: "n".repeat(33),
        })
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST)
        .assert_problem_type("https://errors.example.com/name-too-long");
}

/// Every declared way an operation says no.
async fn exercise_the_rejections(client: &TestClient<App>) {
    // A path variable that is not a `u64`.
    client
        .get("/users/not-a-number")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);

    // A query member of the wrong type.
    client
        .get("/users?limit=lots")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);

    // A media type the operation never claimed.
    client
        .post("/users")
        .header("content-type", "text/plain")
        .send()
        .await
        .assert_status(StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // Valid JSON of the wrong shape.
    client
        .post("/users")
        .json(&serde_json::json!({ "id": "one", "name": 1 }))
        .send()
        .await
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);

    // The declared application failure.
    client
        .post("/users")
        .json(&User {
            id: 2,
            name: "taken".to_owned(),
        })
        .send()
        .await
        .assert_status(StatusCode::CONFLICT)
        .assert_problem_type("https://errors.example.com/name-taken");

    // Both statuses the credential guard declares.
    client
        .get("/me")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    client
        .get("/me")
        .header("authorization", "Bearer tok_banned")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN)
        // The authorizer named this 403, and the name reaches the wire.
        .assert_problem_type(BANNED);

    // A credential that is present and wrong is a 401 even where the guard is
    // optional: only *absence* is anonymity.
    client
        .get("/feed")
        .header("authorization", "Bearer tok_unknown")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    client
        .get("/feed")
        .header("authorization", "Bearer tok_banned")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN);

    // Both bodies the scoped guard's 403 declares, checked against the one
    // entry filed under that status. This pair is what proves the union was
    // necessary: a declaration narrowed to `INSUFFICIENT_SCOPE` alone fails the
    // second body, and one narrowed to `about:blank` alone fails the first.
    client
        .get("/reports")
        .header("authorization", "Bearer tok_unscoped")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN)
        .assert_problem_type(INSUFFICIENT_SCOPE)
        // RFC 6750 section 3.1, whichever type the authorizer named.
        .assert_header("www-authenticate", r#"Bearer error="insufficient_scope""#);

    client
        .get("/reports")
        .header("authorization", "Bearer tok_denied")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN)
        .assert_problem_type("about:blank")
        .assert_header("www-authenticate", r#"Bearer error="insufficient_scope""#);

    // And the 401 beside them, which narrows whatever the scope set declares.
    client
        .get("/reports")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    // The derived carrier reads the declared field, so a key in the wrong one
    // is absent rather than accepted.
    client
        .get("/usage")
        .header("x-api-token", "k_ok")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    client
        .get("/usage")
        .header("x-api-key", "k_wrong")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    client
        .get("/usage")
        .header("x-api-key", "k_revoked")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN);
}

/// Both outcomes of an interceptor's `Reads`: a group that cannot be decoded is
/// answered before the interceptor runs, and one that can reaches the handler.
async fn exercise_the_interceptor_reads(client: &TestClient<App>) {
    client
        .get("/tenanted")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);

    client
        .get("/tenanted")
        .header("x-tenant", "acme")
        .send()
        .await
        .assert_status(StatusCode::NO_CONTENT);
}

/// Every outcome of the two combined guards.
///
/// `AnyOf` and `AllOf` decide between alternatives at run time, so each is
/// driven through the cases that tell "either" from "both" — the distinction
/// the description is making.
async fn exercise_the_combined_guards(client: &TestClient<App>) {
    // Either alternative alone satisfies `AnyOf`, and a refused key does not
    // stand in the way of the token beside it.
    client
        .get("/either")
        .header("x-api-key", "k_ok")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .get("/either")
        .header("authorization", "Bearer tok_ok")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .get("/either")
        .header("x-api-key", "k_wrong")
        .header("authorization", "Bearer tok_ok")
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Neither alternative presented is the 401 `AnyOf` declares; when every
    // alternative presented was refused, the first refusal is the answer.
    client
        .get("/either")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    client
        .get("/either")
        .header("x-api-key", "k_revoked")
        .header("authorization", "Bearer tok_unknown")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN);

    // `AllOf` succeeds only on both. Half of it is not an anonymous request,
    // and not a sufficient one.
    client
        .get("/both")
        .header("x-api-key", "k_ok")
        .header("authorization", "Bearer tok_ok")
        .send()
        .await
        .assert_status(StatusCode::OK);

    // Neither credential presented is absence, the 401 `AllOf` declares.
    client
        .get("/both")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    client
        .get("/both")
        .header("authorization", "Bearer tok_ok")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    client
        .get("/both")
        .header("x-api-key", "k_ok")
        .header("authorization", "Bearer tok_banned")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN)
        .assert_problem_type(BANNED);
}

/// The default cap every buffering extractor enforces where no limit covers
/// the operation, which is the 413 every operation reading a body declares.
async fn exercise_the_default_body_cap(client: &TestClient<App>) {
    client
        .post("/users")
        .json(&User {
            id: 3,
            name: "n".repeat(2 * 1024 * 1024),
        })
        .send()
        .await
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);
}

/// The 408 every operation reading a body declares, once a body stops
/// part-way for the idle timeout a served body is held to: read by the
/// extractor alone, and through `BodySize`'s count.
#[cfg(feature = "server")]
async fn exercise_the_stalled_bodies(client: &TestClient<App>) {
    /// Yields its one chunk, then waits for good.
    struct Stalls(Option<bytes::Bytes>);

    impl futures_core::Stream for Stalls {
        type Item = bytes::Bytes;

        fn poll_next(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<bytes::Bytes>> {
            match self.get_mut().0.take() {
                Some(chunk) => std::task::Poll::Ready(Some(chunk)),
                None => std::task::Poll::Pending,
            }
        }
    }

    for path in ["/users", "/limits/size"] {
        client
            .post(path)
            .body_stream(
                "application/json",
                Stalls(Some(bytes::Bytes::from_static(b"{\"id\": 1, "))),
            )
            .send()
            .await
            .assert_status(StatusCode::REQUEST_TIMEOUT);
    }
}

/// Every status an interceptor contributes, on the one operation it covers.
async fn exercise_the_limits(client: &TestClient<App>) {
    client
        .post("/limits/size")
        .json(&User {
            id: 1,
            name: "s".to_owned(),
        })
        .send()
        .await
        .assert_status(StatusCode::NO_CONTENT);

    client
        .post("/limits/size")
        .json(&User {
            id: 1,
            name: "a name comfortably past sixty-four bytes, which this one certainly is"
                .to_owned(),
        })
        .send()
        .await
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);

    client
        .get("/limits/time")
        .send()
        .await
        .assert_status(StatusCode::NO_CONTENT);

    client
        .get("/limits/time?limit=1")
        .send()
        .await
        .assert_status(StatusCode::REQUEST_TIMEOUT);

    client
        .get("/limits/slots")
        .send()
        .await
        .assert_status(StatusCode::NO_CONTENT);

    // Two overlapping requests, driven with `join!` rather than two spawned
    // tasks: the nextest profile fails a test that leaks one.
    let (held, refused) = tokio::join!(client.get("/limits/slots?limit=1").send(), async {
        tokio::time::sleep(Duration::from_millis(40)).await;
        client.get("/limits/slots").send().await
    });
    held.assert_status(StatusCode::NO_CONTENT);
    refused.assert_status(StatusCode::SERVICE_UNAVAILABLE);

    // The 403 this declares has to be produced, or `assert_declared_responses_covered`
    // reports a response the document predicts and nothing exercises.
    client
        .post("/guarded/write")
        .header("sec-fetch-site", "cross-site")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN);

    client
        .post("/guarded/write")
        .header("sec-fetch-site", "same-origin")
        .send()
        .await
        .assert_status(StatusCode::NO_CONTENT);

    client
        .get("/limits/rate")
        .send()
        .await
        .assert_status(StatusCode::NO_CONTENT);

    client
        .get("/limits/rate")
        .send()
        .await
        .assert_status(StatusCode::TOO_MANY_REQUESTS);

    // Each limited operation still carries the rejections its own extractors
    // declare, and a status declared on one operation is not exercised by
    // producing it on another.
    client
        .post("/limits/size")
        .header("content-type", "application/json")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);

    client
        .post("/limits/size")
        .header("content-type", "text/plain")
        .send()
        .await
        .assert_status(StatusCode::UNSUPPORTED_MEDIA_TYPE);

    client
        .post("/limits/size")
        .json(&serde_json::json!({ "id": "one", "name": 1 }))
        .send()
        .await
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);

    client
        .get("/limits/time?limit=lots")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);

    client
        .get("/limits/slots?limit=lots")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);
}

/// Both halves of the mounted reference.
///
/// Each declares one status and one media type, so this is the whole of what
/// the description claims about them.
#[cfg(feature = "docs")]
async fn exercise_the_reference(client: &TestClient<App>) {
    client
        .get("/docs")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .get("/openapi.json")
        .send()
        .await
        .assert_status(StatusCode::OK);
}

/// Every status a ranged file can answer with, so the document's 200, 206, 304,
/// 412 and 416 are each checked against a response that actually happened.
#[cfg(feature = "assets")]
async fn exercise_the_ranges(client: &TestClient<App>) {
    client
        .get("/files/report.bin")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .get("/files/report.bin")
        .header("range", "bytes=2-5")
        .send()
        .await
        .assert_status(StatusCode::PARTIAL_CONTENT);

    client
        .get("/files/report.bin")
        .header("range", "bytes=99-")
        .send()
        .await
        .assert_status(StatusCode::RANGE_NOT_SATISFIABLE);

    client
        .get("/files/report.bin")
        .header("if-none-match", "\"report-v1\"")
        .send()
        .await
        .assert_status(StatusCode::NOT_MODIFIED);

    client
        .get("/files/report.bin")
        .header("if-match", "\"report-v0\"")
        .header("range", "bytes=2-5")
        .send()
        .await
        .assert_status(StatusCode::PRECONDITION_FAILED);
}
