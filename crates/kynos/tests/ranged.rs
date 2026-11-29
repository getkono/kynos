//! Ranged delivery over a source that is not a filesystem.
//!
//! One reason: the whole point of `ByteSource` is that the octets need not be
//! on disk, and nothing else in the suite drives a representation that is not.
//! The fake here is the shape an application's test double takes — an object
//! store, a decrypting reader, a fixture in memory — and it records the widest
//! span it was asked for, because *what is read* is the property the
//! abstraction exists to guarantee.

#![cfg(all(feature = "macros", feature = "json"))]

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, UNIX_EPOCH},
};

use bytes::Bytes;
use kynos::{
    Router,
    http::etag::ETag,
    http::media::MediaType,
    http::{Method, StatusCode},
    response::range::{
        served::{Conditions, Delivery, Served},
        source::ByteSource,
    },
};

/// The media type the recording is sent as, at the type level so the emitted
/// description can name it without a value to look at.
struct Mpeg;

impl MediaType for Mpeg {
    const MEDIA_TYPE: &'static str = "audio/mpeg";
}

#[path = "support/mod.rs"]
mod support;

use support::{get, send};

/// The representation every test here serves.
const RECORDING: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// 1994-11-06 08:49:37 GMT, which is section 5.6.7's own example date.
const MODIFIED: u64 = 784_111_777;
const MODIFIED_AS_SENT: &str = "Sun, 06 Nov 1994 08:49:37 GMT";

/// A source with no filesystem under it.
#[derive(Clone)]
struct Catalogue {
    octets: Bytes,
    widest: Arc<AtomicU64>,
}

impl Catalogue {
    fn new() -> Self {
        Self {
            octets: Bytes::from_static(RECORDING),
            widest: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl ByteSource for Catalogue {
    type Error = std::convert::Infallible;

    fn complete_length(&self) -> impl Future<Output = Result<u64, Self::Error>> {
        std::future::ready(Ok(self.octets.len() as u64))
    }

    fn read_span(&self, first: u64, last: u64) -> impl Future<Output = Result<Bytes, Self::Error>> {
        self.widest.fetch_max(last - first + 1, Ordering::Relaxed);
        let first = usize::try_from(first).unwrap_or(usize::MAX);
        let end = usize::try_from(last + 1)
            .unwrap_or(usize::MAX)
            .min(self.octets.len());
        std::future::ready(Ok(self.octets.slice(first..end)))
    }
}

/// A source that answers every span with two octets past the one it was asked
/// for, as one reading whole blocks might.
struct Overreaching;

impl ByteSource for Overreaching {
    type Error = std::convert::Infallible;

    fn complete_length(&self) -> impl Future<Output = Result<u64, Self::Error>> {
        std::future::ready(Ok(RECORDING.len() as u64))
    }

    fn read_span(&self, first: u64, last: u64) -> impl Future<Output = Result<Bytes, Self::Error>> {
        let first = usize::try_from(first).expect("a small offset");
        let last = usize::try_from(last).expect("a small offset");
        let mut span = RECORDING[first..=last].to_vec();
        span.extend_from_slice(b"!!");
        std::future::ready(Ok(Bytes::from(span)))
    }
}

/// Serves the recording from a source that reads past the span.
#[kynos::get("/recordings/overreaching")]
async fn overreaching(conditions: Conditions) -> Delivery<Mpeg> {
    Served::<_, Mpeg>::new(Overreaching)
        .deliver(&conditions)
        .await
        .expect("this source cannot fail")
}

/// Serves the recording, conditionally and rangeably.
#[kynos::get("/recordings/current")]
async fn recording(conditions: Conditions) -> Delivery<Mpeg> {
    Served::<_, Mpeg>::new(Catalogue::new())
        .etag(ETag::strong("r3"))
        .last_modified(UNIX_EPOCH + Duration::from_secs(MODIFIED))
        .cache_control("public, max-age=3600")
        .attachment("recording.mp3")
        .deliver(&conditions)
        .await
        .expect("this source cannot fail")
}

/// The same representation, answered to a HEAD.
///
/// Declared rather than left to the router, which would answer a HEAD here from
/// the GET operation anyway: a declared `head` wins, and this one proves
/// `Served` answers both -- section 9.3.2 says a HEAD is "identical to GET
/// except that the server MUST NOT send content", and the fields below are the
/// same ones the GET sends.
#[kynos::head("/recordings/current")]
async fn recording_head(conditions: Conditions) -> Delivery<Mpeg> {
    Served::<_, Mpeg>::new(Catalogue::new())
        .etag(ETag::strong("r3"))
        .last_modified(UNIX_EPOCH + Duration::from_secs(MODIFIED))
        .cache_control("public, max-age=3600")
        .attachment("recording.mp3")
        .deliver(&conditions)
        .await
        .expect("this source cannot fail")
}

/// The same octets with no validator at all, so a condition has nothing to
/// compare against.
#[kynos::get("/recordings/untagged")]
async fn untagged(conditions: Conditions) -> Delivery<Mpeg> {
    Served::<_, Mpeg>::new(Catalogue::new())
        .deliver(&conditions)
        .await
        .expect("this source cannot fail")
}

fn service() -> kynos::router::service::Service<()> {
    Router::<()>::new()
        .mount(kynos::routes![
            recording,
            recording_head,
            untagged,
            overreaching
        ])
        .build(())
        .expect("a describable router")
}

// --- The statuses the contract names --------------------------------------

/// 200, with everything a representation owes.
#[tokio::test]
async fn the_whole_representation_carries_what_it_owes() {
    let reply = get(&service(), "/recordings/current").call().await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, RECORDING);
    assert_eq!(reply.field("accept-ranges").as_deref(), Some("bytes"));
    assert_eq!(reply.field("content-type").as_deref(), Some("audio/mpeg"));
    assert_eq!(reply.field("etag").as_deref(), Some("\"r3\""));
    assert_eq!(
        reply.field("last-modified").as_deref(),
        Some(MODIFIED_AS_SENT)
    );
    assert_eq!(
        reply.field("content-length").as_deref(),
        Some(RECORDING.len().to_string().as_str())
    );
    assert_eq!(
        reply.field("cache-control").as_deref(),
        Some("public, max-age=3600")
    );
    assert_eq!(
        reply.field("content-disposition").as_deref(),
        Some("attachment; filename=\"recording.mp3\"")
    );
}

/// 206, with the part and the field naming it.
#[tokio::test]
async fn a_range_is_answered_with_the_part_it_named() {
    let reply = get(&service(), "/recordings/current")
        .header("range", "bytes=10-19")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.body, &RECORDING[10..=19]);
    assert_eq!(
        reply.field("content-range").as_deref(),
        Some("bytes 10-19/36")
    );
    assert_eq!(reply.field("content-length").as_deref(), Some("10"));
    // Section 15.3.7 asks a 206 for the fields a 200 would have carried.
    assert_eq!(reply.field("etag").as_deref(), Some("\"r3\""));
    assert_eq!(reply.field("content-type").as_deref(), Some("audio/mpeg"));
}

/// A suffix range counts back from the end.
#[tokio::test]
async fn a_suffix_range_counts_from_the_end() {
    let reply = get(&service(), "/recordings/current")
        .header("range", "bytes=-6")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.body, &RECORDING[30..]);
    assert_eq!(
        reply.field("content-range").as_deref(),
        Some("bytes 30-35/36")
    );
}

/// A source answering past the span it was asked for is cut back to it.
///
/// Section 14.4: a 206's content is exactly the octets its `Content-Range`
/// names, and the `Content-Length` is already sent before anything is read.
#[tokio::test]
async fn a_read_past_the_span_is_cut_to_the_span() {
    let reply = get(&service(), "/recordings/overreaching")
        .header("range", "bytes=10-19")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        reply.field("content-range").as_deref(),
        Some("bytes 10-19/36")
    );
    assert_eq!(reply.field("content-length").as_deref(), Some("10"));
    assert_eq!(reply.body, &RECORDING[10..=19]);
}

/// 416, stating the complete length rather than a part.
#[tokio::test]
async fn a_range_past_the_end_is_not_satisfiable() {
    let reply = get(&service(), "/recordings/current")
        .header("range", "bytes=900-999")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(reply.field("content-range").as_deref(), Some("bytes */36"));
}

/// An unusable `Range` is ignored rather than refused.
///
/// Section 14.2 lists the reasons, and every one of them answers with the whole
/// representation. A 400 for any of them would refuse a request the
/// specification says to serve.
#[tokio::test]
async fn an_unusable_range_field_is_ignored() {
    for value in ["items=0-1", "bytes=", "nonsense"] {
        let reply = get(&service(), "/recordings/current")
            .header("range", value)
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK, "{value:?}");
        assert_eq!(reply.body, RECORDING, "{value:?}");
    }
}

// --- The conditions -------------------------------------------------------

/// 304 from a matching entity tag.
#[tokio::test]
async fn a_current_copy_is_answered_with_304() {
    let reply = get(&service(), "/recordings/current")
        .header("if-none-match", "\"r3\"")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::NOT_MODIFIED);
    assert!(reply.body.is_empty());
    assert_eq!(reply.field("etag").as_deref(), Some("\"r3\""));
    // Section 14.3: a 304 carries no representation, so it advertises no range
    // of one.
    assert_eq!(reply.field("accept-ranges"), None);
    // Section 15.4.5: `Cache-Control` is owed wherever the 200 would carry
    // it, and no other metadata is, so the download's name stays behind.
    assert_eq!(
        reply.field("cache-control").as_deref(),
        Some("public, max-age=3600")
    );
    assert_eq!(reply.field("content-disposition"), None);
}

/// 304 from a date, where there is no tag to prefer.
#[tokio::test]
async fn a_date_that_is_current_is_answered_with_304() {
    let reply = get(&service(), "/recordings/current")
        .header("if-modified-since", MODIFIED_AS_SENT)
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::NOT_MODIFIED);

    // A date before the last change is not current.
    let older = get(&service(), "/recordings/current")
        .header("if-modified-since", "Sat, 05 Nov 1994 08:49:37 GMT")
        .call()
        .await;
    assert_eq!(older.status, StatusCode::OK);
}

/// The tag outranks the date, which section 13.1.3 requires in as many words.
///
/// A request carrying both a stale tag and a current date is served, not
/// answered 304 — "a recipient MUST ignore If-Modified-Since if the request
/// contains an If-None-Match header field".
#[tokio::test]
async fn a_tag_is_preferred_over_a_date() {
    let reply = get(&service(), "/recordings/current")
        .header("if-none-match", "\"stale\"")
        .header("if-modified-since", MODIFIED_AS_SENT)
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, RECORDING);
}

/// A malformed date is no condition at all.
#[tokio::test]
async fn a_malformed_date_is_ignored() {
    let reply = get(&service(), "/recordings/current")
        .header("if-modified-since", "yesterday")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::OK);
}

/// 304 wins over 206, because section 14.2 evaluates the range last.
///
/// The ordering that is easy to get backwards: a `Range` is applied "only if
/// the result in absence of the Range header field would be a 200".
#[tokio::test]
async fn a_condition_that_matches_beats_a_range() {
    let reply = get(&service(), "/recordings/current")
        .header("if-none-match", "\"r3\"")
        .header("range", "bytes=0-3")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::NOT_MODIFIED);
}

/// `If-Range` resumes against the tag that named the representation.
#[tokio::test]
async fn if_range_admits_a_resume_and_refuses_a_stale_one() {
    let resumed = get(&service(), "/recordings/current")
        .header("if-range", "\"r3\"")
        .header("range", "bytes=10-19")
        .call()
        .await;
    assert_eq!(resumed.status, StatusCode::PARTIAL_CONTENT);

    // A tag naming something else gets the whole representation rather than a
    // part the client would splice onto the wrong prefix.
    let stale = get(&service(), "/recordings/current")
        .header("if-range", "\"r2\"")
        .header("range", "bytes=10-19")
        .call()
        .await;
    assert_eq!(stale.status, StatusCode::OK);
    assert_eq!(stale.body, RECORDING);
}

// --- The lost-update preconditions ----------------------------------------

/// 412 for a resume against a representation that has since changed.
///
/// The case a client resuming a download relies on: it holds the first part
/// of `"r2"` and asks for the rest only if the representation is still that
/// one. Section 13.2.2 evaluates `If-Match` first, and a false condition is
/// answered 412 before the `Range` is read — a 206 here would splice the tail
/// of `"r3"` onto the head of `"r2"`.
#[tokio::test]
async fn a_stale_if_match_is_refused_before_the_range_is_read() {
    let reply = get(&service(), "/recordings/current")
        .header("if-match", "\"r2\"")
        .header("range", "bytes=10-")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PRECONDITION_FAILED);
    assert!(reply.body.is_empty());
    assert_eq!(reply.field("content-range"), None);
}

/// The control: the same request naming the current tag is answered with the
/// part.
#[tokio::test]
async fn a_current_if_match_admits_the_range() {
    let reply = get(&service(), "/recordings/current")
        .header("if-match", "\"r2\", \"r3\"")
        .header("range", "bytes=10-19")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.body, &RECORDING[10..=19]);
}

/// `If-Match` takes the strong comparison, so a weak tag naming the current
/// representation still fails.
///
/// Section 13.1.1, and the difference from `If-None-Match`, which takes the
/// weak one and would have matched.
#[tokio::test]
async fn a_weak_if_match_is_refused() {
    let reply = get(&service(), "/recordings/current")
        .header("if-match", "W/\"r3\"")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PRECONDITION_FAILED);
}

/// `If-Match: *` asks only that a representation exist — tagged or not.
#[tokio::test]
async fn if_match_any_holds_for_any_current_representation() {
    for path in ["/recordings/current", "/recordings/untagged"] {
        let reply = get(&service(), path).header("if-match", "*").call().await;

        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert_eq!(reply.body, RECORDING, "{path}");
    }
}

/// A representation with no tag matches no listed tag, so a list fails.
#[tokio::test]
async fn an_untagged_representation_fails_a_listed_if_match() {
    let reply = get(&service(), "/recordings/untagged")
        .header("if-match", "\"r3\"")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PRECONDITION_FAILED);
}

/// Two `If-Match` field lines are one list, so a match on the second holds.
///
/// Section 5.3: a recipient may combine field lines of a list-based field into
/// one value, so reading only the first would refuse a request the client
/// wrote correctly.
#[tokio::test]
async fn if_match_reads_every_field_line() {
    let reply = get(&service(), "/recordings/current")
        .header("if-match", "\"r2\"")
        .header("if-match", "\"r3\"")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::OK);
}

/// 412 outranks 304: section 13.2.2 evaluates `If-Match` before
/// `If-None-Match`.
#[tokio::test]
async fn a_failed_if_match_beats_a_matching_if_none_match() {
    let reply = get(&service(), "/recordings/current")
        .header("if-match", "\"r2\"")
        .header("if-none-match", "\"r3\"")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PRECONDITION_FAILED);
}

/// 412 for a date before the last change, and the part for one at or after
/// it.
///
/// Section 13.1.4 holds the condition true when the last modification is
/// *earlier than or equal to* the date sent, so the boundary itself passes.
#[tokio::test]
async fn if_unmodified_since_refuses_a_representation_changed_since() {
    let older = get(&service(), "/recordings/current")
        .header("if-unmodified-since", "Sat, 05 Nov 1994 08:49:37 GMT")
        .header("range", "bytes=10-19")
        .call()
        .await;
    assert_eq!(older.status, StatusCode::PRECONDITION_FAILED);

    for date in [MODIFIED_AS_SENT, "Mon, 07 Nov 1994 08:49:37 GMT"] {
        let current = get(&service(), "/recordings/current")
            .header("if-unmodified-since", date)
            .header("range", "bytes=10-19")
            .call()
            .await;
        assert_eq!(current.status, StatusCode::PARTIAL_CONTENT, "{date}");
    }
}

/// `If-Match` outranks the date, which section 13.1.4 requires in as many
/// words: *a recipient MUST ignore If-Unmodified-Since if the request contains
/// an If-Match header field*.
#[tokio::test]
async fn if_match_is_preferred_over_if_unmodified_since() {
    let reply = get(&service(), "/recordings/current")
        .header("if-match", "\"r3\"")
        .header("if-unmodified-since", "Sat, 05 Nov 1994 08:49:37 GMT")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::OK);
}

/// An `If-Unmodified-Since` with nothing to evaluate is no condition at all.
///
/// Section 13.1.4 names each: a value that is not an HTTP-date, a value that
/// appears to be a list of dates, and a resource with no modification date.
#[tokio::test]
async fn an_unusable_if_unmodified_since_is_ignored() {
    for (path, value) in [
        ("/recordings/current", "yesterday"),
        (
            "/recordings/current",
            "Sat, 05 Nov 1994 08:49:37 GMT, Sat, 05 Nov 1994 08:49:37 GMT",
        ),
        ("/recordings/untagged", "Sat, 05 Nov 1994 08:49:37 GMT"),
    ] {
        let reply = get(&service(), path)
            .header("if-unmodified-since", value)
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK, "{path} {value:?}");
    }
}

/// Two `If-Unmodified-Since` field lines are a list of dates, which section
/// 13.1.4 says to ignore — even where the first alone would fail.
#[tokio::test]
async fn two_if_unmodified_since_field_lines_are_ignored() {
    let reply = get(&service(), "/recordings/current")
        .header("if-unmodified-since", "Sat, 05 Nov 1994 08:49:37 GMT")
        .header("if-unmodified-since", MODIFIED_AS_SENT)
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::OK);
}

// --- HEAD -----------------------------------------------------------------

/// HEAD answers everything GET would, and sends no content.
///
/// Section 9.3.2, and the reason it matters here: a client discovers a
/// representation's length and resumability with a HEAD before committing to
/// the download.
#[tokio::test]
async fn head_carries_every_field_and_no_body() {
    let reply = send(&service(), Method::HEAD, "/recordings/current")
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.is_empty());
    assert_eq!(reply.field("accept-ranges").as_deref(), Some("bytes"));
    assert_eq!(
        reply.field("content-length").as_deref(),
        Some(RECORDING.len().to_string().as_str())
    );
    assert_eq!(reply.field("etag").as_deref(), Some("\"r3\""));
}

// --- QUERY ----------------------------------------------------------------

/// The same representation, answered to a `QUERY`, which requires the content
/// it reads as every `QUERY` operation must.
#[cfg(feature = "openapi32")]
#[kynos::query("/recordings/current")]
async fn recording_query(
    conditions: Conditions,
    _: kynos::extract::body::text::Text,
) -> Delivery<Mpeg> {
    Served::<_, Mpeg>::new(Catalogue::new())
        .etag(ETag::strong("r3"))
        .last_modified(UNIX_EPOCH + Duration::from_secs(MODIFIED))
        .deliver(&conditions)
        .await
        .expect("this source cannot fail")
}

/// A `QUERY` is sent the whole representation whatever `Range` it carries:
/// RFC 9110 section 14.2 lets a server ignore the field, and Kynos applies it
/// to a `GET` alone, since RFC 10008 section 2.8 finds byte ranges of little
/// value for a query's results. Its conditions are a `GET`'s, though:
/// RFC 10008 section 2.6 and Appendix A.5 answer a current tag or date with
/// 304.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_query_ignores_a_range_and_honours_a_condition() {
    let service = Router::<()>::new()
        .mount(kynos::routes![recording_query])
        .build(())
        .expect("a describable router");
    let query = || Method::from_bytes(b"QUERY").expect("a method token");

    let ranged = send(&service, query(), "/recordings/current")
        .header("content-type", "text/plain")
        .body("current")
        .header("range", "bytes=10-19")
        .call()
        .await;
    assert_eq!(ranged.status, StatusCode::OK);
    assert_eq!(ranged.body, RECORDING);
    assert_eq!(ranged.field("content-range"), None);

    for (name, value) in [
        ("if-none-match", "\"r3\""),
        ("if-modified-since", MODIFIED_AS_SENT),
    ] {
        let current = send(&service, query(), "/recordings/current")
            .header("content-type", "text/plain")
            .body("current")
            .header(name, value)
            .call()
            .await;
        assert_eq!(current.status, StatusCode::NOT_MODIFIED, "{name}");
        assert!(current.body.is_empty(), "{name}");
    }

    // The control: a date before the last change is not current.
    let older = send(&service, query(), "/recordings/current")
        .header("content-type", "text/plain")
        .body("current")
        .header("if-modified-since", "Sat, 05 Nov 1994 08:49:37 GMT")
        .call()
        .await;
    assert_eq!(older.status, StatusCode::OK);
    assert_eq!(older.body, RECORDING);
}

// --- The description ------------------------------------------------------

/// Every field the delivery reads is declared, and every status it can send.
#[test]
fn the_description_names_what_a_delivery_reads_and_sends() {
    let document = Router::<()>::new()
        .mount(kynos::routes![recording])
        .openapi()
        .expect("a describable router");

    let operation = document.paths.items["/recordings/current"]
        .get
        .as_ref()
        .expect("a GET");

    let mut declared: Vec<&str> = operation
        .parameters
        .iter()
        .filter_map(|parameter| parameter.as_item())
        .map(|parameter| parameter.name.as_str())
        .collect();
    declared.sort_unstable();

    assert_eq!(
        declared,
        [
            "If-Match",
            "If-Modified-Since",
            "If-None-Match",
            "If-Range",
            "If-Unmodified-Since",
            "Range"
        ]
    );

    let mut statuses: Vec<&str> = operation
        .responses
        .responses
        .keys()
        .map(String::as_str)
        .collect();
    statuses.sort_unstable();

    assert_eq!(statuses, ["200", "206", "304", "412", "416"]);

    let Some(kynos::openapi::RefOr::Item(unsatisfiable)) = operation.responses.responses.get("416")
    else {
        panic!("an inline 416");
    };
    assert!(unsatisfiable.headers.contains_key("Content-Range"));
}
