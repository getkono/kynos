use http_body_util::BodyExt;

use std::{
    io,
    panic::{self, AssertUnwindSafe},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};

use super::{Body, Bytes, Delivery, Frame, HttpBody};

/// A recorder for the one report a watched body makes.
///
/// A `Mutex<Vec<_>>` rather than a single slot, so that a second report --
/// the failure the once-only rule exists to stop -- is visible as a second
/// entry rather than overwriting the first.
#[derive(Clone, Default)]
struct Reports(Arc<Mutex<Vec<Delivery>>>);

impl Reports {
    /// Watches `body`, recording how it ends.
    fn watching(&self, body: Body) -> Body {
        let reports = Arc::clone(&self.0);
        body.watching(move |delivery| {
            reports
                .lock()
                .expect("an unpoisoned recorder")
                .push(delivery);
        })
    }

    /// What was reported, in order.
    fn taken(&self) -> Vec<Delivery> {
        self.0.lock().expect("an unpoisoned recorder").clone()
    }
}

/// Reads a body to the bytes it carries, driving `poll_frame` to its end.
async fn drain(body: Body) -> Bytes {
    body.collect()
        .await
        .expect("a body built from bytes cannot fail")
        .to_bytes()
}

#[tokio::test]
async fn an_empty_body_carries_no_bytes() {
    assert!(drain(Body::empty()).await.is_empty());
}

#[tokio::test]
async fn a_body_carries_exactly_the_bytes_it_was_given() {
    let bytes = Bytes::from_static(br#"{"id":1}"#);
    assert_eq!(drain(Body::from_bytes(bytes.clone())).await, bytes);
}

/// Every `From` conversion, each holding exactly the octets it was given.
#[tokio::test]
async fn each_conversion_carries_exactly_its_bytes() {
    let expected = Bytes::from_static(b"caf\xc3\xa9");
    let converted = [
        ("Bytes", Body::from(expected.clone())),
        ("Vec<u8>", Body::from(expected.to_vec())),
        ("String", Body::from(String::from("café"))),
        ("&'static str", Body::from("café")),
    ];

    for (source, body) in converted {
        assert_eq!(drain(body).await, expected, "a body from {source}");
    }
}

#[tokio::test]
async fn the_default_body_is_the_empty_one() {
    assert!(drain(Body::default()).await.is_empty());
}

/// Both answers come from a lock rather than from the erased body directly,
/// so they are worth asking before anything has read a frame -- which is
/// when a `Content-Length` is decided.
#[test]
fn an_empty_body_states_its_end_and_its_length() {
    let body = Body::empty();

    assert!(body.is_end_stream());
    assert_eq!(body.size_hint().exact(), Some(0));
}

#[test]
fn a_body_states_its_length_before_it_is_read() {
    let body = Body::from_bytes(Bytes::from_static(b"1234"));

    assert!(!body.is_end_stream());
    assert_eq!(body.size_hint().exact(), Some(4));
}

/// Watching must not change what a body is: a wrapper that lost the exact
/// length would silently switch every watched response to chunked framing.
#[test]
fn a_watched_body_states_the_length_the_body_beneath_it_states() {
    let reports = Reports::default();
    let body = reports.watching(Body::from_bytes(Bytes::from_static(b"1234")));

    assert_eq!(body.size_hint().exact(), Some(4));
    assert!(!body.is_end_stream());
}

#[tokio::test]
async fn a_watched_body_read_to_its_end_reports_delivery_once() {
    let reports = Reports::default();
    let body = reports.watching(Body::from_bytes(Bytes::from_static(b"1234")));

    assert_eq!(drain(body).await, Bytes::from_static(b"1234"));
    assert_eq!(reports.taken(), vec![Delivery::Complete { bytes: 4 }]);
}

/// The signal this exists for. The bytes were there and nothing read them,
/// which from the peer's side is a response that never arrived.
#[tokio::test]
async fn a_watched_body_dropped_before_its_end_reports_an_interruption() {
    let reports = Reports::default();

    drop(reports.watching(Body::from_bytes(Bytes::from_static(b"1234"))));

    assert_eq!(reports.taken(), vec![Delivery::Interrupted]);
}

/// The pass control for the case above, differing in exactly one property:
/// there was nothing to deliver. An empty response is the ordinary one, and
/// reporting every 204 as an interruption would make the signal useless.
#[tokio::test]
async fn a_watched_empty_body_reports_delivery_even_unpolled() {
    let reports = Reports::default();

    drop(reports.watching(Body::empty()));

    assert_eq!(reports.taken(), vec![Delivery::Complete { bytes: 0 }]);
}

/// Once, not twice. The drop runs after the read that already reported, and
/// a duplicate would double-count every completed response.
#[tokio::test]
async fn a_watched_body_reports_once_across_both_of_its_ends() {
    let reports = Reports::default();
    let body = reports.watching(Body::from_bytes(Bytes::from_static(b"1234")));

    let _ = drain(body).await;

    assert_eq!(
        reports.taken(),
        vec![Delivery::Complete { bytes: 4 }],
        "the drop reported a second time over the read that had already reported"
    );
}

/// Watching must not hide an end either: a driver that consults
/// `is_end_stream` first never polls a body that states it, so a wrapper
/// answering `false` would cost every empty response an extra poll.
#[test]
fn a_watched_empty_body_states_its_end() {
    let reports = Reports::default();

    assert!(reports.watching(Body::empty()).is_end_stream());
}

/// A body that declares its end on the frame carrying the last of it is
/// delivered on that frame, before anything polls again or drops it: a driver
/// that reads the declaration stops there, and the report must not wait for a
/// poll that never comes.
#[tokio::test]
async fn a_watched_body_reports_delivery_on_the_frame_that_ends_it() {
    let reports = Reports::default();
    let mut body = reports.watching(Body::from_bytes(Bytes::from_static(b"1234")));

    let frame = body
        .frame()
        .await
        .expect("one frame")
        .expect("a body built from bytes cannot fail");

    assert_eq!(frame.into_data().ok(), Some(Bytes::from_static(b"1234")));
    assert_eq!(reports.taken(), vec![Delivery::Complete { bytes: 4 }]);
    drop(body);
}

/// A body of several frames is counted across all of them, and a trailers
/// frame adds nothing: the count is the content the peer receives, which is
/// what a bytes-sent metric is compared against.
#[tokio::test]
async fn a_watched_body_counts_the_data_of_every_frame_and_no_trailers() {
    let mut trailers = crate::http::HeaderMap::new();
    trailers.insert("checksum", crate::http::HeaderValue::from_static("abc"));
    let frames = Frames(
        [
            Frame::data(Bytes::from_static(b"12")),
            Frame::data(Bytes::from_static(b"345")),
            Frame::trailers(trailers),
        ]
        .into(),
    );
    let reports = Reports::default();
    let body = reports.watching(Body::from_body(frames));

    assert_eq!(drain(body).await, Bytes::from_static(b"12345"));
    assert_eq!(reports.taken(), vec![Delivery::Complete { bytes: 5 }]);
}

/// A body yielding the frames it was given, in order.
struct Frames(std::collections::VecDeque<Frame<Bytes>>);

impl HttpBody for Frames {
    type Data = Bytes;
    type Error = super::BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        Poll::Ready(self.get_mut().0.pop_front().map(Ok))
    }
}

/// A body that logs its own release, so the report can be ordered against it.
struct Releasing(Arc<Mutex<Vec<&'static str>>>);

impl HttpBody for Releasing {
    type Data = Bytes;
    type Error = super::BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        Poll::Pending
    }
}

impl Drop for Releasing {
    fn drop(&mut self) {
        self.0.lock().expect("an unpoisoned log").push("released");
    }
}

/// An observer told of a departure may already count the handler's stream as
/// gone: reporting first leaves a window in which another thread sees the
/// report while the stream it reports on is still alive.
#[test]
fn a_dropped_watched_body_releases_what_it_wraps_before_reporting() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let reported = Arc::clone(&log);
    let body = Body::from_body(Releasing(Arc::clone(&log))).watching(move |delivery| {
        assert_eq!(delivery, Delivery::Interrupted);
        reported.lock().expect("an unpoisoned log").push("reported");
    });

    drop(body);

    assert_eq!(
        *log.lock().expect("an unpoisoned log"),
        vec!["released", "reported"]
    );
}

/// A body whose release panics.
struct PanickingOnRelease;

impl HttpBody for PanickingOnRelease {
    type Data = Bytes;
    type Error = super::BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        Poll::Pending
    }
}

impl Drop for PanickingOnRelease {
    fn drop(&mut self) {
        panic!("the wrapped body's release panicked");
    }
}

/// Releasing first must not cost the report its "never zero times": a wrapped
/// body whose `Drop` panics still leaves the departure reported, once.
#[test]
fn a_watched_body_whose_release_panics_still_reports_once() {
    let reports = Reports::default();
    let body = reports.watching(Body::from_body(PanickingOnRelease));

    let released = panic::catch_unwind(AssertUnwindSafe(|| drop(body)));

    assert!(released.is_err(), "the wrapped body's panic propagates");
    assert_eq!(reports.taken(), vec![Delivery::Interrupted]);
}

/// A body handed on because its read failed was not delivered, and must not
/// say it was: one that fails having yielded nothing never states its end,
/// even once its error is out.
#[tokio::test]
async fn a_watched_failed_body_reports_an_interruption() {
    let reports = Reports::default();
    let body = reports.watching(Body::failed_after(Bytes::new(), "upstream went away"));

    assert!(body.collect().await.is_err());
    assert_eq!(reports.taken(), vec![Delivery::Interrupted]);
}

/// Each chunk is a frame of its own, in order, which is what lets a fuzz target
/// choose where a transport splits a body; its bytes alone would not show it.
#[tokio::test]
async fn a_body_of_chunks_yields_each_as_one_frame_in_order() {
    let chunks = [Bytes::from_static(b"ab"), Bytes::from_static(b"c")];
    let mut body = Body::from_chunks(chunks.to_vec());

    for chunk in chunks {
        let frame = body.frame().await.expect("a frame").expect("no failure");
        assert_eq!(frame.into_data().ok(), Some(chunk));
    }
    assert!(body.frame().await.is_none());
}

/// A body that failed was not delivered, however far it was read: a request
/// that failed part-way and is echoed back as a response must not report the
/// response as complete, or `Observer::on_disconnect` never fires for it.
#[tokio::test]
async fn a_watched_body_that_failed_part_way_reports_an_interruption() {
    let reports = Reports::default();
    let error = io::Error::new(io::ErrorKind::ConnectionReset, "peer went away");
    let mut body = reports.watching(Body::failed_after(Bytes::from_static(b"1234"), error));

    let arrived = body.frame().await.expect("the bytes that arrived");
    assert_eq!(
        arrived.expect("a data frame").into_data().ok(),
        Some(Bytes::from_static(b"1234"))
    );
    assert!(
        body.frame().await.expect("the failure").is_err(),
        "the failure after the bytes that arrived"
    );
    drop(body);

    assert_eq!(reports.taken(), vec![Delivery::Interrupted]);
}
