//! The response cache, over a store.
//!
//! One reason: whether a hit happens is a property of a *sequence* of requests
//! and of what the first one's headers said, which no unit test of the rules
//! can see. A response it declines to store is here too, since only a built
//! service shows it forwarded unchanged.

#![cfg(all(feature = "macros", feature = "json", feature = "cache"))]

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use kynos::{
    Router,
    error::rejection::AuthRejection,
    extract::{body::text::Text, params::header::UnencodableHeader},
    http::etag::ETag,
    http::{Method, StatusCode, header},
    middleware::{
        cache::{
            Cache,
            store::{CacheStore, PrimaryKey, StoredResponse},
        },
        conditional::Conditional,
        security_headers::SecurityHeaders,
    },
    prelude::*,
    response::{headers::WithHeaders, status::NoContent},
    security::{
        Authenticates, Authenticator, Head,
        auth::{Auth, MaybeAuth},
        carrier::{ApiKey, presented::Presented},
    },
};
use serde::{Deserialize, Serialize};

#[path = "support/mod.rs"]
mod support;

use support::{get, send};

/// What a header group encodes to.
type Fields = Vec<(kynos::http::HeaderName, kynos::http::HeaderValue)>;

// --- A store, which is the half Kynos does not ship ----------------------

#[derive(Clone, Debug, Default)]
struct Stored(Arc<Mutex<HashMap<PrimaryKey<'static>, Vec<StoredResponse>>>>);

impl<C: Sync> CacheStore<C> for Stored {
    fn get(&self, key: &PrimaryKey<'_>, _: &C) -> impl Future<Output = Vec<StoredResponse>> {
        std::future::ready(
            self.0
                .lock()
                .expect("no test panics while holding this")
                .get(key)
                .cloned()
                .unwrap_or_default(),
        )
    }

    /// Replaces the variant `response` supersedes, and appends otherwise.
    async fn put(&self, key: PrimaryKey<'static>, response: StoredResponse, _: &C) {
        let mut stored = self.0.lock().expect("no test panics while holding this");
        let variants = stored.entry(key).or_default();
        variants.retain(|variant| !variant.same_variant(&response));
        variants.push(response);
    }

    async fn invalidate(&self, key: &PrimaryKey<'static>, _: &C) {
        self.0
            .lock()
            .expect("no test panics while holding this")
            .remove(key);
    }
}

// --- The fixture ----------------------------------------------------------

/// How many times a handler actually ran.
static CALLS: AtomicUsize = AtomicUsize::new(0);

#[derive(Schema, Serialize, Deserialize)]
struct Report {
    id: u64,
}

/// Cacheable, and says so.
#[kynos::get("/reports")]
async fn reports() -> WithHeaders<Json<Report>, CacheControl> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(Json(Report { id: 1 }), CacheControl)
}

/// Cacheable, and numbers each response by the call that produced it, so a
/// hit names the call it replays.
#[kynos::get("/numbered")]
async fn numbered() -> WithHeaders<Json<Report>, CacheControl> {
    let id = CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report {
            id: u64::try_from(id).expect("a call count fits"),
        }),
        CacheControl,
    )
}

/// Cacheable per `Accept-Language`, and numbered as `numbered` is.
#[kynos::get("/negotiated")]
async fn negotiated() -> WithHeaders<Json<Report>, Negotiated> {
    let id = CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report {
            id: u64::try_from(id).expect("a call count fits"),
        }),
        Negotiated,
    )
}

/// Says nothing about how long it may be reused.
#[kynos::get("/uncacheable")]
async fn uncacheable() -> Json<Report> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    Json(Report { id: 2 })
}

/// Carries its own validator, so `Conditional` has something to match.
#[kynos::get("/tagged")]
async fn tagged() -> WithHeaders<Json<Report>, ETag> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(Json(Report { id: 3 }), ETag::strong("r3"))
}

#[kynos::post("/reports")]
async fn create() -> NoContent {
    NoContent
}

/// An unsafe method whose response states the lifetime `/reports` does.
#[kynos::post("/submissions")]
async fn submit() -> WithHeaders<Json<Report>, CacheControl> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(Json(Report { id: 10 }), CacheControl)
}

/// States a lifetime of zero: storable, and stale from the moment it is.
#[kynos::get("/stale")]
async fn stale() -> WithHeaders<Json<Report>, Stated> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report { id: 11 }),
        Stated(&[("cache-control", "max-age=0")]),
    )
}

/// A 204 that carries a validator.
///
/// Legal, and the case RFC 9110 section 15.4.5 excludes from 304: the status
/// says a 200 is *not* what the request would otherwise have produced.
#[kynos::get("/empty")]
async fn empty() -> WithHeaders<NoContent, ETag> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(NoContent, ETag::strong("e1"))
}

/// A `Cache-Control` a handler attaches to its own response.
#[derive(Clone, Copy, Debug)]
struct CacheControl;

impl kynos::extract::params::header::HeaderParams for CacheControl {
    const NAMES: &'static [&'static str] = &["cache-control"];
    const DESCRIBED: bool = false;
}

impl kynos::extract::params::header::EncodeHeaders for CacheControl {
    fn encode(&self) -> Result<Fields, UnencodableHeader> {
        Ok(vec![(
            header::CACHE_CONTROL,
            kynos::http::HeaderValue::from_static("max-age=60"),
        )])
    }
}

/// A `Cache-Control` and a `Vary: Accept-Language` a handler attaches.
#[derive(Clone, Copy, Debug)]
struct Negotiated;

impl kynos::extract::params::header::HeaderParams for Negotiated {
    const NAMES: &'static [&'static str] = &["cache-control", "vary"];
    const DESCRIBED: bool = false;
}

impl kynos::extract::params::header::EncodeHeaders for Negotiated {
    fn encode(&self) -> Result<Fields, UnencodableHeader> {
        Ok(vec![
            (
                header::CACHE_CONTROL,
                kynos::http::HeaderValue::from_static("max-age=60"),
            ),
            (
                header::VARY,
                kynos::http::HeaderValue::from_static("accept-language"),
            ),
        ])
    }
}

/// A service caching through `store`.
fn cached(store: Stored) -> kynos::router::service::Service<()> {
    Router::<()>::new()
        .mount(kynos::routes![
            reports,
            numbered,
            negotiated,
            uncacheable,
            tagged,
            create,
            empty,
            submit,
            stale
        ])
        .intercept(Cache::new(store).namespace("test"))
        .build(())
        .expect("a describable router")
}

/// Calls since the last reset.
fn calls_during(before: usize) -> usize {
    CALLS.load(Ordering::SeqCst) - before
}

// --- Hits and misses ------------------------------------------------------

#[tokio::test]
async fn a_cacheable_response_is_served_from_the_store_the_second_time() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    let first = get(&service, "/reports").call().await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.field("age").as_deref(), Some("0"));

    let second = get(&service, "/reports").call().await;
    assert_eq!(second.status, StatusCode::OK);
    assert_eq!(second.json()["id"], 1);

    assert_eq!(
        calls_during(before),
        1,
        "the handler ran twice, so nothing was served from the store"
    );
}

/// Storing one negotiation of a resource keeps the others: a store replacing
/// by [`StoredResponse::same_variant`] holds an English and a French variant
/// side by side, and each is served to the request that selects it.
#[tokio::test]
async fn sibling_variants_survive_each_others_storage() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);
    let in_language = |language| {
        get(&service, "/negotiated")
            .header("accept-language", language)
            .call()
    };

    let english = in_language("en").await;
    let french = in_language("fr").await;
    assert_eq!(
        calls_during(before),
        2,
        "a French request hit the English variant"
    );

    let english_again = in_language("en").await;
    let french_again = in_language("fr").await;
    assert_eq!(
        calls_during(before),
        2,
        "storing one variant evicted its sibling"
    );
    assert_eq!(english_again.json()["id"], english.json()["id"]);
    assert_eq!(french_again.json()["id"], french.json()["id"]);
}

/// A hit replays a status the operation already declares, which is why the
/// cache's `Short` is `Infallible` — and every field and octet stored with it,
/// `Age` aside, which a hit recomputes.
///
/// `/numbered` names the call that produced it, so the second answer is shown
/// to be the first one replayed rather than a second one that happens to
/// match.
#[tokio::test]
async fn a_hit_replays_the_status_and_the_headers_that_were_stored() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    let first = get(&service, "/numbered").call().await;
    let second = get(&service, "/numbered").call().await;

    assert_eq!(calls_during(before), 1, "the second request was not a hit");
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(second.status, first.status);
    let mut stored = first.headers.clone();
    let mut replayed = second.headers.clone();
    stored.remove(header::AGE);
    replayed.remove(header::AGE);
    assert_eq!(replayed, stored);
    assert_eq!(second.body, first.body);
}

/// A response that said nothing about reuse is not reused.
#[tokio::test]
async fn a_response_with_no_freshness_is_never_stored() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    for _ in 0..3 {
        assert_eq!(
            get(&service, "/uncacheable").call().await.status,
            StatusCode::OK
        );
    }

    assert_eq!(
        calls_during(before),
        3,
        "a response that stated no lifetime was reused anyway"
    );
}

/// A stored response past its lifetime is not served: `/stale` is stored, and
/// the handler still answers the next request, since nothing here
/// revalidates.
#[tokio::test]
async fn a_stale_entry_is_stored_but_not_served() {
    let store = Stored::default();
    let service = cached(store.clone());
    let before = CALLS.load(Ordering::SeqCst);

    let first = get(&service, "/stale").call().await;
    assert_eq!(first.status, StatusCode::OK);
    assert!(!is_empty(&store), "a zero lifetime was not stored at all");

    let second = get(&service, "/stale").call().await;
    assert_eq!(second.status, StatusCode::OK);
    assert_eq!(
        calls_during(before),
        2,
        "a stored response past its lifetime was served"
    );
}

/// A request no operation matched passes through a router's cache untouched: a
/// key names an operation, so a 404 is neither stored, even under a default
/// lifetime, nor given an `Age`.
#[tokio::test]
async fn a_request_no_operation_matched_is_neither_stored_nor_aged() {
    let store = Stored::default();
    let service = Router::<()>::new()
        .mount(kynos::routes![reports])
        .intercept(
            Cache::new(store.clone())
                .namespace("test")
                .default_freshness(std::time::Duration::from_secs(60)),
        )
        .build(())
        .expect("a describable router");

    for _ in 0..2 {
        let missed = get(&service, "/nowhere").call().await;
        assert_eq!(missed.status, StatusCode::NOT_FOUND);
        assert_eq!(missed.field("age"), None);
    }

    assert!(is_empty(&store), "a fallback was stored");
}

/// An unsafe method is neither stored nor served from the store, even where
/// its response states a lifetime a `GET`'s would be stored under.
#[tokio::test]
async fn an_unsafe_method_is_not_cached() {
    let store = Stored::default();
    let service = cached(store.clone());
    let before = CALLS.load(Ordering::SeqCst);

    for _ in 0..2 {
        assert_eq!(
            send(&service, Method::POST, "/submissions")
                .call()
                .await
                .status,
            StatusCode::OK
        );
    }

    assert_eq!(
        calls_during(before),
        2,
        "a POST was answered from the store"
    );
    assert!(is_empty(&store), "a POST's response was stored");
}

// --- What a precondition may answer ----------------------------------------

/// RFC 9110 section 15.4.5: 304 indicates a request that "would have resulted
/// in a 200 (OK) response if it were not for the fact that the condition
/// evaluated to false".
///
/// The guard was `is_success()`, which also admits 201, 202, 203, 204 and 206.
/// A 204 carrying a validator is the readable case; the one with teeth is 206,
/// where the client asked for a range and a 304 replays `ETag` and `Vary` but
/// no `Content-Range`, leaving it unable to tell "your range is current" from
/// "the whole representation is current".
///
/// Over a `Cache`, as `docs/middleware.md` arranges the two, storing the 204
/// under a default lifetime: the condition then meets a hit, and the hit is
/// still a 204.
#[tokio::test]
async fn a_204_carrying_a_matching_validator_is_not_turned_into_a_304() {
    let service = Router::<()>::new()
        .mount(kynos::routes![reports, uncacheable, tagged, create, empty])
        .intercept(Conditional::new())
        .intercept(
            Cache::new(Stored::default())
                .namespace("test")
                .default_freshness(std::time::Duration::from_secs(60)),
        )
        .build(())
        .expect("a describable router");
    let before = CALLS.load(Ordering::SeqCst);

    for answer in ["the miss", "the hit"] {
        let response = get(&service, "/empty")
            .header(header::IF_NONE_MATCH.as_str(), "\"e1\"")
            .call()
            .await;

        assert_eq!(
            response.status,
            StatusCode::NO_CONTENT,
            "{answer}: a 204 was rewritten as a 304, which claims a 200 was what the handler \
             would have sent"
        );
        assert_eq!(
            response.field(header::ETAG.as_str()).as_deref(),
            Some("\"e1\"")
        );
    }
    assert_eq!(calls_during(before), 1, "the second request was not a hit");
}

// --- What a write drops -----------------------------------------------------

/// RFC 9111 section 4.4: a cache **MUST** invalidate the target URI when it
/// receives a non-error status code in response to an unsafe request method.
///
/// Without it a `PUT` succeeds and the next `GET` is answered from the copy
/// taken before it, until the freshness window lapses — which is the one
/// failure a cache must not have, since the client that made the change is
/// usually the one that reads it back.
#[tokio::test]
async fn an_unsafe_method_invalidates_what_was_stored_for_the_same_target() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    // Store a copy.
    assert_eq!(
        get(&service, "/reports").call().await.status,
        StatusCode::OK
    );

    // Change the resource. `NoContent` is 204, a non-error status.
    assert_eq!(
        send(&service, Method::POST, "/reports").call().await.status,
        StatusCode::NO_CONTENT
    );

    // The stored copy must be gone, so the handler runs again.
    assert_eq!(
        get(&service, "/reports").call().await.status,
        StatusCode::OK
    );

    assert_eq!(
        calls_during(before),
        2,
        "the POST left the stored GET in place, so a stale body was served after a change"
    );
}

/// Only a *non-error* status invalidates, per the same section: "A non-error
/// response is one with a 2xx (Successful) or 3xx (Redirection) status code."
///
/// A refused write changed nothing, so dropping the stored copy would cost a
/// handler call to learn what the cache already knew.
#[tokio::test]
async fn a_failed_unsafe_method_leaves_the_stored_response_alone() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    assert_eq!(
        get(&service, "/reports").call().await.status,
        StatusCode::OK
    );

    // No handler answers PUT anywhere, so this is a 501 — an error status.
    assert_eq!(
        send(&service, Method::PUT, "/reports").call().await.status,
        StatusCode::NOT_IMPLEMENTED
    );

    assert_eq!(
        get(&service, "/reports").call().await.status,
        StatusCode::OK
    );

    assert_eq!(
        calls_during(before),
        1,
        "a refused write invalidated a copy it had no reason to touch"
    );
}

/// A `QUERY` beside the stored `GET`. A 204, so a non-error status: were the
/// method unsafe, its response would invalidate the target.
#[cfg(feature = "openapi32")]
#[kynos::query("/reports")]
async fn search_reports(_: Text) -> NoContent {
    NoContent
}

/// RFC 10008 section 5.1 registers `QUERY` as safe, so the section 4.4
/// invalidation of RFC 9111, which applies to unsafe methods, never runs on its
/// response.
///
/// Without it every search over a collection drops the collection's stored
/// listing, and whether it does would turn on the `http` release an
/// application's graph resolves: before 1.5.0, `http` called `QUERY` unsafe.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_query_leaves_the_stored_response_in_place() {
    let service = Router::<()>::new()
        .mount(kynos::routes![reports, search_reports])
        .intercept(Cache::new(Stored::default()).namespace("test"))
        .build(())
        .expect("a describable router");
    let before = CALLS.load(Ordering::SeqCst);

    assert_eq!(
        get(&service, "/reports").call().await.status,
        StatusCode::OK
    );

    assert_eq!(
        send(
            &service,
            Method::from_bytes(b"QUERY").expect("`QUERY` is a method token"),
            "/reports"
        )
        .header("content-type", "text/plain")
        .body("reports")
        .call()
        .await
        .status,
        StatusCode::NO_CONTENT
    );

    assert_eq!(
        get(&service, "/reports").call().await.status,
        StatusCode::OK
    );

    assert_eq!(
        calls_during(before),
        1,
        "the QUERY invalidated the stored GET, so the handler ran again"
    );
}

/// A `QUERY` beside `numbered`'s `GET`, stating the same lifetime and counted
/// by the same calls, so a reply served from the store would name an earlier
/// call.
#[cfg(feature = "openapi32")]
#[kynos::query("/numbered")]
async fn search_numbered(_: Text) -> WithHeaders<Json<Report>, CacheControl> {
    let id = CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report {
            id: u64::try_from(id).expect("a call count fits"),
        }),
        CacheControl,
    )
}

/// RFC 10008 section 2.7 lets a cache store a `QUERY` response only under a key
/// that includes the request content, and this cache keys on the target alone,
/// so it stores none: a `QUERY` stating a lifetime is answered by its handler
/// every time, and never by the `GET` stored for the same target.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_query_response_is_neither_stored_nor_served_from_the_store() {
    let store = Stored::default();
    let service = Router::<()>::new()
        .mount(kynos::routes![numbered, search_numbered])
        .intercept(Cache::new(store.clone()).namespace("test"))
        .build(())
        .expect("a describable router");
    let before = CALLS.load(Ordering::SeqCst);

    // The `GET` beside it is stored, so the lookup has something to miss.
    assert_eq!(
        get(&service, "/numbered").call().await.status,
        StatusCode::OK
    );

    // The same content twice, then other content: no repeat is a hit.
    for (call, body) in (1..).zip(["a=1", "a=1", "a=2"]) {
        let reply = send(
            &service,
            Method::from_bytes(b"QUERY").expect("`QUERY` is a method token"),
            "/numbered",
        )
        .header("content-type", "text/plain")
        .body(body)
        .call()
        .await;

        assert_eq!(reply.status, StatusCode::OK, "{body}");
        // Each reply names the call that produced it, so none is a replay of
        // the `GET` or of an earlier `QUERY`.
        assert_eq!(
            reply.json()["id"],
            before + call,
            "a QUERY was served from the store"
        );
    }

    assert_eq!(
        calls_during(before),
        4,
        "a QUERY was answered from the store"
    );
    let stored = store.0.lock().expect("no test panics while holding this");
    assert!(
        stored
            .keys()
            .all(|key| key.method == kynos::openapi::Method::Get),
        "a QUERY's response was stored: {:?}",
        stored.keys().collect::<Vec<_>>()
    );
}

// --- Which request a stored response answers ------------------------------

/// RFC 9111 section 2 keys a stored response on the whole target URI, and the
/// authority is part of it.
///
/// Without it, a handler that picks a tenant from `Host` hands one tenant's
/// page to the next one asking for the same path.
#[tokio::test]
async fn a_response_stored_for_one_host_is_not_served_to_another() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    for host in ["a.example.com", "a.example.com", "b.example.com"] {
        assert_eq!(
            get(&service, "/reports")
                .header("host", host)
                .call()
                .await
                .status,
            StatusCode::OK
        );
    }

    assert_eq!(
        calls_during(before),
        2,
        "the second host was answered from the first host's copy, or the first host was never \
         answered from its own"
    );
}

/// A host is matched without regard to case, as RFC 3986 section 3.2.2 compares
/// it, and an authority carried on an absolute-form target names the same
/// resource the same authority carried in `Host` does.
#[tokio::test]
async fn one_host_is_one_key_however_it_was_spelled() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    assert_eq!(
        get(&service, "/reports")
            .header("host", "a.example.com")
            .call()
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        get(&service, "/reports")
            .header("host", "A.Example.COM")
            .call()
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        get(&service, "http://a.example.com/reports")
            .call()
            .await
            .status,
        StatusCode::OK
    );

    assert_eq!(
        calls_during(before),
        1,
        "one host spelled two ways, or carried two ways, was filed under two keys"
    );
}

/// An unsafe method drops the copy stored for its own host, and only that one.
#[tokio::test]
async fn an_unsafe_method_invalidates_only_its_own_hosts_copy() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    for host in ["a.example.com", "b.example.com"] {
        get(&service, "/reports").header("host", host).call().await;
    }

    assert_eq!(
        send(&service, Method::POST, "/reports")
            .header("host", "a.example.com")
            .call()
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    for host in ["a.example.com", "b.example.com"] {
        get(&service, "/reports").header("host", host).call().await;
    }

    assert_eq!(
        calls_during(before),
        3,
        "the write to one host left its own copy in place, or dropped another host's"
    );
}

/// RFC 9111 section 5.2.1.4: a request saying `no-cache` is not answered from
/// the store without validation, and this cache does not validate, so the
/// handler answers it.
///
/// The response it gets is stored as any other is, since the directive limits
/// reuse rather than storage: the request after it is a hit on *that*
/// response, not on the one stored before it.
#[tokio::test]
async fn a_request_saying_no_cache_is_answered_by_the_handler() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    let first = get(&service, "/numbered").call().await;

    let refreshed = get(&service, "/numbered")
        .header("cache-control", "max-age=0, No-Cache")
        .call()
        .await;
    assert_eq!(refreshed.status, StatusCode::OK);
    assert_eq!(
        calls_during(before),
        2,
        "a request saying no-cache was answered from the store"
    );
    assert_ne!(refreshed.json()["id"], first.json()["id"]);

    let after = get(&service, "/numbered").call().await;
    assert_eq!(calls_during(before), 2, "the request after it missed");
    assert_eq!(
        after.json()["id"],
        refreshed.json()["id"],
        "the response to a no-cache request was not stored for the next one"
    );
}

// --- What a response stated about its own lifetime -----------------------

/// Freshness fields a handler states, verbatim.
#[derive(Clone, Copy, Debug)]
struct Stated(&'static [(&'static str, &'static str)]);

impl kynos::extract::params::header::HeaderParams for Stated {
    const NAMES: &'static [&'static str] = &["cache-control", "expires"];
    const DESCRIBED: bool = false;
}

impl kynos::extract::params::header::EncodeHeaders for Stated {
    fn encode(&self) -> Result<Fields, UnencodableHeader> {
        Ok(self
            .0
            .iter()
            .map(|(name, value)| {
                (
                    kynos::http::HeaderName::from_static(name),
                    kynos::http::HeaderValue::from_static(value),
                )
            })
            .collect())
    }
}

/// Expired before it was sent.
#[kynos::get("/expired")]
async fn expired() -> WithHeaders<Json<Report>, Stated> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report { id: 4 }),
        Stated(&[("expires", "Thu, 01 Dec 1994 16:00:00 GMT")]),
    )
}

/// An `Expires` that is no date, which RFC 9111 section 5.3 reads as past.
#[kynos::get("/expires-zero")]
async fn expires_zero() -> WithHeaders<Json<Report>, Stated> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(Json(Report { id: 5 }), Stated(&[("expires", "0")]))
}

/// A `max-age` whose argument is no number.
#[kynos::get("/non-integer")]
async fn non_integer() -> WithHeaders<Json<Report>, Stated> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report { id: 6 }),
        Stated(&[("cache-control", "max-age=abc")]),
    )
}

/// Two `max-age` directives, on the one line a response header group writes.
#[kynos::get("/duplicated")]
async fn duplicated() -> WithHeaders<Json<Report>, Stated> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report { id: 7 }),
        Stated(&[("cache-control", "max-age=60, max-age=120")]),
    )
}

/// Expires long after any test runs, and says nothing else.
#[kynos::get("/expires-later")]
async fn expires_later() -> WithHeaders<Json<Report>, Stated> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report { id: 8 }),
        Stated(&[("expires", "Fri, 01 Jan 2100 00:00:00 GMT")]),
    )
}

/// A `max-age` in the quoted-string form a sender must not generate and a
/// recipient ought to accept (RFC 9111 section 5.2).
#[kynos::get("/quoted")]
async fn quoted() -> WithHeaders<Json<Report>, Stated> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report { id: 9 }),
        Stated(&[("cache-control", "max-age=\"60\"")]),
    )
}

/// A service caching the stated-lifetime routes through a fresh store, under
/// `default`.
fn stating(default: Option<std::time::Duration>) -> kynos::router::service::Service<()> {
    let cache = Cache::new(Stored::default()).namespace("test");
    let cache = match default {
        Some(lifetime) => cache.default_freshness(lifetime),
        None => cache,
    };

    Router::<()>::new()
        .mount(kynos::routes![
            expired,
            expires_zero,
            non_integer,
            duplicated,
            expires_later,
            quoted
        ])
        .intercept(cache)
        .build(())
        .expect("a describable router")
}

/// How many times the handler ran over two requests to `path`.
async fn calls_over_two(service: &kynos::router::service::Service<()>, path: &str) -> usize {
    let before = CALLS.load(Ordering::SeqCst);
    for _ in 0..2 {
        assert_eq!(get(service, path).call().await.status, StatusCode::OK);
    }
    calls_during(before)
}

/// A response whose stated lifetime is already over, or cannot be read, is
/// stale (RFC 9111 sections 4.2.1 and 5.3): the configured default is for a
/// response that stated none, and does not stand in for one that did.
#[tokio::test]
async fn a_past_or_invalid_lifetime_is_not_replaced_by_the_default() {
    let service = stating(Some(std::time::Duration::from_secs(60)));

    for path in ["/expired", "/expires-zero", "/non-integer", "/duplicated"] {
        assert_eq!(
            calls_over_two(&service, path).await,
            2,
            "{path} was served from the store under the default lifetime"
        );
    }
}

/// `Expires` is an explicit lifetime, and a quoted `max-age` a readable one:
/// either is reused with no default configured.
#[tokio::test]
async fn an_expires_or_a_quoted_max_age_is_reused_without_a_default() {
    let service = stating(None);

    for path in ["/expires-later", "/quoted"] {
        assert_eq!(
            calls_over_two(&service, path).await,
            1,
            "{path} was not served from the store"
        );
    }
}

// --- Credentials outside `Authorization` ---------------------------------

/// Who presented the key.
#[derive(Clone, Debug)]
struct Holder;

/// A credential carried in a field of its own, which is the case a check on
/// `Authorization` alone does not see.
#[derive(kynos::SecurityScheme)]
#[security(api_key(in = "header", name = "X-Api-Key"))]
#[security(name = "ReportKey", credential = Holder)]
struct ReportKey;

/// Accepts one issued key.
struct Keys;

impl<C: Sync> Authenticator<ReportKey, C> for Keys {
    type Error = AuthRejection;

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "`?` refuses early, which `async fn` states plainly"
    )]
    async fn authenticate(
        &self,
        presented: Presented<ApiKey>,
        _: Head<'_>,
        _: &C,
    ) -> Result<Holder, AuthRejection> {
        if presented.require()?.as_str() == "k_ok" {
            Ok(Holder)
        } else {
            Err(AuthRejection::unauthenticated())
        }
    }
}

impl Authenticates<ReportKey> for () {
    type Authenticator = Keys;

    fn authenticator(&self) -> &Self::Authenticator {
        &Keys
    }
}

/// Demands the key, and says the response may be reused for a minute.
#[kynos::get("/keyed")]
async fn keyed(Auth(_): Auth<ReportKey>) -> WithHeaders<Json<Report>, CacheControl> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(Json(Report { id: 5 }), CacheControl)
}

/// Honours the key without demanding it, and answers which of the two it got.
#[kynos::get("/feed")]
async fn feed(MaybeAuth(holder): MaybeAuth<ReportKey>) -> WithHeaders<Json<Report>, CacheControl> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(
        Json(Report {
            id: u64::from(holder.is_some()),
        }),
        CacheControl,
    )
}

/// RFC 9111 section 3.5, for a credential `Authorization` does not carry: a
/// response to a request that satisfied the operation's security requirement
/// is not stored unless it says it may be shared, so the anonymous request
/// after it reaches `Auth` and is refused.
#[tokio::test]
async fn a_response_authenticated_by_an_api_key_is_not_served_to_an_anonymous_caller() {
    let service = Router::<()>::new()
        .mount(kynos::routes![keyed])
        .intercept(Cache::new(Stored::default()).namespace("test"))
        .build(())
        .expect("a describable router");

    let keyed = get(&service, "/keyed")
        .header("x-api-key", "k_ok")
        .call()
        .await;
    assert_eq!(keyed.status, StatusCode::OK);

    let anonymous = get(&service, "/keyed").call().await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "the keyed response was stored and replayed to a caller with no key"
    );
}

/// The same, with the cache mounted on the one operation rather than the
/// router: the endpoint's own chain is handed the operation too.
#[tokio::test]
async fn an_endpoint_scoped_cache_does_not_serve_an_authenticated_response_either() {
    let endpoint = kynos::router::endpoint::builder::EndpointBuilder::new(
        kynos::openapi::Method::Get,
        kynos::openapi::PathTemplate::parse("/keyed").expect("valid path"),
        keyed,
    )
    .intercept(Cache::new(Stored::default()).namespace("test"));
    let service = Router::<()>::new()
        .mount(endpoint)
        .build(())
        .expect("a describable router");

    let keyed = get(&service, "/keyed")
        .header("x-api-key", "k_ok")
        .call()
        .await;
    assert_eq!(keyed.status, StatusCode::OK);

    let anonymous = get(&service, "/keyed").call().await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "the keyed response was stored and replayed to a caller with no key"
    );
}

/// An operation that honours a credential without demanding it answers an
/// anonymous request differently from a credentialed one, so neither answer is
/// stored for the other: the keyed request after an anonymous one is not
/// handed the anonymous response.
#[tokio::test]
async fn an_anonymous_response_is_not_served_to_a_caller_presenting_a_key() {
    let service = Router::<()>::new()
        .mount(kynos::routes![feed])
        .intercept(Cache::new(Stored::default()).namespace("test"))
        .build(())
        .expect("a describable router");

    let anonymous = get(&service, "/feed").call().await;
    assert_eq!(anonymous.json()["id"], 0);

    let keyed = get(&service, "/feed")
        .header("x-api-key", "k_ok")
        .call()
        .await;
    assert_eq!(
        keyed.json()["id"],
        1,
        "the anonymous response was replayed to a caller presenting a key"
    );
}

/// The lookup half: a response stored for the same target while the operation
/// was unguarded -- a store outliving a deploy that added the guard, under an
/// unchanged namespace -- is not served once it is guarded, since nothing in it
/// says it may be shared.
#[tokio::test]
async fn a_stored_response_that_does_not_say_it_is_shared_is_not_served_for_a_guarded_operation() {
    /// The same path, before the guard was added.
    #[kynos::get("/keyed")]
    async fn unguarded() -> WithHeaders<Json<Report>, CacheControl> {
        WithHeaders::new(Json(Report { id: 6 }), CacheControl)
    }

    let store = Stored::default();
    let before = Router::<()>::new()
        .mount(kynos::routes![unguarded])
        .intercept(Cache::new(store.clone()).namespace("test"))
        .build(())
        .expect("a describable router");
    assert_eq!(get(&before, "/keyed").call().await.status, StatusCode::OK);

    let after = Router::<()>::new()
        .mount(kynos::routes![keyed])
        .intercept(Cache::new(store).namespace("test"))
        .build(())
        .expect("a describable router");
    assert_eq!(
        get(&after, "/keyed").call().await.status,
        StatusCode::UNAUTHORIZED,
        "a response stored without a guard was served past one"
    );
}

// --- What the cache adds --------------------------------------------------

/// `Age` is declared and set, and it is not described.
///
/// A cache-to-cache field: a generated client has no use for it, which is the
/// same judgement `Vary` and the CORS set already get.
#[test]
fn the_age_field_is_declared_and_not_described() {
    let document = Router::<()>::new()
        .mount(kynos::routes![reports])
        .intercept(Cache::new(Stored::default()).namespace("test"))
        .openapi()
        .expect("a describable router");

    assert_eq!(
        described_fields(&document, "/reports", "200"),
        Vec::<String>::new()
    );
}

/// The header names a `GET` operation's `status` response describes, sorted
/// and lowercased, so no spelling of a name escapes the comparison.
fn described_fields(document: &impl Serialize, path: &str, status: &str) -> Vec<String> {
    let document = serde_json::to_value(document).expect("a serializable document");
    let mut names: Vec<String> = document["paths"][path]["get"]["responses"][status]["headers"]
        .as_object()
        .map(|headers| {
            headers
                .keys()
                .map(|name| name.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Deriving tags describes the `ETag` it adds, because a consumer can act on
/// one — and nothing else beside it.
#[test]
fn a_deriving_cache_describes_the_tag_it_adds() {
    let document = Router::<()>::new()
        .mount(kynos::routes![reports])
        .intercept(Cache::new(Stored::default()).deriving_etags())
        .openapi()
        .expect("a describable router");

    assert_eq!(described_fields(&document, "/reports", "200"), ["etag"]);
}

/// A derived tag is stable across a hit, which is what makes it a validator.
#[tokio::test]
async fn a_derived_tag_is_the_same_on_a_hit_as_on_a_miss() {
    let service = Router::<()>::new()
        .mount(kynos::routes![reports])
        .intercept(Cache::new(Stored::default()).deriving_etags())
        .build(())
        .expect("a describable router");

    let before = CALLS.load(Ordering::SeqCst);
    let first = get(&service, "/reports").call().await;
    let second = get(&service, "/reports").call().await;

    assert_eq!(calls_during(before), 1, "the second request was not a hit");
    let tag = first.field(header::ETAG.as_str()).expect("a derived tag");
    assert_eq!(second.field(header::ETAG.as_str()).as_deref(), Some(&*tag));
}

// --- What is not stored ---------------------------------------------------

#[derive(Schema, Serialize, Deserialize)]
struct Page {
    rows: Vec<u64>,
}

/// Cacheable, and longer than a small bound.
#[kynos::get("/page")]
async fn page() -> WithHeaders<Json<Page>, CacheControl> {
    WithHeaders::new(
        Json(Page {
            rows: (0..64).collect(),
        }),
        CacheControl,
    )
}

/// `page` behind a `Cache` that stores bodies of at most `limit` octets.
fn page_cached_under(store: &Stored, limit: u64) -> kynos::router::service::Service<()> {
    Router::<()>::new()
        .mount(kynos::routes![page])
        .intercept(
            Cache::new(store.clone())
                .namespace("test")
                .max_body_bytes(limit),
        )
        .build(())
        .expect("a describable router")
}

/// `page` as the chain produces it, with nothing in front.
fn page_uncached() -> kynos::router::service::Service<()> {
    Router::<()>::new()
        .mount(kynos::routes![page])
        .build(())
        .expect("a describable router")
}

fn is_empty(store: &Stored) -> bool {
    store
        .0
        .lock()
        .expect("no test panics while holding this")
        .is_empty()
}

/// Declining to store a response is not a licence to alter the one forwarded.
#[tokio::test]
async fn a_response_past_the_storage_bound_reaches_the_client_whole() {
    let store = Stored::default();

    let direct = get(&page_uncached(), "/page").call().await;
    let through = get(&page_cached_under(&store, 64), "/page").call().await;

    assert_eq!(through.status, direct.status);
    let content_type = direct.field(header::CONTENT_TYPE.as_str());
    assert!(content_type.is_some(), "the fixture states its media type");
    assert_eq!(through.field(header::CONTENT_TYPE.as_str()), content_type);
    assert!(!through.body.is_empty(), "the response body was emptied");
    assert_eq!(through.body, direct.body);
    assert!(is_empty(&store), "a body past the bound was stored");
}

/// The bound is inclusive: a body of exactly `max_body_bytes` is stored, and
/// one octet past it is forwarded unstored.
#[tokio::test]
async fn a_body_of_exactly_the_bound_is_stored() {
    let direct = get(&page_uncached(), "/page").call().await;
    let length = u64::try_from(direct.body.len()).expect("a small body");

    let at = Stored::default();
    let stored = get(&page_cached_under(&at, length), "/page").call().await;
    assert_eq!(stored.body, direct.body);
    assert!(!is_empty(&at), "a body of exactly the bound was not stored");

    let under = Stored::default();
    let declined = get(&page_cached_under(&under, length - 1), "/page")
        .call()
        .await;
    assert_eq!(declined.body, direct.body);
    assert!(
        is_empty(&under),
        "a body one octet past the bound was stored"
    );
}

/// What a cache given no bound stores at most.
const MEBIBYTE: usize = 1_048_576;

#[kynos::get("/sized/at")]
async fn at_the_default() -> WithHeaders<Text, CacheControl> {
    WithHeaders::new(Text("a".repeat(MEBIBYTE)), CacheControl)
}

#[kynos::get("/sized/past")]
async fn past_the_default() -> WithHeaders<Text, CacheControl> {
    WithHeaders::new(Text("a".repeat(MEBIBYTE + 1)), CacheControl)
}

/// A cache given no bound stores a body of up to one mebibyte, and forwards a
/// longer one unstored.
#[tokio::test]
async fn a_cache_stores_up_to_one_mebibyte_unless_told_otherwise() {
    for (path, length, kept) in [
        ("/sized/at", MEBIBYTE, true),
        ("/sized/past", MEBIBYTE + 1, false),
    ] {
        let store = Stored::default();
        let service = Router::<()>::new()
            .mount(kynos::routes![at_the_default, past_the_default])
            .intercept(Cache::new(store.clone()))
            .build(())
            .expect("a describable router");

        let reply = get(&service, path).call().await;

        assert_eq!(reply.body.len(), length);
        assert_eq!(!is_empty(&store), kept, "{length} octets");
    }
}

/// A representation whose read fails part-way is neither stored nor forwarded
/// as complete.
mod failing {
    use std::{io, time::Duration};

    use bytes::Bytes;
    use http_body_util::BodyExt;
    use kynos::{
        Router,
        http::{Request, StatusCode, body::Body, header, media::OctetStream},
        middleware::{cache::Cache, limits::body_timeout::BodyTimeout},
        response::range::{
            served::{Conditions, Delivery, Served},
            source::{ByteSource, SPAN},
        },
        router::service::Service,
    };

    use super::{Stored, is_empty};

    /// The length the source states, past the one span it can read.
    const LENGTH: u64 = 3 * SPAN;

    /// An object store that fails partway through the object.
    struct Flaky;

    impl ByteSource for Flaky {
        type Error = io::Error;

        fn complete_length(&self) -> impl Future<Output = Result<u64, Self::Error>> {
            std::future::ready(Ok(LENGTH))
        }

        fn read_span(
            &self,
            first: u64,
            last: u64,
        ) -> impl Future<Output = Result<Bytes, Self::Error>> {
            if first > 0 {
                return std::future::ready(Err(io::Error::other("object store went away")));
            }
            let length = usize::try_from(last - first + 1).expect("a span fits in memory");
            std::future::ready(Ok(Bytes::from(vec![b'a'; length])))
        }
    }

    #[kynos::get("/object")]
    async fn object(conditions: Conditions) -> Delivery<OctetStream> {
        Served::<_, OctetStream>::new(Flaky)
            .cache_control("max-age=60")
            .deliver(&conditions)
            .await
            .expect("the length is known")
    }

    /// The status, the `Content-Length`, and whether reading the body failed.
    async fn fetch(service: &Service<()>) -> (StatusCode, Option<String>, bool) {
        let mut request = Request::new(Body::empty());
        *request.uri_mut() = "/object".parse().expect("a usable request target");
        let response = service.call(request).await;
        let length = response
            .headers()
            .get(header::CONTENT_LENGTH)
            .map(|value| value.to_str().expect("a printable field").to_owned());
        (
            response.status(),
            length,
            response.into_body().collect().await.is_err(),
        )
    }

    /// RFC 9111 section 3.3: a cache must not send an incomplete response as a
    /// complete one. The read fails for the client exactly as it does uncached.
    #[tokio::test]
    async fn a_representation_that_fails_part_way_fails_for_the_client_and_is_not_stored() {
        let store = Stored::default();
        let uncached = Router::<()>::new()
            .mount(kynos::routes![object])
            .build(())
            .expect("a describable router");
        let cached = Router::<()>::new()
            .mount(kynos::routes![object])
            .intercept(Cache::new(store.clone()).namespace("test"))
            .build(())
            .expect("a describable router");

        let direct = fetch(&uncached).await;
        let through = fetch(&cached).await;

        assert!(direct.2, "the uncached read succeeded");
        assert_eq!(through, direct);
        assert!(
            is_empty(&store),
            "a representation that failed part-way was stored"
        );
    }

    /// An object store that stops answering after the first span.
    struct Stalled;

    impl ByteSource for Stalled {
        type Error = io::Error;

        fn complete_length(&self) -> impl Future<Output = Result<u64, Self::Error>> {
            std::future::ready(Ok(LENGTH))
        }

        async fn read_span(&self, first: u64, last: u64) -> Result<Bytes, Self::Error> {
            if first > 0 {
                std::future::pending::<()>().await;
            }
            let length = usize::try_from(last - first + 1).expect("a span fits in memory");
            Ok(Bytes::from(vec![b'a'; length]))
        }
    }

    #[kynos::get("/stalled")]
    async fn stalled(conditions: Conditions) -> Delivery<OctetStream> {
        Served::<_, OctetStream>::new(Stalled)
            .cache_control("max-age=60")
            .deliver(&conditions)
            .await
            .expect("the length is known")
    }

    /// `BodyTimeout` beneath `Cache` bounds the read `Cache` buffers, and the
    /// body it ends reaches the client failing, not as a complete response.
    #[tokio::test]
    async fn a_body_timeout_beneath_the_cache_fails_a_stalled_read_for_the_client() {
        let store = Stored::default();
        let service = Router::<()>::new()
            .mount(kynos::routes![stalled])
            .intercept(Cache::new(store.clone()).namespace("test"))
            .intercept(BodyTimeout::idle(Duration::from_millis(100)))
            .build(())
            .expect("a describable router");

        let mut request = Request::new(Body::empty());
        *request.uri_mut() = "/stalled".parse().expect("a usable request target");
        let read = tokio::time::timeout(Duration::from_secs(10), async {
            service.call(request).await.into_body().collect().await
        })
        .await
        .expect("the timer beneath the cache bounded the buffered read");

        let failure = read
            .expect_err("a stalled read reached the client as a complete body")
            .to_string();
        assert!(failure.contains("did not finish"), "{failure}");
        assert!(
            is_empty(&store),
            "a representation the timer ended was stored"
        );
    }
}

/// A stream states no length, so it is never buffered to be stored.
mod streamed {
    use std::{
        convert::Infallible,
        pin::Pin,
        task::{Context, Poll},
    };

    use bytes::Bytes;
    use kynos::{
        Router,
        http::{StatusCode, media::OctetStream},
        middleware::cache::Cache,
        response::{headers::WithHeaders, stream::binary::BinaryStream},
    };

    use super::{CacheControl, Stored, get, is_empty};

    /// Hand-written rather than from a stream crate, which the tests do not
    /// depend on.
    struct Chunks(std::vec::IntoIter<Bytes>);

    impl futures_core::Stream for Chunks {
        type Item = Result<Bytes, Infallible>;

        fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            Poll::Ready(self.get_mut().0.next().map(Ok))
        }
    }

    fn chunk() -> Bytes {
        Bytes::from(b"a streamed row\n".repeat(8))
    }

    /// Cacheable by its headers, and a stream.
    #[kynos::get("/feed")]
    async fn feed() -> WithHeaders<BinaryStream<Chunks, OctetStream>, CacheControl> {
        WithHeaders::new(
            BinaryStream::new(Chunks(vec![chunk(), chunk()].into_iter())),
            CacheControl,
        )
    }

    #[tokio::test]
    async fn a_streamed_response_reaches_the_client_whole() {
        let store = Stored::default();
        let service = Router::<()>::new()
            .mount(kynos::routes![feed])
            .intercept(Cache::new(store.clone()).namespace("test"))
            .build(())
            .expect("a describable router");

        let reply = get(&service, "/feed").call().await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, [chunk(), chunk()].concat());
        assert!(is_empty(&store), "a stream was stored");
    }
}

// --- Conditional over a cache --------------------------------------------

/// The arrangement worth having: a hit turned into a 304.
///
/// `Conditional` outside `Cache`, so the body it discards is the cached one
/// rather than the handler's. The hit has to be real for that to be what is
/// asserted: over a route the store never keeps, the handler runs again and
/// `Conditional` alone answers identically, so the arrangement is untested and
/// the name is a claim about nothing. `/reports` states a lifetime and the
/// cache derives the validator, which is what makes the second request a hit
/// carrying a tag.
#[tokio::test]
async fn a_conditional_over_a_cache_answers_a_hit_with_no_body() {
    let service = Router::<()>::new()
        .mount(kynos::routes![reports])
        .intercept(Conditional::new())
        .intercept(
            Cache::new(Stored::default())
                .namespace("test")
                .deriving_etags(),
        )
        .build(())
        .expect("a describable router");

    let first = get(&service, "/reports").call().await;
    let etag = first.field(header::ETAG.as_str()).expect("a derived tag");
    let before = CALLS.load(Ordering::SeqCst);

    let second = get(&service, "/reports")
        .header("if-none-match", &etag)
        .call()
        .await;

    assert_eq!(second.status, StatusCode::NOT_MODIFIED);
    assert!(second.body.is_empty());
    assert_eq!(
        calls_during(before),
        0,
        "the handler ran, so the body the 304 discarded was not the cached one"
    );
}

/// The two compose, which is the property their `Adds` sets were chosen for.
#[test]
fn a_cache_and_a_conditional_declare_disjoint_fields() {
    let document = Router::<()>::new()
        .mount(kynos::routes![tagged])
        .intercept(Conditional::new())
        .intercept(Cache::new(Stored::default()))
        .openapi()
        .expect("a describable router");

    let operation = document.paths.items["/tagged"].get.as_ref().expect("a GET");

    let mut statuses: Vec<&str> = operation
        .responses
        .responses
        .keys()
        .map(String::as_str)
        .collect();
    statuses.sort_unstable();

    assert_eq!(statuses, ["200", "304"]);
    // The handler's own tag on the 200, the tag the 304 replays, and nothing
    // from either interceptor: `Age` is declared but not described.
    assert_eq!(described_fields(&document, "/tagged", "200"), ["etag"]);
    assert_eq!(described_fields(&document, "/tagged", "304"), ["etag"]);
}

// --- Security headers around a cache ---------------------------------------

/// `SecurityHeaders` outside `Conditional` and `Cache`: the cache reads the
/// handler's own `max-age` and stores, while every response, the hit and the
/// 304 included, says `no-store` to the client.
#[tokio::test]
async fn security_headers_over_a_cache_leave_it_storing_and_cover_every_answer() {
    let service = Router::<()>::new()
        .mount(kynos::routes![reports])
        .intercept(SecurityHeaders::new())
        .intercept(Conditional::new())
        .intercept(
            Cache::new(Stored::default())
                .namespace("test")
                .deriving_etags(),
        )
        .build(())
        .expect("a describable router");
    let before = CALLS.load(Ordering::SeqCst);

    let miss = get(&service, "/reports").call().await;
    let hit = get(&service, "/reports").call().await;
    let etag = hit.field(header::ETAG.as_str()).expect("a derived tag");
    let not_modified = get(&service, "/reports")
        .header("if-none-match", &etag)
        .call()
        .await;

    assert_eq!(
        calls_during(before),
        1,
        "the cache stored nothing, so it read the interceptor's `no-store` rather than the handler's lifetime"
    );
    assert_eq!(not_modified.status, StatusCode::NOT_MODIFIED);

    for (answer, response) in [("miss", &miss), ("hit", &hit), ("304", &not_modified)] {
        assert_eq!(
            response.field("cache-control").as_deref(),
            Some("no-store"),
            "{answer}"
        );
        assert_eq!(
            response.field("x-content-type-options").as_deref(),
            Some("nosniff"),
            "{answer}"
        );
        assert_eq!(
            response.field("referrer-policy").as_deref(),
            Some("no-referrer"),
            "{answer}"
        );
    }
}

/// The other way round, the cache reads `no-store` and RFC 9111 section 3
/// forbids storing: correct, and the reason the order above is the one
/// `docs/middleware.md` gives.
#[tokio::test]
async fn security_headers_inside_a_cache_leave_it_nothing_to_store() {
    let service = Router::<()>::new()
        .mount(kynos::routes![reports])
        .intercept(Cache::new(Stored::default()).namespace("test"))
        .intercept(SecurityHeaders::new())
        .build(())
        .expect("a describable router");
    let before = CALLS.load(Ordering::SeqCst);

    for _ in 0..2 {
        let response = get(&service, "/reports").call().await;
        assert_eq!(response.field("cache-control").as_deref(), Some("no-store"));
    }

    assert_eq!(
        calls_during(before),
        2,
        "a response saying `no-store` was stored"
    );
}

// --- What separates two entries ------------------------------------------

/// A key carries the namespace, so two caches over one store keep apart: a
/// deploy bumping it never reads what the old binary stored.
#[tokio::test]
async fn a_namespace_separates_entries_in_one_store() {
    let store = Stored::default();
    let under = |namespace| {
        Router::<()>::new()
            .mount(kynos::routes![numbered])
            .intercept(Cache::new(store.clone()).namespace(namespace))
            .build(())
            .expect("a describable router")
    };
    let (old, new) = (under("v1"), under("v2"));
    let before = CALLS.load(Ordering::SeqCst);

    let stored = get(&old, "/numbered").call().await;
    let other = get(&new, "/numbered").call().await;
    let hit = get(&old, "/numbered").call().await;

    assert_eq!(
        calls_during(before),
        2,
        "one namespace read the other's entry"
    );
    assert_ne!(other.json()["id"], stored.json()["id"]);
    assert_eq!(hit.json()["id"], stored.json()["id"]);
}

/// A key carries the query, so one operation's targets differing only in it
/// are two entries, and the same query again is a hit on its own.
#[tokio::test]
async fn a_query_separates_entries_for_one_operation() {
    let service = cached(Stored::default());
    let before = CALLS.load(Ordering::SeqCst);

    let first = get(&service, "/numbered?page=1").call().await;
    let second = get(&service, "/numbered?page=2").call().await;
    let first_again = get(&service, "/numbered?page=1").call().await;
    let bare = get(&service, "/numbered").call().await;

    assert_eq!(calls_during(before), 3, "two queries shared one entry");
    assert_ne!(second.json()["id"], first.json()["id"]);
    assert_eq!(first_again.json()["id"], first.json()["id"]);
    assert_ne!(bare.json()["id"], first.json()["id"]);
}

// --- A cache and `Cors` ---------------------------------------------------

/// A response carrying CORS fields its handler set, with no `Vary: origin`.
#[kynos::get("/shared-widely")]
async fn shared_widely() -> WithHeaders<Json<Report>, OneOrigin> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    WithHeaders::new(Json(Report { id: 12 }), OneOrigin)
}

/// What `shared_widely` adds: a lifetime, and one origin's permission varying
/// on nothing.
#[derive(Clone, Copy, Debug)]
struct OneOrigin;

impl kynos::extract::params::header::HeaderParams for OneOrigin {
    const NAMES: &'static [&'static str] = &["cache-control", "access-control-allow-origin"];
    const DESCRIBED: bool = false;
}

impl kynos::extract::params::header::EncodeHeaders for OneOrigin {
    fn encode(&self) -> Result<Fields, UnencodableHeader> {
        Ok(vec![
            (
                header::CACHE_CONTROL,
                kynos::http::HeaderValue::from_static("max-age=60"),
            ),
            (
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                kynos::http::HeaderValue::from_static("https://a.example.com"),
            ),
        ])
    }
}

/// Mounted outside `Cors`, as `docs/middleware.md` arranges them, the cache
/// keeps one entry per origin: `Cors` varies on `origin`, so each origin is
/// served its own `Access-Control-Allow-Origin`, and a repeat from either is a
/// hit on its own entry.
#[tokio::test]
async fn a_cache_outside_cors_serves_each_origin_its_own_answer() {
    use kynos::middleware::cors::Cors;

    let service = Router::<()>::new()
        .mount(kynos::routes![numbered])
        .intercept(Cache::new(Stored::default()).namespace("test"))
        .intercept(Cors::new().allow_origins(["https://a.example.com", "https://b.example.com"]))
        .build(())
        .expect("a describable router");
    let before = CALLS.load(Ordering::SeqCst);
    let from = |origin| get(&service, "/numbered").header("origin", origin).call();

    for origin in ["https://a.example.com", "https://b.example.com"] {
        let miss = from(origin).await;
        let hit = from(origin).await;

        for answer in [&miss, &hit] {
            assert_eq!(
                answer.field("access-control-allow-origin").as_deref(),
                Some(origin)
            );
        }
        assert_eq!(hit.json()["id"], miss.json()["id"], "{origin}");
    }
    assert_eq!(
        calls_during(before),
        2,
        "one origin was served the other's entry"
    );
}

/// A response carrying CORS fields that does not vary on `origin` is never
/// stored, so it can hand no origin's permission to another.
#[tokio::test]
async fn a_cors_response_not_varying_on_origin_is_never_stored() {
    let store = Stored::default();
    let service = Router::<()>::new()
        .mount(kynos::routes![shared_widely])
        .intercept(Cache::new(store.clone()).namespace("test"))
        .build(())
        .expect("a describable router");
    let before = CALLS.load(Ordering::SeqCst);

    for _ in 0..2 {
        let reply = get(&service, "/shared-widely").call().await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field("access-control-allow-origin").as_deref(),
            Some("https://a.example.com")
        );
    }

    assert_eq!(calls_during(before), 2);
    assert!(
        is_empty(&store),
        "a CORS response varying on nothing was stored"
    );
}
