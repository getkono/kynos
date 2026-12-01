//! `BodySize` over a request body that fails part-way.
//!
//! In-crate rather than in `tests/limits.rs` because no public surface builds a
//! body that fails: `Body::from_body` is `pub(crate)`, which is the reason
//! `extract/body/json_lines/tests.rs` lives in-crate too, and the reason the
//! failing body is [`middleware::testing`](crate::middleware::testing)'s. It is ungated, so this
//! module runs at baseline features; the one case that reads through a
//! streaming extractor carries that extractor's gate.

use std::time::Duration;

use super::body_size::{BodySize, BodyTooSlow};
use crate::{
    Router,
    http::{StatusCode, header},
    middleware::testing::{interrupted, read, upload},
    openapi::{Method, PathTemplate},
    response::IntoResponse,
    router::{endpoint::builder::EndpointBuilder, service::Service},
};

/// The upload operation, under `BodySize` when `limit` names one.
fn service(limit: Option<u64>) -> Service<()> {
    let endpoint = EndpointBuilder::new(
        Method::Post,
        PathTemplate::parse("/upload").expect("a valid path"),
        upload,
    );
    limited(Router::<()>::new().mount(endpoint), limit)
}

/// `router` built under `BodySize` when `limit` names one.
fn limited(router: Router<()>, limit: Option<u64>) -> Service<()> {
    match limit {
        Some(limit) => router.intercept(BodySize::new(limit)).build(()),
        None => router.build(()),
    }
    .expect("a describable router")
}

/// Mounting a limit must not turn a refused request into an accepted one: the
/// extractor beneath answers exactly as it does with no limit mounted. The
/// upload states no `Content-Length`, which is the branch that buffers.
#[tokio::test]
async fn a_body_that_fails_part_way_is_refused_as_it_is_without_the_limit() {
    let (unlimited, unlimited_body) = read(service(None).call(interrupted(None)).await).await;
    let (limited, limited_body) = read(service(Some(1024)).call(interrupted(None)).await).await;

    assert_eq!(unlimited, StatusCode::BAD_REQUEST);
    assert_eq!(
        limited,
        unlimited,
        "{}",
        String::from_utf8_lossy(&limited_body)
    );
    assert_eq!(limited_body, unlimited_body);
}

/// A refusal built by hand renders as the 408 it is, and closes no connection:
/// it knows no protocol.
#[test]
fn a_deadline_refusal_built_by_hand_is_a_408_that_closes_nothing() {
    let response = BodyTooSlow::<()>::new(Duration::from_secs(5)).into_response();

    assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
    assert!(!response.headers().contains_key(header::CONNECTION));
}

/// A body under a deadline, read past it: what its reader sees, and what the
/// interceptor answers.
mod deadline {
    use std::{
        convert::Infallible,
        pin::Pin,
        sync::{Arc, Mutex},
        task::{Context, Poll},
        time::Duration,
    };

    use bytes::Bytes;
    use http_body::{Body as _, Frame, SizeHint};
    use http_body_util::BodyExt;

    use super::BodySize;
    use crate::{
        Router,
        http::{
            HeaderValue, Method, Request, Response, StatusCode, Version,
            body::{Body, BoxError},
            header,
        },
        middleware::{Continued, Interceptor, Next, testing::upload},
        openapi::PathTemplate,
        router::endpoint::builder::EndpointBuilder,
    };

    /// How long the body has.
    const DEADLINE: Duration = Duration::from_millis(50);

    /// The length the request declares.
    const DECLARED: u64 = 8;

    /// Half of what the request declares, and then nothing, ever.
    struct Stalled {
        sent: bool,
    }

    impl http_body::Body for Stalled {
        type Data = Bytes;
        type Error = BoxError;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
            if self.sent {
                return Poll::Pending;
            }
            self.sent = true;
            Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(b"half")))))
        }

        fn size_hint(&self) -> SizeHint {
            SizeHint::with_exact(if self.sent { DECLARED / 2 } else { DECLARED })
        }
    }

    /// What a reader of a body under a deadline saw of it.
    #[derive(Debug, Default, PartialEq, Eq)]
    struct Seen {
        /// The length left and whether the body had ended, before each read.
        before: Vec<(Option<u64>, bool)>,
        /// What the failed read said.
        failure: Option<String>,
        /// Whether the body had ended once a read failed.
        ended: bool,
        /// Whether a read after the failed one found anything.
        more: bool,
    }

    /// Reads the body until a read fails, recording what it saw.
    struct Reader(Arc<Mutex<Seen>>);

    impl Interceptor<()> for Reader {
        type Reads = ();
        type Adds = ();
        type Short = Infallible;

        async fn intercept(
            &self,
            request: Request,
            (): (),
            (): &(),
            next: Next<'_, ()>,
        ) -> Result<Continued, Infallible> {
            let (parts, mut body) = request.into_parts();
            let mut seen = Seen::default();
            while seen.failure.is_none() {
                seen.before
                    .push((body.size_hint().exact(), body.is_end_stream()));
                let read = body.frame().await.expect("the body never ends by itself");
                seen.failure = read.err().map(|failure| failure.to_string());
            }
            seen.ended = body.is_end_stream();
            seen.more = body.frame().await.is_some();
            *self.0.lock().expect("an unpoisoned record") = seen;

            Ok(next.run(Request::from_parts(parts, Body::empty())).await)
        }
    }

    /// What a `version` request whose body stalls is answered with under
    /// `limit` and the deadline, and what its reader saw.
    async fn stalled(version: Version, limit: u64) -> (Response, Seen) {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let service = Router::<()>::new()
            .mount(EndpointBuilder::new(
                crate::openapi::Method::Post,
                PathTemplate::parse("/upload").expect("a valid path"),
                upload,
            ))
            .intercept(BodySize::new(limit).deadline(DEADLINE))
            .intercept(Reader(Arc::clone(&seen)))
            .build(())
            .expect("a describable router");

        let mut request = Request::new(Body::from_body(Stalled { sent: false }));
        *request.method_mut() = Method::POST;
        *request.uri_mut() = crate::http::Uri::from_static("/upload");
        *request.version_mut() = version;
        let fields = request.headers_mut();
        fields.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
        fields.insert(header::CONTENT_LENGTH, DECLARED.into());
        let response = service.call(request).await;

        let seen = std::mem::take(&mut *seen.lock().expect("an unpoisoned record"));
        (response, seen)
    }

    /// A body under a deadline is the body itself until the deadline passes:
    /// it reports the length left and that it has not ended. Then one read
    /// fails, saying why, and the body is at its end.
    #[tokio::test(start_paused = true)]
    async fn a_body_past_its_deadline_fails_one_read_and_ends() {
        let (response, seen) = stalled(Version::HTTP_11, DECLARED).await;

        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
        assert_eq!(
            seen,
            Seen {
                before: vec![(Some(DECLARED), false), (Some(DECLARED / 2), false)],
                failure: Some("the request body did not arrive within 50ms".to_owned()),
                ended: true,
                more: false,
            }
        );
    }

    /// `Connection: close` ends an HTTP/1 connection. RFC 9113 section 8.2.2
    /// makes a message carrying it malformed, so the same 408 has none there.
    #[tokio::test(start_paused = true)]
    async fn only_an_http_1_refusal_closes_its_connection() {
        for (version, closes) in [
            (Version::HTTP_10, true),
            (Version::HTTP_11, true),
            (Version::HTTP_2, false),
        ] {
            let (response, _) = stalled(version, DECLARED).await;

            assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
            assert_eq!(
                response.headers().contains_key(header::CONNECTION),
                closes,
                "{version:?}"
            );
        }
    }

    /// The limit is inclusive under a deadline too: a declared length of
    /// exactly the limit is read, and one octet past it is refused unread.
    #[tokio::test(start_paused = true)]
    async fn a_declared_length_at_the_limit_is_read_and_one_past_it_is_not() {
        let (response, seen) = stalled(Version::HTTP_11, DECLARED).await;
        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
        assert!(!seen.before.is_empty(), "the body was not read");

        let (response, seen) = stalled(Version::HTTP_11, DECLARED - 1).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(seen, Seen::default(), "a refused body was read");
    }
}

/// What a streaming extractor beneath the limit reads, which is where handing
/// on only the failure would differ from handing on what arrived with it.
#[cfg(all(feature = "json", feature = "openapi32"))]
mod streamed {
    use super::limited;
    use crate::{
        Router,
        http::StatusCode,
        middleware::testing::{interrupted_as, read, tally},
        openapi::{Method, PathTemplate},
        router::{endpoint::builder::EndpointBuilder, service::Service},
    };

    /// The tally operation, under `BodySize` when `limit` names one.
    fn service(limit: Option<u64>) -> Service<()> {
        let endpoint = EndpointBuilder::new(
            Method::Post,
            PathTemplate::parse("/upload").expect("a valid path"),
            tally,
        );
        limited(Router::<()>::new().mount(endpoint), limit)
    }

    /// The records that arrived before the failure reach the handler, and the
    /// failure after them: the read fails where it would with no limit
    /// mounted, not earlier.
    #[tokio::test]
    async fn records_before_a_failure_reach_a_streaming_handler_as_without_the_limit() {
        let request = || interrupted_as("application/x-ndjson", None, b"1\n2\n");
        let (unlimited, unlimited_body) = read(service(None).call(request()).await).await;
        let (limited, limited_body) = read(service(Some(1024)).call(request()).await).await;

        assert_eq!(unlimited, StatusCode::OK);
        assert_eq!(
            unlimited_body.as_ref(),
            b"read [1, 2], then a rejection",
            "{}",
            String::from_utf8_lossy(&unlimited_body)
        );
        assert_eq!(limited, unlimited);
        assert_eq!(
            limited_body,
            unlimited_body,
            "{}",
            String::from_utf8_lossy(&limited_body)
        );
    }
}
