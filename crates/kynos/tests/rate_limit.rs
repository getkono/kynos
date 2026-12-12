//! The shipped rate limiter, driven over a store.
//!
//! One reason: `Quotas` is the half of rate limiting Kynos does own, and its
//! behaviour is a property of a *sequence* of requests rather than of any one.
//! The estimator and the recovery delay are unit-tested where they live; this
//! drives the whole thing over a built service and reads what came back.

#![cfg(all(feature = "macros", feature = "json"))]

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use kynos::{
    Router,
    error::rejection::AuthRejection,
    http::StatusCode,
    http::forwarded::{ProxyHeader, TrustedProxies},
    middleware::catch_panic::PanicPolicy,
    middleware::rate_limit::{
        RateLimit,
        decision::{Decision, QuotaPolicy, QuotaUnit, RateLimitPolicy},
        key::{
            AdmittedReads, And, ByClientAddress, ByHandler, ByHeader, ByPeerAddress, ByPrincipal,
            ByRoute, RateLimitKey, Shared,
        },
        quota::{Quota, Quotas},
        refusal::RateLimited,
        store::{RateLimitStore, StoreFailure},
    },
    prelude::{Inject, Json},
    response::status::NoContent,
    router::{endpoint::builder::EndpointBuilder, error::RouterError, group::Group},
    security::{
        Authenticates, Authenticator, Head,
        auth::{Auth, MaybeAuth},
        carrier::{BearerToken, presented::Presented},
        schemes::Bearer,
    },
};

#[path = "support/mod.rs"]
mod support;

use support::{get, post};

// --- A store, which is the half Kynos does not ship ----------------------

/// A counter store over a map, which is all the trait asks for.
///
/// Fifteen lines, and that is the point: the seam is two methods because
/// anything richer would be unimplementable against Redis. `examples/rate_limit.rs`
/// is the same shape over `moka`, with eviction.
///
/// It keeps every expiry it was handed beside the counts, so the lifetime a
/// limiter asks a real store for is visible; a map never expires anything.
#[derive(Clone, Debug, Default)]
struct Counters(
    Arc<Mutex<HashMap<String, u64>>>,
    Arc<Mutex<Vec<(String, Duration)>>>,
);

/// A store that always fails, for the two failure policies.
#[derive(Clone, Copy, Debug, Default)]
struct Broken;

#[derive(Debug, thiserror::Error)]
#[error("the counter store is unavailable")]
struct Unavailable;

impl RateLimitStore for Counters {
    type Error = Unavailable;

    fn read(&self, key: &str) -> impl Future<Output = Result<u64, Self::Error>> {
        std::future::ready(Ok(self
            .0
            .lock()
            .expect("no test panics while holding this")
            .get(key)
            .copied()
            .unwrap_or(0)))
    }

    fn increment(
        &self,
        key: &str,
        by: u64,
        expiry: Duration,
    ) -> impl Future<Output = Result<u64, Self::Error>> {
        self.1
            .lock()
            .expect("no test panics while holding this")
            .push((key.to_owned(), expiry));
        let mut counters = self.0.lock().expect("no test panics while holding this");
        let counter = counters.entry(key.to_owned()).or_insert(0);
        *counter += by;
        std::future::ready(Ok(*counter))
    }
}

impl RateLimitStore for Broken {
    type Error = Unavailable;

    fn read(&self, _: &str) -> impl Future<Output = Result<u64, Self::Error>> {
        std::future::ready(Err(Unavailable))
    }

    fn increment(
        &self,
        _: &str,
        _: u64,
        _: Duration,
    ) -> impl Future<Output = Result<u64, Self::Error>> {
        std::future::ready(Err(Unavailable))
    }
}

/// A store reading one count under every key, current window and previous
/// alike, so no answer depends on which window the clock has reached.
#[derive(Clone, Copy, Debug)]
struct Spent(u64);

impl RateLimitStore for Spent {
    type Error = Unavailable;

    fn read(&self, _: &str) -> impl Future<Output = Result<u64, Self::Error>> {
        std::future::ready(Ok(self.0))
    }

    fn increment(
        &self,
        _: &str,
        by: u64,
        _: Duration,
    ) -> impl Future<Output = Result<u64, Self::Error>> {
        std::future::ready(Ok(self.0 + by))
    }
}

// --- The fixture ----------------------------------------------------------

#[kynos::get("/counted")]
async fn counted() -> NoContent {
    NoContent
}

#[kynos::get("/other")]
async fn other() -> NoContent {
    NoContent
}

/// A service limited by `quotas`.
fn limited<S: RateLimitStore>(quotas: Quotas<Shared, S>) -> kynos::router::service::Service<()> {
    Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(RateLimit::new(quotas))
        .build(())
        .expect("a describable router")
}

/// One shared bucket, for the tests that do not care about keying.
fn shared() -> Shared {
    Shared("everyone".into())
}

// --- One quota ------------------------------------------------------------

/// The quota is spent by the requests that were served, and no further.
#[tokio::test]
async fn requests_within_the_quota_are_served_and_the_rest_refused() {
    let service = limited(Quotas::new(shared(), Counters::default()).quota(Quota::new(
        "fixed",
        3,
        Duration::from_secs(600),
    )));

    for expected_remaining in ["2", "1", "0"] {
        let reply = get(&service, "/counted").call().await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        assert_eq!(
            reply.field("x-ratelimit-remaining").as_deref(),
            Some(expected_remaining)
        );
    }

    let refused = get(&service, "/counted").call().await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.field("x-ratelimit-remaining").as_deref(), Some("0"));
    assert!(refused.field("retry-after").is_some());
}

/// A request no operation matched still passes through a router's limiter,
/// but a policy is keyed by the operation and there is none, so it is neither
/// refused nor told a limit -- even with every quota already spent.
#[tokio::test]
async fn a_request_no_operation_matched_is_neither_counted_nor_told_a_limit() {
    let service = limited(Quotas::new(shared(), Spent(10)).quota(Quota::new(
        "fixed",
        3,
        Duration::from_secs(600),
    )));

    let refused = get(&service, "/counted").call().await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);

    let missed = get(&service, "/nowhere").call().await;
    assert_eq!(missed.status, StatusCode::NOT_FOUND);
    for field in [
        "x-ratelimit-limit",
        "x-ratelimit-remaining",
        "x-ratelimit-reset",
        "retry-after",
    ] {
        assert_eq!(missed.field(field), None, "{field}");
    }
}

/// A refused request does not spend quota.
///
/// The reason the algorithm reads before it increments. If a denial counted,
/// a client that kept retrying would push its own window along and the
/// estimate would never fall — a throttled caller could never recover.
#[tokio::test]
async fn a_refused_request_does_not_spend_the_quota_it_was_refused_by() {
    let counters = Counters::default();
    let service = limited(Quotas::new(shared(), counters.clone()).quota(Quota::new(
        "fixed",
        1,
        Duration::from_secs(600),
    )));

    assert_eq!(
        get(&service, "/counted").call().await.status,
        StatusCode::NO_CONTENT
    );

    let counted_after_success = counters.0.lock().expect("no panic").values().sum::<u64>();

    for _ in 0..5 {
        assert_eq!(
            get(&service, "/counted").call().await.status,
            StatusCode::TOO_MANY_REQUESTS
        );
    }

    assert_eq!(
        counters.0.lock().expect("no panic").values().sum::<u64>(),
        counted_after_success,
        "five refusals spent quota they were refused by"
    );
}

/// Burst raises what the service honours, and says so.
///
/// Advertising the sustained rate while honouring more would be a promise the
/// service breaks in the client's favour and then contradicts in its own
/// headers.
#[tokio::test]
async fn a_burst_allowance_is_both_honoured_and_advertised() {
    let service = limited(
        Quotas::new(shared(), Counters::default())
            .quota(Quota::new("fixed", 2, Duration::from_secs(600)).burst(3)),
    );

    let first = get(&service, "/counted").call().await;
    assert_eq!(first.field("x-ratelimit-limit").as_deref(), Some("5"));

    // Four more inside the ceiling of five.
    for _ in 0..4 {
        assert_eq!(
            get(&service, "/counted").call().await.status,
            StatusCode::NO_CONTENT
        );
    }

    assert_eq!(
        get(&service, "/counted").call().await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

/// The shipped limiter's `Retry-After` is when its quota recovers: the rest of
/// the current window, plus however long the carried count takes to decay.
///
/// Exact whatever the wall clock reads, so this runs on the default
/// `SystemClock` rather than one a test moves. With a one-second window the
/// remainder is between a millisecond and one second; with a quota of one, the
/// carried count has to decay all the way, which takes exactly one window. The
/// sum lies in (1 s, 2 s] and rounds up to two at every instant. Reporting the
/// window alone, the remainder alone or the decay alone would each read "1".
#[tokio::test]
async fn the_shipped_limiter_reports_when_its_quota_recovers_as_retry_after() {
    let service = limited(Quotas::new(shared(), Spent(1)).quota(Quota::new(
        "second",
        1,
        Duration::from_secs(1),
    )));

    let refused = get(&service, "/counted").call().await;

    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.field("retry-after").as_deref(), Some("2"));
}

// --- Several quotas -------------------------------------------------------

/// Two windows, and the tighter one refuses first.
#[tokio::test]
async fn the_tightest_quota_is_the_one_that_refuses() {
    let service = limited(
        Quotas::new(shared(), Counters::default())
            .quota(Quota::new("burst", 2, Duration::from_secs(600)))
            .quota(Quota::new("daily", 1_000, Duration::from_secs(86_400))),
    );

    for _ in 0..2 {
        assert_eq!(
            get(&service, "/counted").call().await.status,
            StatusCode::NO_CONTENT
        );
    }

    assert_eq!(
        get(&service, "/counted").call().await.status,
        StatusCode::TOO_MANY_REQUESTS,
        "the per-request window refuses long before the daily one"
    );
}

/// What `quota` has counted in `counters`, across every window.
fn spent(counters: &Counters, quota: &str) -> u64 {
    let infix = format!("|{quota}|");
    counters
        .0
        .lock()
        .expect("no panic")
        .iter()
        .filter(|(key, _)| key.contains(&infix))
        .map(|(_, count)| count)
        .sum()
}

/// A request one quota refuses spends no other quota either.
///
/// Otherwise a client held to its burst rate still drains its daily allowance
/// at the rate it asks, and is locked out for the day having been served a
/// fraction of it. Declared in both orders, since the quotas are checked in
/// the order they were added.
#[tokio::test]
async fn a_request_one_quota_refuses_spends_no_other_quota() {
    for tight_first in [true, false] {
        let counters = Counters::default();
        let burst = Quota::new("burst", 1, Duration::from_secs(600));
        let daily = Quota::new("daily", 1_000, Duration::from_secs(86_400));
        let quotas = Quotas::new(shared(), counters.clone());
        let quotas = if tight_first {
            quotas.quota(burst).quota(daily)
        } else {
            quotas.quota(daily).quota(burst)
        };
        let service = limited(quotas);

        assert_eq!(
            get(&service, "/counted").call().await.status,
            StatusCode::NO_CONTENT
        );

        for _ in 0..5 {
            assert_eq!(
                get(&service, "/counted").call().await.status,
                StatusCode::TOO_MANY_REQUESTS
            );
        }

        assert_eq!(
            spent(&counters, "daily"),
            1,
            "refusals spent the daily quota (burst declared first: {tight_first})"
        );
        assert_eq!(spent(&counters, "burst"), 1);
    }
}

/// A refusal reports what a quota that passed still has, which is everything
/// the refusal did not spend.
#[tokio::test]
async fn a_refusal_reports_the_other_quotas_unspent() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(
            RateLimit::new(
                Quotas::new(shared(), Counters::default())
                    .quota(Quota::new("burst", 1, Duration::from_secs(600)))
                    .quota(Quota::new("daily", 1_000, Duration::from_secs(86_400))),
            )
            .standard_fields(),
        )
        .build(())
        .expect("a describable router");

    let served = get(&service, "/counted").call().await;
    let served = served.field("ratelimit").expect("the limits are reported");
    assert!(served.contains(r#""daily";r=999;"#), "{served}");

    let refused = get(&service, "/counted").call().await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    let refused = refused.field("ratelimit").expect("the limits are reported");
    assert!(refused.contains(r#""burst";r=0;"#), "{refused}");
    assert!(
        refused.contains(r#""daily";r=999;"#),
        "a refusal reported daily quota it did not spend: {refused}"
    );
}

/// Both quotas reach the wire under the standard spelling.
///
/// The limitation that motivates it: the `X-` triple has room for one.
#[tokio::test]
async fn the_standard_spelling_reports_both_windows() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(
            RateLimit::new(
                Quotas::new(shared(), Counters::default())
                    .quota(Quota::new("burst", 5, Duration::from_secs(60)))
                    .quota(Quota::new("daily", 1_000, Duration::from_secs(86_400))),
            )
            .standard_fields(),
        )
        .build(())
        .expect("a describable router");

    let reply = get(&service, "/counted").call().await;
    let policy = reply
        .field("ratelimit-policy")
        .expect("the policies are advertised");

    // In declaration order, and with no `qu`: requests are the draft's
    // default unit.
    assert_eq!(policy, r#""burst";q=5;w=60, "daily";q=1000;w=86400"#);
}

// --- Keying ---------------------------------------------------------------

/// Two routes under one limiter, keyed by route: separate buckets.
#[tokio::test]
async fn keying_by_route_gives_each_operation_its_own_bucket() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(RateLimit::new(
            Quotas::new(ByRoute, Counters::default()).quota(Quota::new(
                "fixed",
                1,
                Duration::from_secs(600),
            )),
        ))
        .build(())
        .expect("a describable router");

    assert_eq!(
        get(&service, "/counted").call().await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get(&service, "/counted").call().await.status,
        StatusCode::TOO_MANY_REQUESTS
    );

    // The other operation's bucket is its own.
    assert_eq!(
        get(&service, "/other").call().await.status,
        StatusCode::NO_CONTENT,
        "one operation's quota refused a request to another"
    );
}

/// A `QUERY` on `/counted`, beside its `GET`.
#[cfg(feature = "openapi32")]
#[kynos::query("/counted")]
async fn search_counted(_: kynos::extract::body::text::Text) -> NoContent {
    NoContent
}

/// Keyed by route, a `QUERY` and a `GET` on one path are two operations, so
/// two buckets: exhausting one leaves the other whole.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn keying_by_route_gives_a_query_a_bucket_apart_from_the_get_beside_it() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, search_counted])
        .intercept(RateLimit::new(
            Quotas::new(ByRoute, Counters::default()).quota(Quota::new(
                "fixed",
                1,
                Duration::from_secs(600),
            )),
        ))
        .build(())
        .expect("a describable router");
    let query = || {
        support::send(
            &service,
            kynos::http::Method::from_bytes(b"QUERY").expect("a method token"),
            "/counted",
        )
        .header("content-type", "text/plain")
        .body("a=1")
    };

    assert_eq!(
        get(&service, "/counted").call().await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get(&service, "/counted").call().await.status,
        StatusCode::TOO_MANY_REQUESTS
    );

    assert_eq!(
        query().call().await.status,
        StatusCode::NO_CONTENT,
        "the GET's quota refused a QUERY on the same path"
    );
    assert_eq!(query().call().await.status, StatusCode::TOO_MANY_REQUESTS);
}

/// Keyed by a header, so two callers do not share a bucket.
#[tokio::test]
async fn keying_by_a_header_separates_two_callers() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(RateLimit::new(
            Quotas::new(
                ByHeader(kynos::http::HeaderName::from_static("x-tenant")),
                Counters::default(),
            )
            .quota(Quota::new("fixed", 1, Duration::from_secs(600))),
        ))
        .build(())
        .expect("a describable router");

    assert_eq!(
        get(&service, "/counted")
            .header("x-tenant", "acme")
            .call()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get(&service, "/counted")
            .header("x-tenant", "acme")
            .call()
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        get(&service, "/counted")
            .header("x-tenant", "other")
            .call()
            .await
            .status,
        StatusCode::NO_CONTENT,
        "one tenant's quota refused another's request"
    );
}

/// Two keys joined: per-tenant *and* per-route.
#[tokio::test]
async fn two_keys_joined_partition_by_both() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(RateLimit::new(
            Quotas::new(
                And(
                    ByHeader(kynos::http::HeaderName::from_static("x-tenant")),
                    ByRoute,
                ),
                Counters::default(),
            )
            .quota(Quota::new("fixed", 1, Duration::from_secs(600))),
        ))
        .build(())
        .expect("a describable router");

    let call = |path: &'static str, tenant: &'static str| {
        let service = &service;
        async move {
            get(service, path)
                .header("x-tenant", tenant)
                .call()
                .await
                .status
        }
    };

    assert_eq!(call("/counted", "acme").await, StatusCode::NO_CONTENT);
    assert_eq!(
        call("/counted", "acme").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // A different route, same tenant.
    assert_eq!(call("/other", "acme").await, StatusCode::NO_CONTENT);
    // The same route, different tenant.
    assert_eq!(call("/counted", "other").await, StatusCode::NO_CONTENT);
}

/// Accepts any bearer token as the account it names, counting every check.
#[derive(Clone, Default)]
struct Accounts(Arc<std::sync::atomic::AtomicUsize>);

impl Authenticator<Bearer, Accounts> for Accounts {
    type Error = AuthRejection;

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "`?` refuses early, which `async fn` states plainly"
    )]
    async fn authenticate(
        &self,
        presented: Presented<BearerToken>,
        _: Head<'_>,
        _: &Accounts,
    ) -> Result<String, AuthRejection> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(presented.require()?.as_str().to_owned())
    }
}

impl Authenticates<Bearer> for Accounts {
    type Authenticator = Self;

    fn authenticator(&self) -> &Self {
        self
    }
}

#[kynos::post("/bundles")]
async fn publish(Auth(account): Auth<Bearer>) -> NoContent {
    assert!(
        !account.is_empty(),
        "the guard's credential reached the handler"
    );
    NoContent
}

/// Keyed on the caller the guard admitted ahead of the limiter, so two
/// accounts do not share a bucket, a caller without a credential is refused
/// by the guard before it is counted, and the credential is checked once per
/// request whichever of the two reads it.
#[tokio::test]
async fn keying_by_principal_separates_two_accounts_checked_once() {
    let accounts = Accounts::default();
    let service = Router::<Accounts>::new()
        .guard_first()
        .intercept(RateLimit::new(
            Quotas::new(
                ByPrincipal::new(|Auth(account): &Auth<Bearer>| account.clone()),
                Counters::default(),
            )
            .quota(Quota::new("publish", 1, Duration::from_secs(600))),
        ))
        .mount(kynos::routes![publish])
        .build(accounts.clone())
        .expect("a describable router");

    let call = |token: &'static str| {
        let request = post(&service, "/bundles");
        async move {
            if token.is_empty() {
                request.call().await.status
            } else {
                request
                    .header("authorization", &format!("Bearer {token}"))
                    .call()
                    .await
                    .status
            }
        }
    };

    assert_eq!(call("alice").await, StatusCode::NO_CONTENT);
    assert_eq!(call("alice").await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        call("bob").await,
        StatusCode::NO_CONTENT,
        "one account's quota refused another's request"
    );
    assert_eq!(call("").await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        accounts.0.load(std::sync::atomic::Ordering::SeqCst),
        3,
        "each credential presented was checked once"
    );
}

/// A per-account limit with no key named for a request no guard admitted.
type PerAccount =
    RateLimit<Quotas<ByPrincipal<Auth<Bearer>, fn(&Auth<Bearer>) -> String>, Counters>>;

fn account_of(Auth(account): &Auth<Bearer>) -> String {
    account.clone()
}

fn per_account() -> PerAccount {
    RateLimit::new(
        Quotas::new(
            ByPrincipal::new(account_of as fn(&Auth<Bearer>) -> String),
            Counters::default(),
        )
        .quota(Quota::new("publish", 1, Duration::from_secs(600))),
    )
}

#[kynos::post("/drafts")]
async fn draft(MaybeAuth(account): MaybeAuth<Bearer>) -> NoContent {
    let _ = account;
    NoContent
}

#[kynos::get("/status")]
#[kynos::public]
async fn status() -> NoContent {
    NoContent
}

/// What `router` refuses because a limiter keyed on the caller does not run
/// inside the guard it reads, each as its message says it.
fn unseen_guards<P: PanicPolicy, I, S>(router: &Router<Accounts, P, I, S>) -> Vec<String> {
    router
        .validate()
        .expect("a describable router")
        .into_iter()
        .filter(|violation| matches!(violation.error, RouterError::GuardNotAhead { .. }))
        .map(|violation| format!("{} {}", violation.location, violation.error))
        .collect()
}

/// A per-account limiter the guard does not run ahead of is refused when the
/// router is built, naming the operation, the limiter and both fixes: where
/// no scope calls `guard_first`, where the call comes after the limiter,
/// where the operation takes another guard, and where it takes none.
#[test]
fn a_principal_keyed_limit_no_guard_runs_ahead_of_is_refused() {
    let unguarded = Router::<Accounts>::new()
        .intercept(per_account())
        .mount(kynos::routes![publish]);
    let refused = unseen_guards(&unguarded);
    assert_eq!(refused.len(), 1, "{refused:?}");
    for said in [
        "#/paths/~1bundles/post operation `POST /bundles` is covered by \
         `kynos::middleware::rate_limit::RateLimit<",
        "which keys on what the guard `kynos::security::auth::Auth<kynos::security::schemes::Bearer>` \
         admitted, and that guard does not run ahead of it",
        "call `guard_first()` before `.intercept(...)`",
        "`ByPrincipal::otherwise(...)`",
    ] {
        assert!(refused[0].contains(said), "{:?} lacks {said:?}", refused[0]);
    }
    let Err(kynos::Error::Invalid { violations }) = unguarded.build(Accounts::default()) else {
        panic!("a limiter its guard does not run ahead of must not build");
    };
    assert!(
        violations
            .iter()
            .any(|violation| matches!(violation.error, RouterError::GuardNotAhead { .. }))
    );

    let late = Router::<Accounts>::new()
        .intercept(per_account())
        .guard_first()
        .mount(kynos::routes![publish]);
    assert_eq!(
        unseen_guards(&late).len(),
        1,
        "guard_first after the limiter"
    );

    let other_guard = Router::<Accounts>::new()
        .guard_first()
        .intercept(per_account())
        .mount(kynos::routes![draft]);
    assert_eq!(
        unseen_guards(&other_guard).len(),
        1,
        "an operation taking `MaybeAuth`"
    );

    let no_guard = Router::<Accounts>::new()
        .guard_first()
        .intercept(per_account())
        .mount(kynos::routes![status]);
    assert_eq!(
        unseen_guards(&no_guard).len(),
        1,
        "an operation taking no guard"
    );
}

/// An endpoint's own per-account limiter is inside every scope's chain, so
/// it builds once an enclosing scope runs the guard first, and not before.
#[test]
fn an_endpoints_own_principal_keyed_limit_needs_a_scope_running_the_guard_first() {
    async fn publish_bundle(caller: Auth<Bearer>) -> NoContent {
        let _ = caller;
        NoContent
    }
    let endpoint = || {
        EndpointBuilder::new(
            kynos::openapi::Method::Post,
            kynos::openapi::PathTemplate::parse("/bundles").expect("a usable path template"),
            publish_bundle,
        )
        .intercept(per_account())
    };

    assert_eq!(
        unseen_guards(&Router::<Accounts>::new().mount(endpoint())).len(),
        1
    );
    assert_eq!(
        unseen_guards(
            &Router::<Accounts>::new().group(Group::new("/v1").guard_first().mount(endpoint()))
        ),
        Vec::<String>::new()
    );
}

fn maybe_account_of(MaybeAuth(account): &MaybeAuth<Bearer>) -> String {
    account.clone().unwrap_or_default()
}

/// A key on the account `Auth` admitted joined with one on what guard `G`
/// admitted.
type AccountAnd<G> =
    And<ByPrincipal<Auth<Bearer>, fn(&Auth<Bearer>) -> String>, ByPrincipal<G, fn(&G) -> String>>;

/// A per-account limit joined with what `second` makes of the guard it
/// reads: two guards' admissions in one key.
fn per_account_and<G: Send + Sync + 'static>(
    second: fn(&G) -> String,
) -> RateLimit<Quotas<AccountAnd<G>, Counters>> {
    RateLimit::new(
        Quotas::new(
            And(
                ByPrincipal::new(account_of as fn(&Auth<Bearer>) -> String),
                ByPrincipal::new(second),
            ),
            Counters::default(),
        )
        .quota(Quota::new("publish", 1, Duration::from_secs(600))),
    )
}

/// The second half of an `And` is checked too: keyed on a guard the
/// operation does not take, the limiter is refused naming that guard, though
/// the first half's guard runs ahead of it.
#[test]
fn the_second_half_of_a_principal_keyed_and_is_checked() {
    let both = Router::<Accounts>::new()
        .guard_first()
        .intercept(per_account_and(
            maybe_account_of as fn(&MaybeAuth<Bearer>) -> String,
        ))
        .mount(kynos::routes![publish]);

    let refused = unseen_guards(&both);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].contains("the guard `kynos::security::auth::MaybeAuth<"),
        "{:?}",
        refused[0]
    );
}

/// So is the second half of an `And` an endpoint holds itself, while one
/// whose halves both read the guard its operation takes builds.
#[test]
fn the_second_half_of_an_endpoints_own_principal_keyed_and_is_checked() {
    async fn publish_bundle(caller: Auth<Bearer>) -> NoContent {
        let _ = caller;
        NoContent
    }
    let endpoint = || {
        EndpointBuilder::new(
            kynos::openapi::Method::Post,
            kynos::openapi::PathTemplate::parse("/bundles").expect("a usable path template"),
            publish_bundle,
        )
    };
    let group = || Group::new("/v1").guard_first();

    let refused = unseen_guards(&Router::<Accounts>::new().group(group().mount(
        endpoint().intercept(per_account_and(
            maybe_account_of as fn(&MaybeAuth<Bearer>) -> String,
        )),
    )));
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].contains("the guard `kynos::security::auth::MaybeAuth<"),
        "{:?}",
        refused[0]
    );

    assert_eq!(
        unseen_guards(&Router::<Accounts>::new().group(group().mount(
            endpoint().intercept(per_account_and(account_of as fn(&Auth<Bearer>) -> String)),
        ))),
        Vec::<String>::new()
    );
}

/// An application's policy around another, forwarding what it reads.
struct Wrapped<P>(P);

impl<P: RateLimitPolicy<Accounts>> RateLimitPolicy<Accounts> for Wrapped<P> {
    fn advertised(&self) -> &[QuotaPolicy] {
        self.0.advertised()
    }

    fn reads_admitted(&self) -> AdmittedReads {
        self.0.reads_admitted()
    }

    async fn check(
        &self,
        request: &kynos::http::Request,
        route: kynos::router::operation::Route<'_>,
        context: &Accounts,
    ) -> Decision {
        self.0.check(request, route, context).await
    }
}

/// An application's key around another, forwarding what it reads.
struct Prefixed<K>(K);

impl<K: RateLimitKey<Accounts>> RateLimitKey<Accounts> for Prefixed<K> {
    fn partition(
        &self,
        request: &kynos::http::Request,
        route: kynos::router::operation::Route<'_>,
        context: &Accounts,
    ) -> Option<std::borrow::Cow<'static, str>> {
        let partition = self.0.partition(request, route, context)?;
        Some(format!("tenant:{partition}").into())
    }

    fn reads_admitted(&self) -> AdmittedReads {
        self.0.reads_admitted()
    }
}

/// The refusals `limit` meets mounted over `publish` with no guard run first,
/// and inside a group that runs it first.
fn refused_outside_and_inside_the_guard<I>(limit: impl Fn() -> I) -> [Vec<String>; 2]
where
    I: kynos::middleware::Interceptor<Accounts>,
{
    [
        unseen_guards(
            &Router::<Accounts>::new()
                .intercept(limit())
                .mount(kynos::routes![publish]),
        ),
        unseen_guards(
            &Router::<Accounts>::new().group(
                Group::new("/v1")
                    .guard_first()
                    .intercept(limit())
                    .mount(kynos::routes![publish]),
            ),
        ),
    ]
}

/// A policy an application wraps around `Quotas` keyed on the caller is held
/// to run inside the guard as `Quotas` itself is.
#[test]
fn a_wrapped_principal_keyed_policy_is_checked() {
    let [outside, inside] = refused_outside_and_inside_the_guard(|| {
        RateLimit::new(Wrapped(
            Quotas::new(
                ByPrincipal::new(account_of as fn(&Auth<Bearer>) -> String),
                Counters::default(),
            )
            .quota(Quota::new("publish", 1, Duration::from_secs(600))),
        ))
    });
    assert_eq!(outside.len(), 1, "{outside:?}");
    assert!(outside[0].contains("Wrapped<"), "{:?}", outside[0]);
    assert_eq!(inside, Vec::<String>::new());
}

/// So is a key an application wraps around `ByPrincipal`.
#[test]
fn a_wrapped_principal_key_is_checked() {
    let [outside, inside] = refused_outside_and_inside_the_guard(|| {
        RateLimit::new(
            Quotas::new(
                Prefixed(ByPrincipal::new(account_of as fn(&Auth<Bearer>) -> String)),
                Counters::default(),
            )
            .quota(Quota::new("publish", 1, Duration::from_secs(600))),
        )
    });
    assert_eq!(outside.len(), 1, "{outside:?}");
    assert!(outside[0].contains("Prefixed<"), "{:?}", outside[0]);
    assert_eq!(inside, Vec::<String>::new());
}

/// The controls: the guard run first in the group covering the operation
/// builds, and so does a limiter naming where an unadmitted request goes,
/// whatever covers it.
#[test]
fn a_principal_keyed_limit_builds_inside_its_guard_or_with_otherwise() {
    let grouped = Router::<Accounts>::new().group(
        Group::new("/v1")
            .guard_first()
            .intercept(per_account())
            .mount(kynos::routes![publish]),
    );
    assert_eq!(unseen_guards(&grouped), Vec::<String>::new());

    let otherwise = Router::<Accounts>::new()
        .intercept(RateLimit::new(
            Quotas::new(
                ByPrincipal::new(account_of as fn(&Auth<Bearer>) -> String)
                    .otherwise(ByClientAddress),
                Counters::default(),
            )
            .quota(Quota::new("publish", 1, Duration::from_secs(600))),
        ))
        .mount(kynos::routes![publish, draft, status]);
    assert_eq!(unseen_guards(&otherwise), Vec::<String>::new());
    otherwise
        .build(Accounts::default())
        .expect("a limiter naming its fallback builds");
}

/// The limit a handler spends, keyed on what only the body names.
type ChallengeLimit = RateLimit<Quotas<ByHandler, Counters>>;

#[derive(serde::Deserialize, kynos::Schema)]
struct Challenge {
    username: String,
}

#[derive(Debug, thiserror::Error, kynos::ApiError)]
enum ChallengeError {
    #[error("too many challenges for this username")]
    #[problem(transparent, from)]
    Throttled(RateLimited),
}

#[kynos::post("/auth/challenge")]
#[kynos::public]
async fn challenge(
    Inject(limit): Inject<Arc<ChallengeLimit>>,
    Json(body): Json<Challenge>,
) -> Result<NoContent, ChallengeError> {
    limit.spend(&body.username).await?;
    Ok(NoContent)
}

/// A handler spending a limit keyed on a body field answers the 429 an
/// interceptor would — `Retry-After` and the rate-limit fields with it — and
/// its error type declares that 429 on the operation.
#[tokio::test]
async fn a_handler_spending_a_body_keyed_limit_answers_and_declares_the_429() {
    let limit = Arc::new(ChallengeLimit::new(
        Quotas::new(ByHandler, Counters::default()).quota(Quota::new(
            "challenge",
            1,
            Duration::from_secs(600),
        )),
    ));
    let router = || Router::<Arc<ChallengeLimit>>::new().mount(kynos::routes![challenge]);
    let service = router()
        .build(Arc::clone(&limit))
        .expect("a describable router");

    let call = |username: &'static str| {
        post(&service, "/auth/challenge")
            .header("content-type", "application/json")
            .body(format!(r#"{{"username":"{username}"}}"#))
            .call()
    };

    assert_eq!(call("alice").await.status, StatusCode::NO_CONTENT);
    let refused = call("alice").await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        refused.field("retry-after").is_some(),
        "{:?}",
        refused.headers
    );
    assert_eq!(refused.field("x-ratelimit-limit").as_deref(), Some("1"));
    assert_eq!(refused.field("x-ratelimit-remaining").as_deref(), Some("0"));
    assert_eq!(
        call("bob").await.status,
        StatusCode::NO_CONTENT,
        "one username's quota refused another's challenge"
    );

    let document = serde_json::to_value(router().openapi().expect("a describable router"))
        .expect("a serializable document");
    let declared = &document["paths"]["/auth/challenge"]["post"]["responses"]["429"];
    for field in ["Retry-After", "X-RateLimit-Limit", "X-RateLimit-Remaining"] {
        assert!(
            declared["headers"].get(field).is_some(),
            "{field} undeclared: {declared}"
        );
    }
}

/// A key that exempts a request reads no counter and reports the full quota.
#[tokio::test]
async fn an_exempt_request_spends_nothing_and_is_told_so() {
    let counters = Counters::default();
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(RateLimit::new(
            Quotas::new(
                |_: &kynos::http::Request, _: kynos::router::operation::Route<'_>, (): &()| None,
                counters.clone(),
            )
            .quota(Quota::new("fixed", 1, Duration::from_secs(600))),
        ))
        .build(())
        .expect("a describable router");

    for _ in 0..5 {
        let reply = get(&service, "/counted").call().await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        assert_eq!(reply.field("x-ratelimit-remaining").as_deref(), Some("1"));
    }

    assert!(
        counters.0.lock().expect("no panic").is_empty(),
        "an exempt request touched the store"
    );
}

// --- When the store cannot answer ----------------------------------------

/// A counter store outage must not become an API outage: every request is
/// served and told the whole quota is left, since nothing could be counted.
///
/// The window is one second, so the rest of it rounds up to exactly one at
/// every instant, the way the recovery case above pins its delay.
#[tokio::test]
async fn a_store_that_cannot_answer_allows_by_default() {
    let service = limited(Quotas::new(shared(), Broken).quota(Quota::new(
        "fixed",
        3,
        Duration::from_secs(1),
    )));

    for _ in 0..5 {
        let reply = get(&service, "/counted").call().await;

        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        assert_eq!(reply.field("x-ratelimit-limit").as_deref(), Some("3"));
        assert_eq!(reply.field("x-ratelimit-remaining").as_deref(), Some("3"));
        assert_eq!(reply.field("x-ratelimit-reset").as_deref(), Some("1"));
    }
}

/// A deployment that would rather refuse can say so, and gets the 429 the
/// limiter already declares, with nothing left and a wait of the rest of the
/// window — exactly one second, for the reason the case above gives.
///
/// Not a 503: a second status here would collide with `Concurrency` on any
/// route carrying both, and the pair would be refused.
#[tokio::test]
async fn a_store_that_cannot_answer_refuses_where_that_was_selected() {
    let service = limited(
        Quotas::new(shared(), Broken)
            .on_store_failure(StoreFailure::Deny)
            .quota(Quota::new("fixed", 3, Duration::from_secs(1))),
    );

    let reply = get(&service, "/counted").call().await;

    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(reply.field("retry-after").as_deref(), Some("1"));
    assert_eq!(reply.field("x-ratelimit-limit").as_deref(), Some("3"));
    assert_eq!(reply.field("x-ratelimit-remaining").as_deref(), Some("0"));
    assert_eq!(reply.field("x-ratelimit-reset").as_deref(), Some("1"));
}

/// A counter is kept for two of its windows, since the sliding estimate reads
/// the previous window's count as well as the current one; a store honouring
/// a shorter lifetime would forget the count the estimate carries over.
#[tokio::test]
async fn each_counter_is_kept_for_two_of_its_windows() {
    let counters = Counters::default();
    let service = limited(
        Quotas::new(shared(), counters.clone())
            .quota(Quota::new("burst", 5, Duration::from_secs(600)))
            .quota(Quota::new("daily", 1_000, Duration::from_secs(86_400))),
    );

    let reply = get(&service, "/counted").call().await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);

    let expiries: Vec<(String, Duration)> = counters
        .1
        .lock()
        .expect("no panic")
        .iter()
        .map(|(key, expiry)| {
            let quota = key.split('|').nth(1).expect("a quota name in the key");
            (quota.to_owned(), *expiry)
        })
        .collect();

    assert_eq!(
        expiries,
        [
            ("burst".to_owned(), Duration::from_secs(1_200)),
            ("daily".to_owned(), Duration::from_secs(172_800)),
        ]
    );
}

/// Behind a proxy, every client shares the peer address — so a per-IP quota
/// keyed on it is silently a global one.
///
/// The defect `ByClientAddress` exists for. Both requests arrive on the same
/// (absent) socket and carry different `Forwarded` clients; with the key that
/// reads the socket they share a bucket.
#[tokio::test]
async fn keying_by_peer_address_puts_every_proxied_client_in_one_bucket() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .trusted_proxies(TrustedProxies::hops(ProxyHeader::Forwarded, 1))
        .intercept(RateLimit::new(
            Quotas::new(ByPeerAddress, Counters::default()).quota(Quota::new(
                "fixed",
                1,
                Duration::from_secs(600),
            )),
        ))
        .build(())
        .expect("a describable router");

    assert_eq!(
        get(&service, "/counted")
            .header("forwarded", "for=203.0.113.7")
            .call()
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    assert_eq!(
        get(&service, "/counted")
            .header("forwarded", "for=198.51.100.9")
            .call()
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS,
        "a different client was refused by the first client's quota, which is what \
         keying on the peer address does behind a proxy"
    );
}

/// The same two requests, keyed by the resolved client address.
#[tokio::test]
async fn keying_by_client_address_separates_two_clients_behind_one_proxy() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .trusted_proxies(TrustedProxies::hops(ProxyHeader::Forwarded, 1))
        .intercept(RateLimit::new(
            Quotas::new(ByClientAddress, Counters::default()).quota(Quota::new(
                "fixed",
                1,
                Duration::from_secs(600),
            )),
        ))
        .build(())
        .expect("a describable router");

    assert_eq!(
        get(&service, "/counted")
            .header("forwarded", "for=203.0.113.7")
            .call()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get(&service, "/counted")
            .header("forwarded", "for=203.0.113.7")
            .call()
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS,
        "the same client was not counted twice"
    );
    assert_eq!(
        get(&service, "/counted")
            .header("forwarded", "for=198.51.100.9")
            .call()
            .await
            .status,
        StatusCode::NO_CONTENT,
        "one client's quota refused another's request"
    );
}

/// Without a trust policy, `ByClientAddress` believes nothing.
///
/// The safe default made visible: an unconfigured service must not let a client
/// pick the bucket it counts against by writing its own `Forwarded`.
#[tokio::test]
async fn an_unconfigured_service_ignores_the_client_address_a_request_claims() {
    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(RateLimit::new(
            Quotas::new(ByClientAddress, Counters::default()).quota(Quota::new(
                "fixed",
                1,
                Duration::from_secs(600),
            )),
        ))
        .build(())
        .expect("a describable router");

    assert_eq!(
        get(&service, "/counted")
            .header("forwarded", "for=203.0.113.7")
            .call()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get(&service, "/counted")
            .header("forwarded", "for=198.51.100.9")
            .call()
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS,
        "a client chose its own bucket by writing a header nobody was trusted to send"
    );
}

// --- A policy Kynos does not ship ----------------------------------------
//
// Everything above drives `Quotas`, the policy Kynos does ship. `RateLimitPolicy`
// is the seam an application implements instead when it wants a different
// algorithm -- a token bucket, a leaky bucket, a quota bought per month --
// and nothing asserted that the seam carries a decision to the wire.
//
// That is what `examples/token_bucket.rs` is written against, and it is the
// half Kynos owns: an application supplies the answer, Kynos supplies the 429,
// the `Retry-After` and the fields.

/// A policy that answers from a script rather than from a clock.
///
/// Deliberately trivial. The point under test is the seam, not an algorithm --
/// a real one lives in `examples/token_bucket.rs`, where it can be read as a
/// whole.
struct Scripted {
    /// What each successive request is answered with.
    answers: Mutex<std::vec::IntoIter<kynos::middleware::rate_limit::decision::Decision>>,
    advertised: Vec<kynos::middleware::rate_limit::decision::QuotaPolicy>,
}

impl<C: Sync + 'static> kynos::middleware::rate_limit::decision::RateLimitPolicy<C> for Scripted {
    fn advertised(&self) -> &[kynos::middleware::rate_limit::decision::QuotaPolicy] {
        &self.advertised
    }

    fn reads_admitted(&self) -> AdmittedReads {
        AdmittedReads::none()
    }

    fn check(
        &self,
        _request: &kynos::http::Request,
        _route: kynos::router::operation::Route<'_>,
        _context: &C,
    ) -> impl Future<Output = kynos::middleware::rate_limit::decision::Decision> {
        std::future::ready(
            self.answers
                .lock()
                .expect("no holder of this lock panics")
                .next()
                .expect("the script covers every request the test makes"),
        )
    }
}

/// An application's own policy reaches the wire as a 429 with a `Retry-After`.
///
/// The seam `examples/token_bucket.rs` is built on. Without this, a policy that
/// decided correctly and was then dropped on the floor would look identical to
/// one that allowed everything.
#[tokio::test]
async fn a_policy_kynos_does_not_ship_reaches_the_wire() {
    use kynos::middleware::rate_limit::decision::{Decision, QuotaPolicy, QuotaUnit, ServiceLimit};

    let limit = |remaining| ServiceLimit::new("burst", 10, remaining, Duration::from_secs(2));

    let service = Router::<()>::new()
        .mount(kynos::routes![counted, other])
        .intercept(
            RateLimit::new(Scripted {
                answers: Mutex::new(
                    vec![
                        Decision::allow(limit(9)),
                        Decision::deny(Duration::from_secs(7), limit(0)),
                    ]
                    .into_iter(),
                ),
                advertised: vec![QuotaPolicy::new(
                    "burst",
                    10,
                    Some(Duration::from_secs(2)),
                    QuotaUnit::Requests,
                )],
            })
            .standard_fields(),
        )
        .build(())
        .expect("a describable router");

    let allowed = get(&service, "/counted").call().await;
    assert_eq!(allowed.status, StatusCode::NO_CONTENT);
    assert_eq!(
        allowed.field("ratelimit").as_deref(),
        Some("\"burst\";r=9;t=2")
    );

    let refused = get(&service, "/counted").call().await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);

    // The two time fields come from two places, and the script gives them
    // different values so that a wiring which read one from the other would
    // fail here. `Retry-After` is the `Denial`'s own wait -- when this client
    // may try again -- while `t=` is the `ServiceLimit`'s `reset`, which is
    // when the quota replenishes. A policy is free to make them agree; Kynos
    // does not make them agree on its behalf.
    assert_eq!(refused.field("retry-after").as_deref(), Some("7"));
    assert_eq!(
        refused.field("ratelimit").as_deref(),
        Some("\"burst\";r=0;t=2")
    );
}

// --- Two limiters on one route ----------------------------------------------
//
// Two limiters of one spelling naming one problem type answer the same 429 with
// the same fields, so the collision check lets both cover an operation. What a
// response then carries is decided here: the refusing limiter's fields on a
// 429, and the tightest allowance on a success.

/// A limiter answering from `answers`, advertising `advertised`.
fn scripted(
    answers: Vec<kynos::middleware::rate_limit::decision::Decision>,
    advertised: Vec<QuotaPolicy>,
) -> RateLimit<Scripted> {
    RateLimit::new(Scripted {
        answers: Mutex::new(answers.into_iter()),
        advertised,
    })
}

/// One limit, named `name`, of ten with `remaining` left.
fn of_ten(
    name: &'static str,
    remaining: u64,
) -> kynos::middleware::rate_limit::decision::ServiceLimit {
    kynos::middleware::rate_limit::decision::ServiceLimit::new(
        name,
        10,
        remaining,
        Duration::from_secs(2),
    )
}

/// The triple a response carries: limit, remaining, and `Retry-After`.
fn triple(reply: &support::Reply) -> [Option<String>; 3] {
    [
        reply.field("x-ratelimit-limit"),
        reply.field("x-ratelimit-remaining"),
        reply.field("retry-after"),
    ]
}

/// The outer limiter's allowance replaces the inner one's only where it leaves
/// less; either one's refusal is the 429 sent, carrying its own fields; and a
/// request the outer one refuses never reaches the inner one, whose script
/// would run out.
#[tokio::test]
async fn two_limiters_report_the_refusal_or_the_tightest_allowance() {
    let quota = |limit: u64, remaining| {
        kynos::middleware::rate_limit::decision::ServiceLimit::new(
            "fixed",
            limit,
            remaining,
            Duration::from_secs(2),
        )
    };
    let outer = scripted(
        vec![
            Decision::allow(quota(10, 7)),
            Decision::allow(quota(10, 3)),
            Decision::allow(quota(10, 2)),
            Decision::deny(Duration::from_secs(9), quota(10, 0)),
        ],
        Vec::new(),
    );
    let inner = scripted(
        vec![
            Decision::allow(quota(5, 4)),
            Decision::allow(quota(5, 4)),
            Decision::deny(Duration::from_secs(7), quota(5, 0)),
        ],
        Vec::new(),
    );
    let service = Router::<()>::new()
        .intercept(outer)
        .group(
            Group::new("/")
                .intercept(inner)
                .mount(kynos::routes![counted]),
        )
        .build(())
        .expect("a describable router");

    let mut replies = Vec::new();
    for _ in 0..4 {
        replies.push(get(&service, "/counted").call().await);
    }
    let some = |value: &str| Some(value.to_owned());

    assert_eq!(replies[0].status, StatusCode::NO_CONTENT);
    assert_eq!(
        triple(&replies[0]),
        [some("5"), some("4"), None],
        "the inner limit is tighter"
    );
    assert_eq!(replies[1].status, StatusCode::NO_CONTENT);
    assert_eq!(
        triple(&replies[1]),
        [some("10"), some("3"), None],
        "the outer limit is tighter"
    );
    assert_eq!(replies[2].status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        triple(&replies[2]),
        [some("5"), some("0"), some("7")],
        "the inner limit refused"
    );
    assert_eq!(replies[3].status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        triple(&replies[3]),
        [some("10"), some("0"), some("9")],
        "the outer limit refused"
    );
}

/// In the draft's spelling the fields name their limit, so a tie is seen to
/// keep the inner limiter's, and an outer allowance advertising no policy is
/// seen to leave no `RateLimit-Policy` of the inner one's behind it.
#[tokio::test]
async fn two_structured_limiters_carry_one_limiters_fields_whole() {
    let policy =
        |name| QuotaPolicy::new(name, 10, Some(Duration::from_secs(2)), QuotaUnit::Requests);
    let outer = scripted(
        vec![
            Decision::allow(of_ten("outer", 4)),
            Decision::allow(of_ten("outer", 1)),
        ],
        Vec::new(),
    )
    .standard_fields();
    let inner = scripted(
        vec![
            Decision::allow(of_ten("inner", 4)),
            Decision::allow(of_ten("inner", 4)),
        ],
        vec![policy("inner")],
    )
    .standard_fields();
    let service = Router::<()>::new()
        .mount(kynos::routes![counted])
        .intercept(outer)
        .intercept(inner)
        .build(())
        .expect("a describable router");

    let tied = get(&service, "/counted").call().await;
    assert_eq!(
        tied.field("ratelimit").as_deref(),
        Some("\"inner\";r=4;t=2")
    );
    assert_eq!(
        tied.field("ratelimit-policy").as_deref(),
        Some("\"inner\";q=10;w=2")
    );

    let tighter = get(&service, "/counted").call().await;
    assert_eq!(
        tighter.field("ratelimit").as_deref(),
        Some("\"outer\";r=1;t=2")
    );
    assert_eq!(tighter.field("ratelimit-policy"), None);
}

/// A route under two limiters declares exactly what it declares under one:
/// one 429, and one set of fields on its success.
#[test]
fn two_limiters_sharing_a_refusal_declare_it_once() {
    /// A named type, which narrows the 429's schema to it.
    struct Throttled;

    impl kynos::error::problem::ProblemType for Throttled {
        const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/throttled");
    }

    let limit = || {
        RateLimit::new(Quotas::new(shared(), Counters::default()).quota(Quota::new(
            "fixed",
            3,
            Duration::from_secs(600),
        )))
        .standard_fields()
        .problem_type::<Throttled>()
    };
    let responses = |document: kynos::Result<kynos::openapi::Document>| {
        serde_json::to_value(document.expect("a describable router"))
            .expect("a serializable document")["paths"]["/counted"]["get"]["responses"]
            .clone()
    };

    let once = responses(
        Router::<()>::new()
            .mount(kynos::routes![counted])
            .intercept(limit())
            .openapi(),
    );
    let twice = responses(
        Router::<()>::new()
            .intercept(limit())
            .group(
                Group::new("/")
                    .intercept(limit())
                    .mount(kynos::routes![counted]),
            )
            .openapi(),
    );

    assert!(once["429"].to_string().contains("throttled"), "{once}");
    assert_eq!(twice, once);
}

/// A handler's own refusal is a refusal like a limiter's, so a mounted limiter
/// allowing the request carries the handler's fields on rather than its own.
#[tokio::test]
async fn a_mounted_limiter_carries_a_handler_refusal_on() {
    let limit = Arc::new(ChallengeLimit::new(
        Quotas::new(ByHandler, Counters::default()).quota(Quota::new(
            "challenge",
            1,
            Duration::from_secs(600),
        )),
    ));
    let service = Router::<Arc<ChallengeLimit>>::new()
        .mount(kynos::routes![challenge])
        .intercept(scripted(
            vec![
                Decision::allow(of_ten("mounted", 9)),
                Decision::allow(of_ten("mounted", 8)),
            ],
            Vec::new(),
        ))
        .build(limit)
        .expect("a describable router");
    let call = || {
        post(&service, "/auth/challenge")
            .header("content-type", "application/json")
            .body(r#"{"username":"alice"}"#)
            .call()
    };

    let allowed = call().await;
    assert_eq!(allowed.status, StatusCode::NO_CONTENT);
    assert_eq!(allowed.field("x-ratelimit-limit").as_deref(), Some("10"));

    let refused = call().await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.field("x-ratelimit-limit").as_deref(), Some("1"));
    assert_eq!(refused.field("x-ratelimit-remaining").as_deref(), Some("0"));
}

/// The setup two limiters are for: one keyed on the client ahead of the guard,
/// so a credential the guard refuses still spends it, and one keyed on the
/// account the guard admitted.
#[tokio::test]
async fn a_client_limit_ahead_of_the_guard_counts_what_the_guard_refuses() {
    let service = Router::<Accounts>::new()
        .intercept(RateLimit::new(
            Quotas::new(ByPeerAddress, Counters::default()).quota(Quota::new(
                "client",
                3,
                Duration::from_secs(600),
            )),
        ))
        .guard_first()
        .intercept(per_account())
        .mount(kynos::routes![publish])
        .build(Accounts::default())
        .expect("a describable router");

    let call = |token: Option<&'static str>| {
        let request = post(&service, "/bundles");
        async move {
            match token {
                Some(token) => request.header("authorization", &format!("Bearer {token}")),
                None => request,
            }
            .call()
            .await
            .status
        }
    };

    assert_eq!(call(Some("alice")).await, StatusCode::NO_CONTENT);
    assert_eq!(
        call(Some("alice")).await,
        StatusCode::TOO_MANY_REQUESTS,
        "the account limit refused"
    );
    assert_eq!(call(None).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        call(Some("bob")).await,
        StatusCode::TOO_MANY_REQUESTS,
        "the refused credential spent the client's last request"
    );
}
