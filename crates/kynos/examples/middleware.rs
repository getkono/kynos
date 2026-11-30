//! Writing middleware that declares what it does, and the interceptors Kynos
//! ships.
//!
//! Run it with compression and tracing on:
//!
//! ```text
//! cargo run -p kynos --example middleware --features compression
//! ```
//!
//! A `tower::Layer` can change the status, rewrite the body, add headers or
//! refuse the request, and nothing in its type says which — so wrapping an
//! operation in one silently invalidates its description. An `Interceptor`'s
//! signature *is* its declaration, and that declaration propagates into every
//! operation it covers, automatically and correctly.
//!
//! Six things are worth noticing:
//!
//! * **There is nothing to keep in step.** `Short` is the responses an
//!   interceptor can answer with *and* the only way to answer; `Adds` is the
//!   headers it attaches *and* its return type; `Reads` is the headers it
//!   declares *and* what it is handed. A `tower::Layer` cannot be accepted
//!   precisely because it has no way to say any of that.
//! * **The declaration is inert data.** It is read from types, so a description
//!   never requires running the service to obtain. A description you could only
//!   get by starting the server is one you could not check in CI.
//! * **Two interceptors that disagree never serve.** Two claiming the same
//!   status, or setting the same header, do not compile wherever the types hold
//!   both. An operation's own against a scope its type does not reach — its
//!   group's router, or a `Group::intercept` after the `mount` — is refused
//!   when the router is built, which is still before production.
//! * **An observer is a different thing, and `Trace` is one.** It cannot
//!   change a request or a response, so it contributes nothing to any
//!   description. That is the right shape for tracing: a log line is not part
//!   of the contract. [`tracing.rs`](tracing.rs) writes one.
//! * **Scope is the same question as documentation scope.** An interceptor on
//!   the router covers every operation and appears in every description; one on
//!   a group covers that group. There is no way to apply one and not document
//!   it, and no way to document it at a different scope than it runs at.
//! * **An empty declaration is a declaration.** `BodyTimeout` answers with
//!   nothing, because by the time a response body is streaming the status and
//!   the headers have already gone. Saying so in the type is what lets it
//!   compose with every limit below it — there is no status to
//!   collide on. Where a limit *does* answer, the response
//!   is a parameter: `Timeout::answer_with` substitutes a type of your own, and
//!   because that type is a `ShortCircuit` the document still describes exactly
//!   what the service can send.

// The traits are written as an application writes them, with `async fn`,
// where a body that happens not to wait would otherwise be a `ready`.
#![allow(clippy::unused_async_trait_impl)]

use std::{convert::Infallible, net::Ipv4Addr, num::NonZeroUsize, time::Duration};

use kynos::{
    http,
    middleware::{
        Continued, Interceptor, Next,
        compression::{Compression, levels::GzipLevel},
        cors::Cors,
        limits::{
            body_size::BodySize, body_timeout::BodyTimeout, concurrency::Concurrency,
            timeout::Timeout,
        },
        rate_limit::{
            RateLimit,
            decision::{Decision, QuotaPolicy, QuotaUnit, RateLimitPolicy, ServiceLimit},
            key::AdmittedReads,
        },
        request_id::{CorrelationHeaders, Counter, RequestId, RequestIdSource},
        security_headers::{SecurityHeaders, StrictTransportSecurity},
        stamp::Stamp,
        trace::{Level, Trace},
    },
    openapi::Method,
    prelude::*,
    response::status::NoContent,
    router::operation::Route,
    server::Server,
};
use serde::{Deserialize, Serialize};

/// A user of the service.
#[derive(Schema, Serialize, Deserialize)]
struct User {
    id: u64,
    name: String,
}

/// The header this service correlates on.
///
/// A group rather than a name, because `RequestId` is described while the
/// router is built: the set of headers it adds has to be a `const`, and a name
/// passed at run time is a name no document could have printed.
#[derive(HeaderParams)]
struct CorrelationId {
    #[header(rename = "X-Correlation-Id")]
    correlation_id: String,
}

/// What carrying one identifier means for this group.
///
/// `#[derive(HeaderParams)]` cannot supply this: it knows the names and the
/// schema, and not which of several fields an identifier belongs in. Requiring
/// it is what makes `RequestId::header::<G>()` a compile-time question.
impl CorrelationHeaders for CorrelationId {
    fn from_id(id: http::HeaderValue) -> Self {
        Self {
            // A source that minted a value no field can carry gets an empty
            // one rather than a panicking response path.
            correlation_id: id.to_str().unwrap_or_default().to_owned(),
        }
    }
}

/// A fixed stand-in for a fleet's own identifier format.
///
/// Despite the name, it returns the same UUID for every request: it only shows
/// where a custom source plugs in. Do not copy it into a service as written,
/// where every request would share one identifier; a real source mints a fresh
/// value per call, from a monotonic clock or otherwise.
///
/// `Counter` is unique within one process and no further; `Random` is unique
/// across a fleet, and is what the `tracing` example mounts. A fleet that
/// already has an identifier format replaces either with one trait and one
/// method — Kynos ships no UUID-based source, because that would mean choosing
/// a UUID version for everybody.
struct Monotonic;

impl RequestIdSource for Monotonic {
    fn next_id(&self) -> http::HeaderValue {
        http::HeaderValue::from_static("00000000-0000-4000-8000-000000000000")
    }
}

/// The version every response names, defined once for the whole service.
pub const API_VERSION: &str = "2026-11-01";

/// What `Stamp` sends on every response.
///
/// A `()` field naming the constant, rather than a `String` filled from it:
/// the description then states the one value sent instead of "any string",
/// and the constant is the only place the value is written.
#[derive(HeaderParams)]
struct Versioned {
    /// The version of the API that answered.
    #[header(rename = "X-Api-Version", value = API_VERSION)]
    version: (),
}

/// The credential `RequireSecret` looks for.
///
/// Declared as a group so it arrives extracted. An interceptor cannot claim to
/// read a header it never looks at, because reading it is how it gets one.
#[derive(HeaderParams)]
struct AdminSecret {
    #[header(rename = "X-Admin-Secret")]
    secret: Option<String>,
}

/// The 401 `RequireSecret` answers with.
///
/// `#[derive(ApiError)]` emits both halves of the declaration from one place:
/// the responses the document prints, and the `const` compared when two
/// interceptors cover one operation, at compile time or as the router is built.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("the shared secret was absent or wrong")]
#[problem(status = 401)]
struct SecretRejected;

/// Requires a shared secret.
///
/// The first of the two hand-written interceptors here, and the one that
/// short-circuits. It declares nothing separately: `Short` is the 401 it can
/// answer with, and returning `Err` is the only way to answer at all — so the
/// description cannot promise a set of responses the service does not honour,
/// and cannot omit one it does.
struct RequireSecret {
    secret: &'static str,
}

impl<C: Sync + 'static> Interceptor<C> for RequireSecret {
    type Reads = AdminSecret;
    type Adds = ();
    type Short = SecretRejected;

    /// It reads only the head, so `BodySize` above leaves `GET /admin/reports`
    /// -- whose handler reads no body either -- without a 413.
    const READS_BODY: bool = false;

    async fn intercept(
        &self,
        request: http::Request,
        reads: AdminSecret,
        context: &C,
        next: Next<'_, C>,
    ) -> Result<Continued<()>, SecretRejected> {
        let _ = context;

        if reads.secret.as_deref() != Some(self.secret) {
            return Err(SecretRejected);
        }

        Ok(next.run(request).await)
    }
}

/// The tenant every request under `/tenanted` must name.
#[derive(HeaderParams)]
struct TenantHeader {
    /// Not an `Option`, so the derive declares the parameter required.
    #[header(rename = "X-Tenant")]
    tenant: String,
}

/// Reads a tenant header, and says so by reading it.
///
/// The second hand-written one, and the one that declares a *parameter* rather
/// than a response. There is no separate declaration to keep in step: the group
/// it names in `Reads` is the group it is handed.
#[derive(Clone)]
struct Tenant;

impl<C: Sync + 'static> Interceptor<C> for Tenant {
    type Reads = TenantHeader;
    type Adds = ();

    /// Never answers on its own: a missing `X-Tenant` is a rejection the
    /// extraction produces, not something this body decides.
    type Short = Infallible;

    /// It reads only the head; the 413 on what it guards is the handler's.
    const READS_BODY: bool = false;

    async fn intercept(
        &self,
        request: http::Request,
        reads: TenantHeader,
        context: &C,
        next: Next<'_, C>,
    ) -> Result<Continued<()>, Infallible> {
        let _ = (context, reads.tenant);
        Ok(next.run(request).await)
    }
}

/// Lists users.
#[kynos::get("/users")]
async fn list_users() -> Json<Vec<User>> {
    Json(vec![User {
        id: 1,
        name: "Ada Lovelace".to_owned(),
    }])
}

/// Uploads an avatar.
#[kynos::post("/users/avatar")]
async fn upload_avatar(Json(user): Json<User>) -> NoContent {
    println!("avatar for {}", user.name);
    NoContent
}

/// Serves an administrative report.
#[kynos::get("/reports")]
async fn reports() -> NoContent {
    NoContent
}

/// A rate-limit policy, which is the half Kynos does not prescribe.
///
/// Where counters live and how a client is identified are the application's:
/// prescribing a store would mean prescribing a dependency. What Kynos supplies
/// is the 429, the `Retry-After`, and the `X-RateLimit-*` headers — which it can
/// only do because the decision below reports the numbers they carry.
#[derive(Clone, Debug)]
struct PerProcess {
    /// Requests served so far. A real policy keys this by client and expires
    /// it; one counter is enough to show the shape.
    served: std::sync::Arc<std::sync::atomic::AtomicU32>,
    ceiling: u32,
    /// What the limiter advertises, which is configuration rather than state
    /// and so is built once.
    policies: Vec<QuotaPolicy>,
}

impl PerProcess {
    fn new(ceiling: u32) -> Self {
        Self {
            served: std::sync::Arc::default(),
            ceiling,
            policies: vec![QuotaPolicy::new(
                "per-process",
                u64::from(ceiling),
                Some(Duration::from_secs(60)),
                QuotaUnit::Requests,
            )],
        }
    }
}

impl RateLimitPolicy<()> for PerProcess {
    fn advertised(&self) -> &[QuotaPolicy] {
        &self.policies
    }

    // One process-wide count, keyed on nobody.
    fn reads_admitted(&self) -> AdmittedReads {
        AdmittedReads::none()
    }

    async fn check(&self, _: &http::Request, _: Route<'_>, (): &()) -> Decision {
        let served = self
            .served
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        if served >= self.ceiling {
            return Decision::deny(
                Duration::from_secs(60),
                ServiceLimit::new(
                    "per-process",
                    u64::from(self.ceiling),
                    0,
                    Duration::from_secs(60),
                ),
            );
        }

        // Every number comes from the policy because every one is a property of
        // the counter: the framework cannot know how many remain, and a
        // window's *length* is not the time until it resets.
        Decision::allow(ServiceLimit::new(
            "per-process",
            u64::from(self.ceiling),
            u64::from(self.ceiling - served - 1),
            Duration::from_secs(60),
        ))
    }
}

#[tokio::main]
async fn main() -> kynos::Result<()> {
    // Correlation. `trust_client` is false by default, and that default is
    // the security-relevant one: an identifier a caller chose is an
    // identifier a caller can forge into somebody else's logs.
    //
    // `header` takes a *group type*, not a name. The header this sets and
    // the header every covered operation declares are then the same fact,
    // read from one `const`, rather than two strings that have to agree.
    let request_id = RequestId::new()
        .header::<CorrelationId>()
        .trust_client(false)
        .source(Monotonic);
    // Observability, and the one entry here that is an *observer* rather
    // than an interceptor. An observer cannot change a request or a
    // response, so it contributes nothing to any description -- which is
    // exactly why tracing is one: a log line is not part of the contract.
    // Kynos depends on the `tracing` facade and never on a subscriber, so
    // choosing where the records go stays the application's. `Trace` emits
    // two events per request rather than one span: an observer holds
    // nothing between the two ends it is told about.
    //
    // The closing event's `request_id` is the `AssignedId` the `RequestId`
    // above hands on, whatever header carries it. `correlating` reads the
    // header and the trust setting from it for the opening event, which
    // fires before an identifier is assigned: without it, `Trace` assumes
    // `RequestId::new()` and looks for an inbound `x-request-id`. Both are
    // bound here because `intercept` takes `request_id` by value.
    let trace = Trace::new()
        .level(Level::Info)
        .correlating(&request_id)
        .record_headers(&["x-correlation-id", "x-tenant"]);
    let router = Router::<()>::new()
        // The API version, on every response. First, so nothing mounted
        // outside it answers without it; encoded once, here, so a response
        // pays only for inserting it.
        .intercept(Stamp::new(Versioned { version: () })?)
        // The fields every API response should carry, each documented as the
        // one value it sends. Outermost, so a cache inside it still stores.
        // HSTS is withheld here, since this server listens on plain HTTP and
        // RFC 6797 forbids sending it there.
        .intercept(
            SecurityHeaders::new()
                .strict_transport_security(StrictTransportSecurity::max_age(Duration::from_secs(
                    31_536_000,
                )))
                .deny_framing(),
        )
        // Browsers only. A preflight is answered before any handler runs, and
        // `document_response_headers` is opt-in because CORS headers are a
        // property of the deployment rather than of the API — most descriptions
        // are cleaner without them.
        .intercept(
            Cors::new()
                .allow_origins(["https://app.example.com"])
                .allow_methods([Method::Get, Method::Post])
                .allow_headers(["content-type", "x-tenant"])
                .expose_headers(["x-correlation-id"])
                .max_age(Duration::from_secs(600))
                .allow_credentials()
                .document_response_headers(),
        )
        // Correlation, and the observer that reads it; both are built above.
        .intercept(request_id)
        .observe(trace)
        // Compression negotiates on `Accept-Encoding`. `min_size` exists
        // because compressing a 40-byte body costs more than it saves, and it
        // defaults to 2 KiB: the smallest body at which every coding saves a
        // packet. This service lowers it because its bodies compress well and
        // its clients pay by the octet.
        //
        // Levels are per algorithm and do not share a scale: the three formats
        // number them differently and put the knee of the curve in a different
        // place. Nothing here is set, so each takes its own default -- gzip 6,
        // brotli 4, zstd 3. Brotli's is deliberately not its reference
        // encoder's 11, which is for content with a build step rather than a
        // response generated per request.
        //
        // What `Timeout` cannot see. Its timer stops when the response *head*
        // is ready, so a handler returning a stream is bounded by nothing from
        // that point on. `idle` restarts on every frame, which bounds the gap
        // between them rather than the total -- a long stream that is healthily
        // producing is not a fault, and a stalled one is.
        //
        // It declares no status, and cannot: the status and the headers left
        // before this could fire. That empty declaration is why it collides
        // with nothing and composes with everything here.
        //
        // Mounted *outside* `Compression`, it bounds a body `Compression`
        // streams through or leaves alone. It does not bound a body
        // `Compression` buffers: that read runs inside the chain, before this
        // clock starts. `docs/middleware.md` states what each placement bounds.
        .intercept(BodyTimeout::idle(Duration::from_secs(15)))
        // `GzipLevel::new` and its siblings refuse a number their own format
        // does not define, so a typo is `None` here rather than a runtime
        // surprise in the encoder.
        .intercept(
            Compression::new()
                .min_size(1_024)
                .gzip_level(GzipLevel::new(5).expect("zlib defines level 5")),
        )
        // Limits, each contributing the response it can produce: 408, 413 and
        // 503 respectively. Nothing below lists those statuses, and every
        // operation's description carries them -- the 413 only where the
        // handler reads a body, since `BodySize` covers no other operation.
        //
        // `Timeout` comes first, so it sits *outside* `BodySize` -- which is
        // what makes it bound the read. `BodySize` walks a length-less body
        // frame by frame, so a client sending one frame slowly holds that loop
        // open, and only a timeout wrapping it ends the exchange. The types do
        // not enforce the order; `docs/middleware.md` is where it is stated.
        .intercept(Timeout::new(Duration::from_secs(30)))
        .intercept(BodySize::new(1_048_576))
        .intercept(Concurrency::new(
            NonZeroUsize::new(256).expect("a nonzero concurrency limit"),
        ))
        // Rate limiting. Every number a response prints comes from the policy,
        // because every one is a property of the counters the policy keeps:
        // there is no ceiling argument here to drift from the one it enforces.
        .intercept(RateLimit::new(PerProcess::new(100)))
        // The hand-written ones, at group scope, so only these operations
        // declare the tenant header and only those the shared secret. Scope in
        // the router is scope in the description.
        .group(
            Group::new("/tenanted")
                .intercept(Tenant)
                .mount(kynos::routes![upload_avatar]),
        )
        .group(
            Group::new("/admin")
                .intercept(RequireSecret {
                    secret: "opensesame",
                })
                .mount(kynos::routes![reports]),
        )
        .mount(kynos::routes![list_users]);

    let document = router.openapi()?;
    println!("{}", document.to_json()?);

    // The default source, named so the import is not unused: an application
    // that wants per-process correlation and nothing more takes it as is.
    let _default_source = Counter::default();

    Server::new(router.build(())?)
        .bind((Ipv4Addr::UNSPECIFIED, 3000))
        .serve()
        .await?;
    Ok(())
}
