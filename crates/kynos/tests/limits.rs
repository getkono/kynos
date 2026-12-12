//! Every limit Kynos ships, held to the response its `Short` type names.
//!
//! One reason: the whole interceptor design says the declaration and the
//! behaviour are the same text, and a `ShortCircuit` type is exactly where that
//! could be false without the compiler noticing — `STATUSES` is a constant, and
//! nothing checks it against what `into_response` writes.
//!
//! Real durations in the 10–50 ms band, except where a body stalls for good:
//! those cases pause the clock, so the wait they assert never ends costs no
//! real time. The nextest profile's `slow-timeout` is 30 s, so the band has
//! three orders of magnitude of headroom.

#![cfg(all(feature = "macros", feature = "json"))]

use std::{num::NonZeroUsize, time::Duration};

use kynos::{
    Router,
    error::problem::ProblemType,
    http::{Method, StatusCode, header},
    middleware::limits::{
        body_size::{BodySize, BodySizeExceeded},
        body_timeout::BodyTimeout,
        concurrency::{AtCapacity, Concurrency},
        timeout::{TimedOut, Timeout},
    },
    response::status::NoContent,
};

#[path = "support/mod.rs"]
mod support;

use support::{App, User, create_user, get, send};

/// A concurrency limit of one, which most of the cases below want.
///
/// `Concurrency::new` takes a `NonZeroUsize` because zero would be a service
/// that refuses everything; naming the conversion once keeps the cases about
/// what they are testing.
fn one() -> NonZeroUsize {
    NonZeroUsize::new(1).expect("one is not zero")
}

// --- BodySize: 413 -------------------------------------------------------

/// A body past the limit is refused, and the refusal is the status the type
/// declares.
#[tokio::test]
async fn a_body_past_the_limit_is_refused_with_the_status_its_type_declares() {
    let service = support::router()
        .intercept(BodySize::new(16))
        .build(App::new())
        .expect("a describable router");

    let reply = support::post(&service, "/users")
        .json(&User {
            id: 1,
            name: "a name comfortably longer than sixteen bytes".to_owned(),
        })
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    // The limit is in the detail, so the client is told what it exceeded rather
    // than only that it exceeded something.
    assert_eq!(
        reply.json()["detail"],
        "the request body exceeds 16 bytes",
        "{}",
        reply.text()
    );
}

/// The control: the same request under a limit it fits inside.
#[tokio::test]
async fn a_body_within_the_limit_reaches_its_operation() {
    let service = support::router()
        .intercept(BodySize::new(4096))
        .build(App::new())
        .expect("a describable router");

    let reply = support::post(&service, "/users")
        .json(&User {
            id: 1,
            name: "fresh".to_owned(),
        })
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::CREATED);
}

/// A declared length is refused before a byte is read, which is the branch a
/// streaming upload depends on and the one a length-less body cannot take.
#[tokio::test]
async fn a_declared_length_past_the_limit_is_refused_without_reading_the_body() {
    let service = support::router()
        .intercept(BodySize::new(8))
        .build(App::new())
        .expect("a describable router");

    let reply = support::post(&service, "/users")
        .header("content-type", "application/json")
        .header("content-length", "4096")
        .body(&b"{}"[..])
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
}

/// A body exactly as long as the limit is within it, on both branches: the
/// limit is the largest body accepted, not the smallest one refused.
#[tokio::test]
async fn a_body_exactly_at_the_limit_reaches_its_operation() {
    let user = |id| User {
        id,
        name: "fresh".to_owned(),
    };
    let declared_body = serde_json::to_vec(&user(1)).expect("a serializable body");
    let limit = u64::try_from(declared_body.len()).expect("a short body");

    let service = support::router()
        .intercept(BodySize::new(limit))
        .build(App::new())
        .expect("a describable router");

    let declared = support::post(&service, "/users")
        .header("content-type", "application/json")
        .header("content-length", &declared_body.len().to_string())
        .body(declared_body)
        .call()
        .await;
    assert_eq!(declared.status, StatusCode::CREATED, "{}", declared.text());

    // The same length with none declared, so the count decides. A second id
    // because the first user now exists; one digit, so the length is the same.
    let counted = support::post(&service, "/users")
        .json(&user(2))
        .call()
        .await;
    assert_eq!(counted.status, StatusCode::CREATED, "{}", counted.text());
}

/// Every covered operation declares the 413, because configuring a limit and
/// documenting it are the same action; and a limit covers exactly the
/// operations reading a body, so one reading none declares neither its 413 nor
/// its deadline's 408, at every scope it is mounted at.
#[test]
fn a_body_limit_declares_its_statuses_on_every_operation_reading_a_body() {
    let limit = || {
        BodySize::new(4096)
            .deadline(Duration::from_secs(30))
            .problem_type::<TooLarge>()
    };
    let routed = || {
        kynos::routes![
            support::get_user,
            support::list_users,
            create_user,
            support::delete_user
        ]
    };

    for (scope, document) in [
        ("router", support::router().intercept(limit()).openapi()),
        (
            "group",
            Router::<App>::new()
                .group(
                    kynos::router::group::Group::new("/")
                        .intercept(limit())
                        .mount(routed()),
                )
                .openapi(),
        ),
        (
            "endpoint",
            Router::<App>::new()
                .mount(kynos::routes![
                    support::get_user.intercept(limit()),
                    support::list_users.intercept(limit()),
                    create_user.intercept(limit()),
                    support::delete_user.intercept(limit()),
                ])
                .openapi(),
        ),
    ] {
        let document = serde_json::to_value(document.expect("a describable router"))
            .expect("a serializable document");

        for (path, method, reads_a_body) in [
            ("/users/{id}", "get", false),
            ("/users", "get", false),
            ("/users", "post", true),
            ("/users/{id}", "delete", false),
        ] {
            let responses = &document["paths"][path][method]["responses"];
            let names_the_limit = responses
                .get("413")
                .is_some_and(|response| response.to_string().contains("payload-too-large"));

            assert_eq!(
                names_the_limit, reads_a_body,
                "{scope}: {method} {path}: {responses}"
            );
            assert_eq!(
                responses.get("413").is_some(),
                reads_a_body,
                "{scope}: {method} {path}"
            );
            // The router's stall 408 is declared where a body is read, too.
            if reads_a_body {
                // A limit with a deadline still replaces the extractor's 413.
                assert_eq!(
                    narrowed_type(&document, path, method, 413),
                    "https://errors.example.com/payload-too-large",
                    "{scope}: {method} {path}"
                );
            } else {
                assert!(responses.get("408").is_none(), "{scope}: {method} {path}");
            }
        }
    }
}

/// An operation reading no body is served as if no limit covered it, however
/// long a body its request declares: the limit runs only where a body is read.
#[tokio::test]
async fn a_body_limit_leaves_an_operation_reading_no_body_alone() {
    let service = support::router()
        .intercept(BodySize::new(8))
        .build(App::new())
        .expect("a describable router");

    let removed = send(&service, Method::DELETE, "/users/1")
        .header("content-length", "64")
        .body(vec![b'x'; 64])
        .call()
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);

    let created = support::post(&service, "/users")
        .header("content-type", "application/json")
        .header("content-length", "64")
        .body(vec![b' '; 64])
        .call()
        .await;
    assert_eq!(created.status, StatusCode::PAYLOAD_TOO_LARGE);
}

// --- Timeout: 408 --------------------------------------------------------

/// A handler that outlives the limit.
#[kynos::get("/slow")]
async fn slow() -> NoContent {
    tokio::time::sleep(Duration::from_millis(400)).await;
    NoContent
}

/// One that does not, differing in exactly that.
#[kynos::get("/prompt")]
async fn prompt() -> NoContent {
    NoContent
}

#[tokio::test]
async fn a_handler_past_the_limit_is_answered_with_the_status_its_type_declares() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Timeout::new(Duration::from_millis(20)))
        .build(())
        .expect("a describable router");

    let timed_out = get(&service, "/slow").call().await;
    assert_eq!(timed_out.status, StatusCode::REQUEST_TIMEOUT);
    // A sub-second limit is reported as configured, not truncated to "0 seconds".
    assert_eq!(
        timed_out.json()["detail"],
        "the handler did not finish within 20ms"
    );

    let in_time = get(&service, "/prompt").call().await;
    assert_eq!(in_time.status, StatusCode::NO_CONTENT);
}

// --- Concurrency: 503 ----------------------------------------------------

/// Two requests overlap, so the second meets a full table.
///
/// Driven with `join!` on two futures rather than two spawned tasks: the
/// nextest profile fails a test that leaks a task, and a spawned request could
/// outlive the body of this one.
#[tokio::test]
async fn a_request_past_the_concurrency_limit_is_refused_while_the_first_runs() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Concurrency::new(one()))
        .build(())
        .expect("a describable router");

    let (held, refused) = tokio::join!(get(&service, "/slow").call(), async {
        // Long enough for the first request to have taken the only slot, and
        // far inside the 400 ms it holds it for.
        tokio::time::sleep(Duration::from_millis(50)).await;
        get(&service, "/prompt").call().await
    });

    assert_eq!(held.status, StatusCode::NO_CONTENT);
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);

    // No `Retry-After`: how long a slot takes to free is a property of the
    // requests already running, and a number invented here is one the service
    // cannot honour. The header is described because a *deployment* may know;
    // this one does not.
    assert!(refused.field(header::RETRY_AFTER.as_str()).is_none());
}

/// The control: the slot is released when the first request finishes, so the
/// same second request succeeds once it is free.
#[tokio::test]
async fn a_released_slot_is_available_to_the_next_request() {
    let service = Router::<()>::new()
        .mount(kynos::routes![prompt])
        .intercept(Concurrency::new(one()))
        .build(())
        .expect("a describable router");

    for _ in 0..3 {
        assert_eq!(
            get(&service, "/prompt").call().await.status,
            StatusCode::NO_CONTENT,
            "a slot was not released when its request finished"
        );
    }
}

/// One with a body to send, so its response is in flight until that body is.
#[kynos::get("/described")]
async fn described() -> kynos::extract::body::text::Text {
    kynos::extract::body::text::Text("the representation".to_owned())
}

/// A request is in flight until its response body has been sent, not only
/// until its head is ready: a slot freed at the head would let a stream of
/// long-lived bodies run uncapped.
#[tokio::test]
async fn a_slot_is_held_until_the_response_body_is_done() {
    let service = Router::<()>::new()
        .mount(kynos::routes![described, prompt])
        .intercept(Concurrency::new(one()))
        .build(())
        .expect("a describable router");

    let request = |path: &str| {
        let mut request = kynos::http::Request::new(kynos::http::body::Body::empty());
        *request.uri_mut() = path.parse().expect("a usable request target");
        request
    };

    // The head is back and its body not yet read.
    let sending = service.call(request("/described")).await;
    assert_eq!(sending.status(), StatusCode::OK);

    assert_eq!(
        get(&service, "/prompt").call().await.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "the slot was released while the first response's body was still unsent"
    );

    // Dropping the body ends the response, and frees the slot.
    drop(sending);
    assert_eq!(
        get(&service, "/prompt").call().await.status,
        StatusCode::NO_CONTENT
    );
}

/// A body limit covers only operations reading a body, and a fallback is no
/// operation and reads none: an oversized body to a path no operation declares
/// is the router's 404, whether the limit is the router's own or a group's,
/// while the router's other interceptors still run around it.
#[tokio::test]
async fn a_body_limit_leaves_the_fallbacks_alone_at_either_scope() {
    let oversized = vec![b'x'; 8192];
    let rooted = support::router()
        .intercept(kynos::middleware::request_id::RequestId::new())
        .intercept(BodySize::new(4096))
        .build(App::new())
        .expect("a describable router");
    let grouped = Router::<App>::new()
        .group(
            kynos::router::group::Group::new("/")
                .mount(kynos::routes![
                    support::get_user,
                    support::list_users,
                    support::create_user,
                    support::delete_user
                ])
                .intercept(BodySize::new(4096)),
        )
        .build(App::new())
        .expect("a describable router");

    let rooted = send(&rooted, Method::POST, "/nothing-here")
        .body(oversized.clone())
        .call()
        .await;
    let grouped = send(&grouped, Method::POST, "/nothing-here")
        .body(oversized)
        .call()
        .await;

    assert_eq!(rooted.status, StatusCode::NOT_FOUND);
    assert!(rooted.field("x-request-id").is_some());
    assert_eq!(grouped.status, StatusCode::NOT_FOUND);
}

// --- Decompression: 400, 413, 415 ----------------------------------------

/// `Decompression`'s limit is the route's body limit, so it covers what
/// `BodySize` covers: only the operations reading a body.
#[cfg(feature = "compression")]
mod decompression {
    use kynos::{
        Router,
        error::problem::ProblemType,
        http::{Method, StatusCode},
        middleware::decompression::Decompression,
    };

    use super::support::{self, App, create_user, send};

    /// Names the 415, so a declaration of it is told from any other.
    struct UnknownCoding;

    impl ProblemType for UnknownCoding {
        const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/unknown-coding");
    }

    /// Names the 400.
    struct NotWhatItClaimed;

    impl ProblemType for NotWhatItClaimed {
        const TYPE_URI: Option<&'static str> =
            Some("https://errors.example.com/not-what-it-claimed");
    }

    /// Names the 413.
    struct Bomb;

    impl ProblemType for Bomb {
        const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/bomb");
    }

    /// The three URIs, each of which only a `Decompression` declares.
    const URIS: [&str; 3] = ["unknown-coding", "not-what-it-claimed", "bomb"];

    fn decompression() -> Decompression<UnknownCoding, NotWhatItClaimed, Bomb> {
        Decompression::new(4096)
            .unsupported_coding_problem_type::<UnknownCoding>()
            .malformed_problem_type::<NotWhatItClaimed>()
            .too_large_problem_type::<Bomb>()
    }

    /// At router, group and endpoint scope, the operation reading a body
    /// declares each of the three refusals and the head-only ones none: not
    /// its 415 nor its 413 at all, and not its 400 beside the one a path
    /// parameter already declares.
    #[test]
    fn decompression_declares_its_statuses_on_every_operation_reading_a_body() {
        let routed = || {
            kynos::routes![
                support::get_user,
                support::list_users,
                create_user,
                support::delete_user
            ]
        };

        for (scope, document) in [
            (
                "router",
                support::router().intercept(decompression()).openapi(),
            ),
            (
                "group",
                Router::<App>::new()
                    .group(
                        kynos::router::group::Group::new("/")
                            .intercept(decompression())
                            .mount(routed()),
                    )
                    .openapi(),
            ),
            (
                "endpoint",
                Router::<App>::new()
                    .mount(kynos::routes![
                        support::get_user.intercept(decompression()),
                        support::list_users.intercept(decompression()),
                        create_user.intercept(decompression()),
                        support::delete_user.intercept(decompression()),
                    ])
                    .openapi(),
            ),
        ] {
            let document = serde_json::to_value(document.expect("a describable router"))
                .expect("a serializable document");

            for (path, method, reads_a_body) in [
                ("/users/{id}", "get", false),
                ("/users", "get", false),
                ("/users", "post", true),
                ("/users/{id}", "delete", false),
            ] {
                let responses = &document["paths"][path][method]["responses"];
                let text = responses.to_string();

                for uri in URIS {
                    assert_eq!(
                        text.contains(uri),
                        reads_a_body,
                        "{scope}: {method} {path} names {uri}: {responses}"
                    );
                }
                if reads_a_body {
                    // Its limit replaces the body extractor's, so its 413
                    // stands alone.
                    assert_eq!(
                        super::narrowed_type(&document, path, method, 413),
                        "https://errors.example.com/bomb",
                        "{scope}: {method} {path}"
                    );
                } else {
                    for status in ["413", "415"] {
                        assert!(
                            responses.get(status).is_none(),
                            "{scope}: {method} {path} declares {status}: {responses}"
                        );
                    }
                }
            }
        }
    }

    /// A coding nothing here decodes is refused 415 where a body is read, and
    /// ignored with the body everywhere else: a head-only operation answers as
    /// it would without `Decompression`, and so does every fallback.
    #[tokio::test]
    async fn decompression_leaves_an_operation_reading_no_body_alone() {
        let service = support::router()
            .intercept(decompression())
            .build(App::new())
            .expect("a describable router");

        let removed = send(&service, Method::DELETE, "/users/1")
            .header("content-encoding", "deflate")
            .body(b"anything".to_vec())
            .call()
            .await;
        assert_eq!(removed.status, StatusCode::NO_CONTENT);

        let missing = send(&service, Method::POST, "/nothing-here")
            .header("content-encoding", "deflate")
            .body(b"anything".to_vec())
            .call()
            .await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);

        let created = support::post(&service, "/users")
            .header("content-type", "application/json")
            .header("content-encoding", "deflate")
            .body(b"anything".to_vec())
            .call()
            .await;
        assert_eq!(created.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(
            created.json()["type"],
            "https://errors.example.com/unknown-coding"
        );
    }
}

// --- What applies when nothing is mounted --------------------------------

/// The cap every buffering body extractor applies when no limit covers its
/// operation: 2 MiB, the figure axum also ships.
const DEFAULT_LIMIT: u64 = 2 * 1024 * 1024;

/// A user whose JSON encoding is exactly `length` bytes long.
fn user_of_length(length: u64) -> User {
    let skeleton = serde_json::to_vec(&User {
        id: 1,
        name: String::new(),
    })
    .expect("a serializable body");
    let padding = usize::try_from(length).expect("a body that fits in memory") - skeleton.len();

    User {
        id: 1,
        name: "n".repeat(padding),
    }
}

/// A service mounting no limit still refuses a body past the default, so a
/// chunked upload to a `Json<T>` operation cannot run the process out of
/// memory.
///
/// The body declares no length, so the running count is what refuses it.
#[tokio::test]
async fn a_service_with_no_body_limit_refuses_a_body_past_the_default() {
    let service = support::service();

    let reply = support::post(&service, "/users")
        .json(&user_of_length(DEFAULT_LIMIT + 1))
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        reply.json()["detail"],
        format!("the request body exceeds {DEFAULT_LIMIT} bytes"),
        "{}",
        reply.text()
    );
}

/// A declared length past the default is refused from the head.
#[tokio::test]
async fn a_declared_length_past_the_default_is_refused_without_reading_the_body() {
    let service = support::service();

    let reply = support::post(&service, "/users")
        .header("content-type", "application/json")
        .header("content-length", &(DEFAULT_LIMIT + 1).to_string())
        .body(&b"{}"[..])
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
}

/// The default is the largest body accepted, not the smallest one refused.
#[tokio::test]
async fn a_body_exactly_at_the_default_reaches_its_operation() {
    let service = support::service();

    let reply = support::post(&service, "/users")
        .json(&user_of_length(DEFAULT_LIMIT))
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::CREATED);
}

/// The default declares its 413 where a body is buffered and nowhere else: an
/// operation reading no body cannot produce one.
#[test]
fn the_default_limit_declares_413_only_where_a_body_is_read() {
    let document = support::router().openapi().expect("a describable router");

    for (path, item) in &document.paths.items {
        for (method, operation) in item.operations() {
            let reads_a_body = operation.request_body.is_some();
            assert_eq!(
                operation.responses.responses.contains_key("413"),
                reads_a_body,
                "{method:?} {path} reads a body: {reads_a_body}"
            );
        }
    }

    // With no limit replacing it, the extractor's own 413 is the one declared.
    let document = serde_json::to_value(document).expect("a serializable document");
    assert_eq!(
        narrowed_type(&document, "/users", "post", 413),
        "about:blank"
    );
}

/// A `BodySize` on one operation replaces the default for that operation
/// alone, which is how one large upload avoids a group of its own.
#[tokio::test]
async fn a_body_limit_on_one_operation_raises_it_past_the_default() {
    let raised = DEFAULT_LIMIT * 2;
    let service = Router::<App>::new()
        .mount(
            kynos::routes![create_user]
                .0
                .intercept(BodySize::new(raised)),
        )
        .build(App::new())
        .expect("a describable router");

    let counted = support::post(&service, "/users")
        .json(&user_of_length(DEFAULT_LIMIT + 1))
        .call()
        .await;
    assert_eq!(counted.status, StatusCode::CREATED, "{}", counted.text());

    let body = serde_json::to_vec(&user_of_length(raised)).expect("a serializable body");
    let declared = support::post(&service, "/users")
        .header("content-type", "application/json")
        .header("content-length", &body.len().to_string())
        .body(body)
        .call()
        .await;
    assert_eq!(declared.status, StatusCode::CREATED, "{}", declared.text());
}

/// Multipart parses as it reads rather than through one buffered read, so it
/// is held to the same default by its parser's own count, and each part to the
/// bound its field's type declares within it.
#[cfg(feature = "multipart")]
mod multipart {
    use kynos::{
        Router, Schema,
        error::rejection::BodyRejection,
        extract::body::{
            OneOf,
            json::Json,
            multipart::{Admission, FilePart, FromMultipart, MultipartForm, TEXT_PART_LIMIT},
        },
        middleware::limits::body_size::BodySize,
        response::status::NoContent,
    };

    use super::{DEFAULT_LIMIT, StatusCode, support};

    /// The one field the bodies below carry: a file, so only the body's limit
    /// bounds it.
    #[derive(Debug, Schema, kynos::MultipartForm)]
    struct Upload {
        file: FilePart,
    }

    #[kynos::post("/uploads")]
    async fn upload(MultipartForm(upload): MultipartForm<Upload>) -> NoContent {
        drop(upload);
        NoContent
    }

    /// A text field beside an optional file, in an open form.
    #[derive(Debug, Schema, kynos::MultipartForm)]
    struct Captioned {
        caption: String,
        #[serde(default)]
        image: Option<FilePart>,
    }

    #[kynos::post("/captions")]
    async fn caption(MultipartForm(captioned): MultipartForm<Captioned>) -> NoContent {
        drop(captioned);
        NoContent
    }

    /// A form closed by `deny_unknown_fields`.
    #[derive(Debug, Schema, kynos::MultipartForm)]
    #[serde(deny_unknown_fields)]
    struct Closed {
        name: String,
    }

    #[kynos::post("/closed")]
    async fn closed(MultipartForm(closed): MultipartForm<Closed>) -> NoContent {
        drop(closed);
        NoContent
    }

    /// One part named `name` holding `length` octets, closing the body.
    fn one_part(name: &str, length: u64) -> Vec<u8> {
        let mut body =
            format!("--x\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n").into_bytes();
        let head = body.len();
        body.resize(
            head + usize::try_from(length).expect("a part that fits in memory"),
            b'n',
        );
        body.extend_from_slice(b"\r\n--x--\r\n");
        body
    }

    /// A declared part is read under its element's `FromPart::LIMIT`, and a
    /// part no field declares is dropped, or in a closed form refused, before
    /// it is read.
    #[test]
    fn the_derive_admits_each_part_by_its_field() {
        assert_eq!(
            Captioned::admit("caption").expect("a declared part"),
            Admission::Read {
                limit: Some(TEXT_PART_LIMIT)
            }
        );
        assert_eq!(
            Captioned::admit("image").expect("a declared part"),
            Admission::Read { limit: None }
        );
        assert_eq!(
            Captioned::admit("other").expect("an open form"),
            Admission::Skip
        );
        assert!(matches!(
            Closed::admit("other"),
            Err(BodyRejection::Schema { .. })
        ));
    }

    #[tokio::test]
    async fn a_text_part_past_its_bound_is_refused() {
        let service = Router::<()>::new()
            .mount(kynos::routes![caption])
            .build(())
            .expect("a describable router");

        let past = support::post(&service, "/captions")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(one_part("caption", TEXT_PART_LIMIT + 1))
            .call()
            .await;
        assert_eq!(
            past.status,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{}",
            past.text()
        );

        let at = support::post(&service, "/captions")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(one_part("caption", TEXT_PART_LIMIT))
            .call()
            .await;
        assert_eq!(at.status, StatusCode::NO_CONTENT, "{}", at.text());
    }

    /// The bound is the field's, not the body's: a raised body limit leaves
    /// it, and a file part beside it is read past it.
    #[tokio::test]
    async fn a_text_part_bound_holds_under_a_raised_body_limit() {
        let service = Router::<()>::new()
            .mount(
                kynos::routes![caption]
                    .0
                    .intercept(BodySize::new(DEFAULT_LIMIT * 2)),
            )
            .build(())
            .expect("a describable router");

        let reply = support::post(&service, "/captions")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(one_part("caption", TEXT_PART_LIMIT + 1))
            .call()
            .await;
        assert_eq!(
            reply.status,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{}",
            reply.text()
        );

        let mut body = one_part("image", TEXT_PART_LIMIT * 2);
        body.truncate(body.len() - b"--x--\r\n".len());
        body.extend_from_slice(
            b"--x\r\nContent-Disposition: form-data; name=\"caption\"\r\n\r\nc\r\n--x--\r\n",
        );
        let reply = support::post(&service, "/captions")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(body)
            .call()
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.text());
    }

    /// A text part's bound is the extractor's own, so a covering limit naming
    /// its type leaves the extractor's `about:blank` 413 declared beside its
    /// own: that is the type a part past the bound is refused with.
    #[tokio::test]
    async fn a_text_part_bound_keeps_its_413_declared_under_a_named_limit() {
        let service = Router::<()>::new()
            .mount(
                kynos::routes![caption]
                    .0
                    .intercept(BodySize::new(DEFAULT_LIMIT * 2).problem_type::<super::TooLarge>()),
            )
            .build(())
            .expect("a describable router");

        let reply = support::post(&service, "/captions")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(one_part("caption", TEXT_PART_LIMIT + 1))
            .call()
            .await;
        assert_eq!(
            reply.status,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{}",
            reply.text()
        );
        assert_eq!(reply.json()["type"], "about:blank");

        let declared = serde_json::to_value(service.openapi()).expect("a serializable document");
        assert_eq!(declared_413_types(&declared, "/captions"), BOTH);
    }

    /// The extractor's 413 and a named limit's, as a choice declares them.
    const BOTH: [&str; 2] = [
        "about:blank",
        "https://errors.example.com/payload-too-large",
    ];

    #[kynos::post("/either")]
    async fn either(body: OneOf<Json<String>, MultipartForm<Captioned>>) -> NoContent {
        drop(body);
        NoContent
    }

    #[kynos::post("/maybe")]
    async fn maybe(captioned: Option<MultipartForm<Captioned>>) -> NoContent {
        drop(captioned);
        NoContent
    }

    #[kynos::post("/plain")]
    async fn plain(body: Option<Json<String>>) -> NoContent {
        drop(body);
        NoContent
    }

    /// `OneOf` keeps the extractor's 413 where either side bounds part of the
    /// body itself, and `Option` where what it wraps does; an `Option` over a
    /// codec bounded by the limit alone declares the limit's 413 alone.
    #[test]
    fn a_wrapped_multipart_form_keeps_its_413_declared_under_a_named_limit() {
        let declared = serde_json::to_value(
            Router::<()>::new()
                .mount(kynos::routes![either, maybe, plain])
                .intercept(BodySize::new(DEFAULT_LIMIT).problem_type::<super::TooLarge>())
                .openapi()
                .expect("a describable router"),
        )
        .expect("a serializable document");

        assert_eq!(declared_413_types(&declared, "/either"), BOTH);
        assert_eq!(declared_413_types(&declared, "/maybe"), BOTH);
        assert_eq!(declared_413_types(&declared, "/plain"), BOTH[1..]);
    }

    /// The `type` of each 413 the `POST` at `path` declares, in order,
    /// through the shared response a 413 declared alike on several
    /// operations is hoisted into.
    fn declared_413_types<'a>(document: &'a serde_json::Value, path: &str) -> Vec<&'a str> {
        let mut response = &document["paths"][path]["post"]["responses"]["413"];
        if let Some(name) = response["$ref"]
            .as_str()
            .and_then(|reference| reference.strip_prefix("#/components/responses/"))
        {
            response = &document["components"]["responses"][name];
        }
        let schema = &response["content"]["application/problem+json"]["schema"];
        let type_of = |branch: &'a serde_json::Value| {
            branch["allOf"][1]["properties"]["type"]["const"]
                .as_str()
                .unwrap_or_else(|| panic!("a 413 that does not narrow `type`: {schema}"))
        };
        match schema["oneOf"].as_array() {
            Some(choice) => choice.iter().map(type_of).collect(),
            None => vec![type_of(schema)],
        }
    }

    /// A part no field of a closed form declares is refused from its head:
    /// its octets never end, which reading them would answer with a 400.
    #[tokio::test]
    async fn a_closed_form_refuses_an_undeclared_part_unread() {
        let service = Router::<()>::new()
            .mount(kynos::routes![closed])
            .build(())
            .expect("a describable router");

        let reply = support::post(&service, "/closed")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(
                b"--x\r\nContent-Disposition: form-data; name=\"extra\"\r\n\r\nunterminated"
                    .to_vec(),
            )
            .call()
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.text()
        );
    }

    /// One part whose value pads the whole body to `length` bytes.
    fn body_of_length(length: u64) -> Vec<u8> {
        let head = b"--x\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\n";
        let tail = b"\r\n--x--\r\n";
        let padding =
            usize::try_from(length).expect("a body that fits in memory") - head.len() - tail.len();

        let mut body = head.to_vec();
        body.resize(head.len() + padding, b'n');
        body.extend_from_slice(tail);
        body
    }

    #[tokio::test]
    async fn a_multipart_body_past_the_default_is_refused() {
        let service = Router::<()>::new()
            .mount(kynos::routes![upload])
            .build(())
            .expect("a describable router");

        let past = support::post(&service, "/uploads")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(body_of_length(DEFAULT_LIMIT + 1))
            .call()
            .await;
        assert_eq!(
            past.status,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{}",
            past.text()
        );

        let at = support::post(&service, "/uploads")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(body_of_length(DEFAULT_LIMIT))
            .call()
            .await;
        assert_eq!(at.status, StatusCode::NO_CONTENT, "{}", at.text());
    }

    /// A declared length past the default is refused from the head: the body
    /// sent is a short, well-formed form the parser alone would accept.
    #[tokio::test]
    async fn a_declared_multipart_length_past_the_default_is_refused_without_reading_the_body() {
        let service = Router::<()>::new()
            .mount(kynos::routes![upload])
            .build(())
            .expect("a describable router");

        let reply = support::post(&service, "/uploads")
            .header("content-type", "multipart/form-data; boundary=x")
            .header("content-length", &(DEFAULT_LIMIT + 1).to_string())
            .body(body_of_length(128))
            .call()
            .await;
        assert_eq!(
            reply.status,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{}",
            reply.text()
        );
    }

    #[tokio::test]
    async fn a_body_limit_raises_the_multipart_default() {
        let service = Router::<()>::new()
            .mount(
                kynos::routes![upload]
                    .0
                    .intercept(BodySize::new(DEFAULT_LIMIT * 2)),
            )
            .build(())
            .expect("a describable router");

        let reply = support::post(&service, "/uploads")
            .header("content-type", "multipart/form-data; boundary=x")
            .body(body_of_length(DEFAULT_LIMIT + 1))
            .call()
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.text());
    }
}

/// A `BodySize` lowering the limit still decides first, and the default never
/// lets through what it refused.
#[tokio::test]
async fn a_body_limit_below_the_default_still_governs() {
    let service = support::router()
        .intercept(BodySize::new(64))
        .build(App::new())
        .expect("a describable router");

    let reply = support::post(&service, "/users")
        .json(&user_of_length(65))
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        reply.json()["detail"],
        "the request body exceeds 64 bytes",
        "{}",
        reply.text()
    );
}

/// A timeout and a body limit stacked together each declare their own status.
///
/// The router below mounts the arrangement the slow-body rule asks for —
/// `Timeout` outside `BodySize`, because `BodySize` reads a length-less body
/// frame by frame and only a timeout wrapping it ends the exchange. **This
/// test does not check that.** It sends no request, and what it asserts is
/// true in either mounting order.
///
/// The name used to say otherwise. The read is pinned by
/// `stalled_body::a_timeout_outside_a_body_limit_ends_a_body_that_stalls` and
/// its inverse below, which send a body that stops through the `TestClient`.
#[tokio::test]
async fn a_timeout_over_a_body_limit_declares_both_statuses() {
    let service = support::router()
        .intercept(Timeout::new(Duration::from_millis(30)))
        .intercept(BodySize::new(4096))
        .build(App::new())
        .expect("a describable router");

    // The chain runs outermost-first, so the timeout is written first. What
    // follows reads the description, not the exchange.
    let document = service.openapi();
    let operation = document.paths.items["/users"]
        .post
        .as_ref()
        .expect("the operation exists");

    assert!(
        operation.responses.responses.contains_key("408"),
        "the timeout contributes its status to the operation it covers"
    );
    assert!(operation.responses.responses.contains_key("413"));
}

// --- A body that stalls, in-process ----------------------------------------

/// The slow-body rule, read through a body that stops: the `TestClient` sends
/// 10 octets and never another, and the clock is paused so the runtime
/// advances it only once nothing else can run.
#[cfg(feature = "test-util")]
mod stalled_body {
    use std::{
        pin::Pin,
        task::{Context, Poll},
        time::Duration,
    };

    use bytes::Bytes;
    use kynos::{
        http::StatusCode,
        middleware::limits::{body_size::BodySize, timeout::Timeout},
        router::service::Service,
        test::TestClient,
    };

    use super::support::{self, App};

    /// Yields its one chunk, then waits for good.
    struct Stalls(Option<Bytes>);

    impl futures_core::Stream for Stalls {
        type Item = Bytes;

        fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Bytes>> {
            match self.get_mut().0.take() {
                Some(chunk) => Poll::Ready(Some(chunk)),
                None => Poll::Pending,
            }
        }
    }

    /// Ten octets of a JSON document that never finishes.
    fn stalled() -> Stalls {
        Stalls(Some(Bytes::from_static(b"{\"id\": 1, ")))
    }

    /// The exchange, or `None` when nothing answered within ten seconds of
    /// paused time: short of the 30-second idle timeout the client holds a
    /// body to as a server does, so only the limits mounted here can answer.
    /// `declared` is the length the body claims, if any.
    async fn answer(service: Service<App>, declared: Option<u64>) -> Option<StatusCode> {
        let client = TestClient::new(service);
        let mut request = client
            .post("/users")
            .body_stream("application/json", stalled());
        if let Some(declared) = declared {
            request = request.content_length(declared);
        }
        tokio::time::timeout(Duration::from_secs(10), request.send())
            .await
            .ok()
            .map(|reply| reply.status())
    }

    /// A length-less body is counted by `BodySize` before the chain beneath it
    /// runs, so only a timeout outside it bounds the wait.
    #[tokio::test(start_paused = true)]
    async fn a_timeout_outside_a_body_limit_ends_a_body_that_stalls() {
        let service = support::router()
            .intercept(Timeout::new(Duration::from_millis(30)))
            .intercept(BodySize::new(4096))
            .build(App::new())
            .expect("a describable router");

        assert_eq!(
            answer(service, None).await,
            Some(StatusCode::REQUEST_TIMEOUT)
        );
    }

    /// The inverse, and why the rule is one: nothing ends the wait.
    #[tokio::test(start_paused = true)]
    async fn a_timeout_inside_a_body_limit_leaves_a_stalled_body_waiting() {
        let service = support::router()
            .intercept(BodySize::new(4096))
            .intercept(Timeout::new(Duration::from_millis(30)))
            .build(App::new())
            .expect("a describable router");

        assert_eq!(answer(service, None).await, None);
    }

    /// A declared length within the limit is left to the extractor to read, so
    /// a timeout bounds that read in either order: 64 octets declared, 10 sent.
    #[tokio::test(start_paused = true)]
    async fn a_declared_body_that_stalls_is_ended_by_a_timeout_inside_the_limit() {
        let service = support::router()
            .intercept(BodySize::new(4096))
            .intercept(Timeout::new(Duration::from_millis(30)))
            .build(App::new())
            .expect("a describable router");

        assert_eq!(
            answer(service, Some(64)).await,
            Some(StatusCode::REQUEST_TIMEOUT)
        );
    }

    /// A declared length past the limit is refused from the head: the body
    /// stalls after its first chunk, so a limit that read it would not answer.
    #[tokio::test(start_paused = true)]
    async fn a_declared_length_past_the_limit_is_refused_without_waiting_for_the_body() {
        let service = support::router()
            .intercept(BodySize::new(8))
            .build(App::new())
            .expect("a describable router");

        assert_eq!(
            answer(service, Some(64)).await,
            Some(StatusCode::PAYLOAD_TOO_LARGE)
        );
    }
}

// --- BodySize::deadline: 408 for the body, nothing for the handler ---------

/// A body's total time, bounded where the cap is counted, and the handler
/// beneath left unbounded. The clock is paused, so a body paced over 100 ms
/// and a handler working for ten minutes cost no real time.
#[cfg(feature = "test-util")]
mod body_deadline {
    use std::{
        collections::VecDeque,
        pin::Pin,
        task::{Context, Poll},
        time::Duration,
    };

    use bytes::Bytes;
    use kynos::{
        error::problem::ProblemType,
        http::{self, StatusCode},
        middleware::{Continued, Interceptor, Next, limits::body_size::BodySize},
        response::status::NoContent,
        router::service::Service,
        test::{TestClient, TestResponse},
    };

    use super::{
        DEFAULT_LIMIT, TooLarge,
        support::{self, App, User},
        user_of_length,
    };

    /// The deadline every case mounts.
    const DEADLINE: Duration = Duration::from_millis(50);

    /// A user's JSON in five parts, each after `gap`: a client that never
    /// stalls, which an idle timer between frames therefore never ends.
    struct Paced {
        parts: VecDeque<Bytes>,
        gap: Duration,
        timer: Pin<Box<tokio::time::Sleep>>,
    }

    impl Paced {
        /// The whole document, a part every `gap`.
        fn new(gap: Duration) -> Self {
            let parts = [&b"{\"id\""[..], b": 1, ", b"\"name\"", b": \"Ada", b"\"}"];
            Self {
                parts: parts.into_iter().map(Bytes::from_static).collect(),
                gap,
                timer: Box::pin(tokio::time::sleep(gap)),
            }
        }

        /// The number of octets every part adds up to.
        fn length() -> u64 {
            br#"{"id": 1, "name": "Ada"}"#.len() as u64
        }
    }

    impl futures_core::Stream for Paced {
        type Item = Bytes;

        fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Bytes>> {
            let this = self.get_mut();
            if this.parts.is_empty() {
                return Poll::Ready(None);
            }
            std::task::ready!(this.timer.as_mut().poll(context));
            let next = tokio::time::Instant::now() + this.gap;
            this.timer.as_mut().reset(next);
            Poll::Ready(this.parts.pop_front())
        }
    }

    /// Reads a user, then works for ten minutes.
    #[kynos::post("/work")]
    async fn work(
        kynos::extract::body::json::Json(user): kynos::extract::body::json::Json<User>,
    ) -> NoContent {
        let _ = user;
        tokio::time::sleep(Duration::from_secs(600)).await;
        NoContent
    }

    /// Waits a second before letting the chain beneath read anything.
    #[derive(Clone, Copy, Debug)]
    struct Dawdles;

    impl<C: Sync + 'static> Interceptor<C> for Dawdles {
        type Reads = ();
        type Adds = ();
        type Short = std::convert::Infallible;

        async fn intercept(
            &self,
            request: http::Request,
            reads: (),
            context: &C,
            next: Next<'_, C>,
        ) -> Result<Continued<()>, std::convert::Infallible> {
            let _ = (reads, context);
            tokio::time::sleep(Duration::from_secs(1)).await;
            Ok(next.run(request).await)
        }
    }

    /// The fixture's operations and `work`, under a 4 KiB cap with the deadline.
    fn service() -> Service<App> {
        support::router()
            .mount(kynos::routes![work])
            .intercept(BodySize::new(4096).deadline(DEADLINE))
            .build(App::new())
            .expect("a describable router")
    }

    /// `path`'s answer to a user paced a part every `gap`, under a declared
    /// length when `declared`.
    async fn paced(
        service: Service<App>,
        path: &str,
        gap: Duration,
        declared: bool,
    ) -> TestResponse {
        let client = TestClient::new(service);
        let mut request = client
            .post(path)
            .body_stream("application/json", Paced::new(gap));
        if declared {
            request = request.content_length(Paced::length());
        }
        request.send().await
    }

    /// 100 ms of steady parts passes no idle timer and passes the deadline,
    /// read here or by the extractor beneath: answered 408, closing the HTTP/1
    /// connection the rest of the body was still arriving on.
    #[tokio::test(start_paused = true)]
    async fn a_body_steadily_arriving_past_its_deadline_is_answered_408() {
        for declared in [false, true] {
            let reply = paced(service(), "/users", Duration::from_millis(20), declared).await;

            reply
                .assert_status(StatusCode::REQUEST_TIMEOUT)
                .assert_problem_type("about:blank")
                .assert_header("connection", "close");
            assert!(
                reply.text().contains("did not arrive within 50ms"),
                "declared: {declared}: {}",
                reply.text()
            );
        }
    }

    /// The point of a body deadline over a `Timeout`: a body in within it
    /// reaches a handler that then outlasts it many times over.
    #[tokio::test(start_paused = true)]
    async fn a_body_within_its_deadline_reaches_a_handler_that_outlasts_it() {
        for declared in [false, true] {
            let reply = paced(service(), "/work", Duration::from_millis(5), declared).await;

            assert_eq!(
                reply.status(),
                StatusCode::NO_CONTENT,
                "declared: {declared}: {}",
                reply.text()
            );
        }
    }

    /// A body that has already arrived is delivered however late it is read:
    /// the deadline bounds the client, not a reader that waited.
    #[tokio::test(start_paused = true)]
    async fn a_body_already_arrived_is_not_late_for_a_reader_that_waited() {
        let service = support::router()
            .intercept(BodySize::new(4096).deadline(DEADLINE))
            .intercept(Dawdles)
            .build(App::new())
            .expect("a describable router");
        let body = br#"{"id": 1, "name": "Ada"}"#;

        let reply = TestClient::new(service)
            .post("/users")
            .body("application/json", &body[..])
            .content_length(body.len() as u64)
            .send()
            .await;

        assert_eq!(reply.status(), StatusCode::CREATED, "{}", reply.text());
    }

    /// A declared body nothing reads is never late: the operation's own answer
    /// stands, though the body never finishes.
    #[tokio::test(start_paused = true)]
    async fn a_body_nothing_reads_is_never_late() {
        let reply = TestClient::new(service())
            .delete("/users/1")
            .body_stream("application/json", Paced::new(Duration::from_secs(60)))
            .content_length(Paced::length())
            .send()
            .await;

        assert_eq!(reply.status(), StatusCode::NO_CONTENT, "{}", reply.text());
    }

    /// The cap still decides from the head: the body would take far past the
    /// deadline, and the 413 is answered without waiting for it.
    #[tokio::test(start_paused = true)]
    async fn a_declared_length_past_the_limit_is_still_answered_413() {
        let service = support::router()
            .intercept(BodySize::new(8).deadline(DEADLINE))
            .build(App::new())
            .expect("a describable router");

        let reply = paced(service, "/users", Duration::from_secs(60), true).await;

        reply.assert_status(StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// A body declaring no length is counted under the deadline, and passing
    /// the cap is answered 413, not 408: it arrived in time, only too large.
    #[tokio::test(start_paused = true)]
    async fn a_chunked_body_past_the_limit_is_answered_413_within_its_deadline() {
        let service = support::router()
            .intercept(BodySize::new(8).deadline(DEADLINE))
            .build(App::new())
            .expect("a describable router");

        let reply = TestClient::new(service)
            .post("/users")
            .json(&User {
                id: 1,
                name: "Ada".to_owned(),
            })
            .send()
            .await;

        reply.assert_status(StatusCode::PAYLOAD_TOO_LARGE);
        assert!(reply.text().contains("exceeds 8 bytes"), "{}", reply.text());
    }

    /// A deadline keeps the cap's override of the extractor's default: a body
    /// past the default but under the raised limit reaches its operation,
    /// chunked or declared.
    #[tokio::test(start_paused = true)]
    async fn a_deadline_raises_the_limit_past_the_extractor_default() {
        for declared in [false, true] {
            let service = support::router()
                .intercept(BodySize::new(DEFAULT_LIMIT * 2).deadline(DEADLINE))
                .build(App::new())
                .expect("a describable router");
            let client = TestClient::new(service);
            let mut request = client
                .post("/users")
                .json(&user_of_length(DEFAULT_LIMIT + 1));
            if declared {
                request = request.content_length(DEFAULT_LIMIT + 1);
            }

            let reply = request.send().await;

            assert_eq!(
                reply.status(),
                StatusCode::CREATED,
                "declared: {declared}: {}",
                reply.text()
            );
        }
    }

    /// The 408's problem type, apart from the 413's.
    struct TooSlow;

    impl ProblemType for TooSlow {
        const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/too-slow");
    }

    /// Each status declares the type its own marker names, on every operation
    /// the limit covers, and the 408 the wire sends is the one declared.
    #[tokio::test(start_paused = true)]
    async fn a_deadline_declares_408_beside_413_each_under_its_own_type() {
        let service = support::router()
            .intercept(
                BodySize::new(4096)
                    .deadline(DEADLINE)
                    .deadline_problem_type::<TooSlow>()
                    .problem_type::<TooLarge>(),
            )
            .build(App::new())
            .expect("a describable router");
        let declared = serde_json::to_value(service.openapi()).expect("a serializable document");

        let responses = &declared["paths"]["/users"]["post"]["responses"];
        for (status, uri) in [
            ("408", TooSlow::TYPE_URI.expect("a URI")),
            ("413", TooLarge::TYPE_URI.expect("a URI")),
        ] {
            assert!(
                responses[status].to_string().contains(uri),
                "the {status} does not name {uri}: {}",
                responses[status]
            );
        }

        paced(service, "/users", Duration::from_millis(20), false)
            .await
            .assert_status(StatusCode::REQUEST_TIMEOUT)
            .assert_problem_type(TooSlow::TYPE_URI.expect("a URI"));
    }
}

// --- Concurrency scope ----------------------------------------------------

/// Two endpoints, one `Concurrency` each: the caps are separate.
///
/// "Maximum concurrent requests per endpoint" needs no new API. An
/// `EndpointBuilder` has its own interceptor list, and `Router::build`
/// composes it with the router's, so one instance per endpoint *is* a
/// per-endpoint cap. Recorded because the alternative — a `per_route()` mode
/// keyed on the matched path — would cost a lock and a lookup on the request
/// path to express what the mount site already says.
#[tokio::test]
async fn one_limit_per_endpoint_caps_each_endpoint_separately() {
    let service = Router::<()>::new()
        .mount(kynos::routes![
            slow.intercept(Concurrency::new(one())),
            prompt.intercept(Concurrency::new(one())),
        ])
        .build(())
        .expect("a describable router");

    let (held, other) = tokio::join!(get(&service, "/slow").call(), async {
        // Long enough for the first request to have taken `/slow`'s only slot.
        tokio::time::sleep(Duration::from_millis(50)).await;
        get(&service, "/prompt").call().await
    });

    assert_eq!(held.status, StatusCode::NO_CONTENT);
    assert_eq!(
        other.status,
        StatusCode::NO_CONTENT,
        "a cap on one endpoint refused a request to another"
    );
}

/// The counterpart: two endpoints holding clones of one `Concurrency` share
/// its cap, since a clone shares the slots rather than copying the limit.
#[tokio::test]
async fn clones_of_one_limit_share_its_cap() {
    let limit = Concurrency::new(one());
    let service = Router::<()>::new()
        .mount(kynos::routes![
            slow.intercept(limit.clone()),
            prompt.intercept(limit),
        ])
        .build(())
        .expect("a describable router");

    let (held, refused) = tokio::join!(get(&service, "/slow").call(), async {
        // Long enough for the first request to have taken the shared slot.
        tokio::time::sleep(Duration::from_millis(50)).await;
        get(&service, "/prompt").call().await
    });

    assert_eq!(held.status, StatusCode::NO_CONTENT);
    assert_eq!(
        refused.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "a clone counted against a cap of its own"
    );
}

/// A bounded queue absorbs a burst instead of shedding it.
///
/// The wait is not a declaration: the answer when it expires is the same 503,
/// and a delay is not a response. What it changes is which of the two a client
/// gets, and only where the deployment asked.
#[tokio::test]
async fn a_queued_request_waits_for_a_slot_rather_than_being_shed() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Concurrency::new(one()).queue_for(Duration::from_secs(2)))
        .build(())
        .expect("a describable router");

    let (held, queued) = tokio::join!(get(&service, "/slow").call(), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        get(&service, "/prompt").call().await
    });

    assert_eq!(held.status, StatusCode::NO_CONTENT);
    assert_eq!(
        queued.status,
        StatusCode::NO_CONTENT,
        "the second request had two seconds to wait for a slot that frees in well under one"
    );
}

/// A queue that expires still sheds, with the status it always had.
#[tokio::test]
async fn a_queue_that_expires_sheds_the_same_status() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Concurrency::new(one()).queue_for(Duration::from_millis(20)))
        .build(())
        .expect("a describable router");

    let (_held, shed) = tokio::join!(get(&service, "/slow").call(), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        get(&service, "/prompt").call().await
    });

    assert_eq!(shed.status, StatusCode::SERVICE_UNAVAILABLE);
}

/// A deployment that knows how long to wait can say so.
///
/// `AtCapacity` has always *described* a `Retry-After` and nothing could
/// produce one — the shape `assert_declared_responses_covered` exists to catch.
#[tokio::test]
async fn a_configured_retry_after_reaches_a_shed_response() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Concurrency::new(one()).retry_after(Duration::from_secs(5)))
        .build(())
        .expect("a describable router");

    let (_held, shed) = tokio::join!(get(&service, "/slow").call(), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        get(&service, "/prompt").call().await
    });

    assert_eq!(shed.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        shed.field(header::RETRY_AFTER.as_str()).as_deref(),
        Some("5")
    );
}

/// A sub-second delay rounds *up* to a whole second.
///
/// Truncated, it would be `Retry-After: 0`, telling the client to retry
/// immediately into the refusal it just received.
#[tokio::test]
async fn a_sub_second_retry_after_rounds_up_to_one() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Concurrency::new(one()).retry_after(Duration::from_millis(500)))
        .build(())
        .expect("a describable router");

    let (_held, shed) = tokio::join!(get(&service, "/slow").call(), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        get(&service, "/prompt").call().await
    });

    assert_eq!(shed.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        shed.field(header::RETRY_AFTER.as_str()).as_deref(),
        Some("1")
    );
}

/// The longest delay saturates at `u64::MAX` seconds rather than overflowing.
///
/// Rounding `Duration::MAX` up by one second overflows `u64`: a debug build
/// panics, and a release build wraps to `Retry-After: 0`.
#[tokio::test]
async fn the_longest_retry_after_saturates() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Concurrency::new(one()).retry_after(Duration::MAX))
        .build(())
        .expect("a describable router");

    let (_held, shed) = tokio::join!(get(&service, "/slow").call(), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        get(&service, "/prompt").call().await
    });

    assert_eq!(shed.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        shed.field(header::RETRY_AFTER.as_str()),
        Some(u64::MAX.to_string())
    );
}

/// A slot is released when the chain's future is dropped, not only when it
/// finishes.
///
/// The reason the permit is a guard rather than a counter pair: a client that
/// disconnects mid-request drops the future at an await point, and a slot that
/// leaked there would shrink the limit until the process restarted.
#[tokio::test]
async fn a_slot_is_released_when_a_request_is_abandoned() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Concurrency::new(one()))
        .build(())
        .expect("a describable router");

    // Abandon a request that has taken the only slot. Boxed rather than
    // `tokio::pin!`ed, because that macro shadows the binding with a
    // `Pin<&mut _>` and dropping *that* leaves the future alive to the end of
    // the scope — which is a test that passes for the wrong reason.
    {
        let mut abandoned = Box::pin(get(&service, "/slow").call());
        let started = tokio::time::timeout(Duration::from_millis(30), &mut abandoned).await;
        assert!(started.is_err(), "the request must still be in flight");
    }

    assert_eq!(
        get(&service, "/prompt").call().await.status,
        StatusCode::NO_CONTENT,
        "the abandoned request's slot was never released"
    );
}

// --- Timeout: answering with something else ------------------------------

/// What one service answers a timeout with instead of `TimedOut`.
///
/// 504 rather than 408 deliberately: it is a status `TimedOut` never sends, so
/// a client seeing it proves the substitute reached the wire, and a document
/// carrying it proves `STATUSES` was read off this type rather than off the
/// default.
struct TookTooLong {
    after: Duration,
}

impl From<Duration> for TookTooLong {
    fn from(after: Duration) -> Self {
        Self { after }
    }
}

impl kynos::response::IntoResponse for TookTooLong {
    fn into_response(self) -> kynos::http::Response {
        let mut response = kynos::http::Response::new(kynos::http::body::Body::from_bytes(
            bytes::Bytes::from(format!("gave up after {}ms", self.after.as_millis())),
        ));
        *response.status_mut() = StatusCode::GATEWAY_TIMEOUT;
        response
    }
}

impl kynos::response::Responses for TookTooLong {
    fn responses(registry: &mut kynos::schema::registry::Registry) -> kynos::openapi::Responses {
        let _ = registry;
        kynos::openapi::Responses::new().with(
            504,
            kynos::openapi::Response::new("the handler was abandoned"),
        )
    }
}

impl kynos::response::ShortCircuit for TookTooLong {
    const STATUSES: &'static [u16] = &[504];
}

/// A substituted response reaches the client, and the operation describes the
/// status *that* type declares rather than the default's.
#[tokio::test]
async fn a_substituted_timeout_response_reaches_the_client_and_the_document() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow, prompt])
        .intercept(Timeout::new(Duration::from_millis(20)).answer_with::<TookTooLong>())
        .build(())
        .expect("a describable router");

    let timed_out = get(&service, "/slow").call().await;
    assert_eq!(timed_out.status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(timed_out.text(), "gave up after 20ms");

    // The control: a handler inside the limit is untouched by the substitution.
    assert_eq!(
        get(&service, "/prompt").call().await.status,
        StatusCode::NO_CONTENT
    );

    let operation = service.openapi().paths.items["/slow"]
        .get
        .as_ref()
        .expect("the operation exists");

    assert!(
        operation.responses.responses.contains_key("504"),
        "the substituted type's status is what the operation describes"
    );
    assert!(
        !operation.responses.responses.contains_key("408"),
        "the default's status is described even though nothing can send it"
    );
}

/// The pass control for the substitution, and the guard on its inference.
///
/// `Timeout::new` has to keep resolving its response without a turbofish. A
/// default type parameter does not participate in inference from an associated
/// function, so declaring `new` on the generic type would break every existing
/// call site -- and would break it here, at compile time, rather than in a
/// visible assertion.
#[tokio::test]
async fn an_unsubstituted_timeout_still_answers_408() {
    let service = Router::<()>::new()
        .mount(kynos::routes![slow])
        .intercept(Timeout::new(Duration::from_millis(20)))
        .build(())
        .expect("a describable router");

    assert_eq!(
        get(&service, "/slow").call().await.status,
        StatusCode::REQUEST_TIMEOUT
    );
}

// --- BodyTimeout: what `Timeout` cannot see -------------------------------

/// A stream of `chunks` chunks, each arriving `gap` after the last.
///
/// One type covers every case here: a small gap is a healthy stream, a gap
/// longer than the test is a stalled one.
#[cfg(feature = "openapi32")]
struct Trickle {
    remaining: usize,
    gap: Duration,
    timer: std::pin::Pin<Box<tokio::time::Sleep>>,
}

#[cfg(feature = "openapi32")]
impl Trickle {
    fn new(chunks: usize, gap: Duration) -> Self {
        Self {
            remaining: chunks,
            gap,
            timer: Box::pin(tokio::time::sleep(gap)),
        }
    }
}

#[cfg(feature = "openapi32")]
impl futures_core::Stream for Trickle {
    type Item = Result<bytes::Bytes, std::convert::Infallible>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let this = self.get_mut();

        if this.remaining == 0 {
            return std::task::Poll::Ready(None);
        }

        std::task::ready!(this.timer.as_mut().poll(context));

        this.remaining -= 1;
        let next = tokio::time::Instant::now() + this.gap;
        this.timer.as_mut().reset(next);

        std::task::Poll::Ready(Some(Ok(bytes::Bytes::from_static(b"chunk"))))
    }
}

/// Reads a body to its end, reporting a failure instead of panicking on one.
///
/// The shared harness's `call` drains with `expect`, which is right everywhere
/// else: a body that fails is a defect. Here it is the assertion.
#[cfg(feature = "openapi32")]
async fn read_to_end(body: kynos::http::body::Body) -> Result<bytes::Bytes, String> {
    use http_body_util::BodyExt;

    body.collect()
        .await
        .map(http_body_util::Collected::to_bytes)
        .map_err(|error| error.to_string())
}

/// Drives one request and hands back the undrained body.
#[cfg(feature = "openapi32")]
async fn body_of<C: Send + Sync + 'static>(
    service: &kynos::router::service::Service<C>,
    target: &str,
) -> kynos::http::body::Body {
    let mut request = kynos::http::Request::new(kynos::http::body::Body::empty());
    *request.uri_mut() = target.parse().expect("a usable request target");

    service.call(request).await.into_body()
}

/// Ten chunks 5 ms apart, so about 50 ms in total: a healthy stream, an order
/// of magnitude inside the idle gap the cases below allow and comfortably past
/// the deadline one of them sets.
#[cfg(feature = "openapi32")]
#[kynos::get("/steady")]
async fn steady()
-> kynos::response::stream::binary::BinaryStream<Trickle, kynos::http::media::OctetStream> {
    kynos::response::stream::binary::BinaryStream::new(Trickle::new(10, Duration::from_millis(5)))
}

/// One chunk that never comes: the peer stopped producing.
#[cfg(feature = "openapi32")]
#[kynos::get("/stalled")]
async fn stalled()
-> kynos::response::stream::binary::BinaryStream<Trickle, kynos::http::media::OctetStream> {
    kynos::response::stream::binary::BinaryStream::new(Trickle::new(1, Duration::from_secs(30)))
}

/// The gap this exists for: `Timeout` returns when the *head* is ready, so a
/// stalled stream under one runs forever.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn an_idle_body_timeout_ends_a_stalled_stream() {
    let service = Router::<()>::new()
        .mount(kynos::routes![stalled])
        .intercept(kynos::middleware::limits::body_timeout::BodyTimeout::idle(
            Duration::from_millis(100),
        ))
        .build(())
        .expect("a describable router");

    let failure = http_body_util::BodyExt::collect(body_of(&service, "/stalled").await)
        .await
        .expect_err("a stalled body outlived its idle limit");

    // The failure is typed, so a caller can tell it from any other body error
    // and read back the limit it passed.
    let timed_out = failure
        .downcast_ref::<kynos::middleware::limits::body_timeout::BodyTimedOut>()
        .expect("the failure is the body timeout's own error");
    assert_eq!(timed_out.after(), Duration::from_millis(100));
    assert!(failure.to_string().contains("did not finish"), "{failure}");
}

/// The pass control: the same limit over a stream that keeps producing, which
/// differs in exactly the gap between frames.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn an_idle_body_timeout_leaves_a_steady_stream_alone() {
    let service = Router::<()>::new()
        .mount(kynos::routes![steady])
        .intercept(kynos::middleware::limits::body_timeout::BodyTimeout::idle(
            Duration::from_millis(100),
        ))
        .build(())
        .expect("a describable router");

    let delivered = read_to_end(body_of(&service, "/steady").await)
        .await
        .expect("a steady stream is inside its idle limit");

    // Ten chunks arrived whole: the timer reset on each rather than summing.
    assert_eq!(delivered.len(), "chunk".len() * 10);
}

/// The difference between the two constructors. `steady` runs about 50 ms and
/// survives `idle(100ms)` above, because no single gap reaches 100 ms. A deadline
/// does not care how steadily it arrives.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_deadline_ends_a_stream_that_is_still_producing() {
    let service = Router::<()>::new()
        .mount(kynos::routes![steady])
        .intercept(
            kynos::middleware::limits::body_timeout::BodyTimeout::deadline(Duration::from_millis(
                20,
            )),
        )
        .build(())
        .expect("a describable router");

    let failure = read_to_end(body_of(&service, "/steady").await)
        .await
        .expect_err("a deadline ends a body however steadily it arrives");

    assert!(failure.contains("did not finish"), "{failure}");
}

/// A body limit describes nothing, because there is nothing left to describe:
/// the status and the headers went out before the timer could run.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_body_timeout_declares_no_status() {
    let bounded = Router::<()>::new()
        .mount(kynos::routes![steady])
        .intercept(kynos::middleware::limits::body_timeout::BodyTimeout::idle(
            Duration::from_millis(100),
        ))
        .build(())
        .expect("a describable router");

    let plain = Router::<()>::new()
        .mount(kynos::routes![steady])
        .build(())
        .expect("a describable router");

    let described = |service: &kynos::router::service::Service<()>| {
        let mut statuses: Vec<String> = service.openapi().paths.items["/steady"]
            .get
            .as_ref()
            .expect("the operation exists")
            .responses
            .responses
            .keys()
            .cloned()
            .collect();
        statuses.sort();
        statuses
    };

    assert_eq!(described(&bounded), described(&plain));
}

/// A body of a length known before it is sent.
#[kynos::get("/fixed")]
async fn fixed() -> kynos::extract::body::text::Text {
    kynos::extract::body::text::Text("eleven octs".to_owned())
}

/// The bound changes when a body may end and nothing else about it. The length
/// a body declares passes through, because a driver frames the response by it;
/// so does whether it has already ended, because that is how a delivery is told
/// from an interruption once the body is dropped.
#[tokio::test]
async fn a_body_timeout_keeps_the_length_and_the_end_its_body_declares() {
    use hyper::body::Body as _;

    let service = Router::<()>::new()
        .mount(kynos::routes![fixed, prompt])
        .intercept(BodyTimeout::deadline(Duration::from_secs(30)))
        .build(())
        .expect("a describable router");
    let body = |target: &'static str| {
        let mut request = kynos::http::Request::new(kynos::http::body::Body::empty());
        *request.uri_mut() = target.parse().expect("a usable request target");
        let response = service.call(request);
        async { response.await.into_body() }
    };

    let fixed = body("/fixed").await;
    assert_eq!(fixed.size_hint().exact(), Some(11));
    assert!(!fixed.is_end_stream());

    assert!(body("/prompt").await.is_end_stream());
}

/// An event stream with nothing to say until long after any window below.
#[cfg(all(feature = "openapi32", feature = "json"))]
struct Silent {
    timer: std::pin::Pin<Box<tokio::time::Sleep>>,
}

#[cfg(all(feature = "openapi32", feature = "json"))]
impl futures_core::Stream for Silent {
    type Item = Result<kynos::response::stream::sse::Event<String>, std::convert::Infallible>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        // Pending until the timer, which is far outside the window below: an
        // application with nothing to say, so every frame the client sees is a
        // keep-alive.
        std::task::ready!(self.get_mut().timer.as_mut().poll(context));

        std::task::Poll::Ready(None)
    }
}

#[cfg(all(feature = "openapi32", feature = "json"))]
#[kynos::get("/heartbeat")]
async fn heartbeat() -> kynos::response::stream::sse::Sse<Silent> {
    kynos::response::stream::sse::Sse::new(Silent {
        timer: Box::pin(tokio::time::sleep(Duration::from_secs(30))),
    })
    .keep_alive(kynos::response::stream::sse::KeepAlive::new().interval(Duration::from_millis(5)))
}

/// A keep-alive is a real frame, so it restarts an idle clock exactly as an
/// event does.
///
/// Asserted as "still running when the window closed": the outer timeout
/// elapsing is the evidence, because a body that had tripped its idle limit
/// would have returned an error long before.
#[cfg(all(feature = "openapi32", feature = "json"))]
#[tokio::test]
async fn a_keep_alive_frame_resets_an_idle_body_timeout() {
    let idle = Duration::from_millis(100);
    let service = Router::<()>::new()
        .mount(kynos::routes![heartbeat])
        .intercept(kynos::middleware::limits::body_timeout::BodyTimeout::idle(
            idle,
        ))
        .build(())
        .expect("a describable router");

    let outcome = tokio::time::timeout(
        Duration::from_millis(400),
        read_to_end(body_of(&service, "/heartbeat").await),
    )
    .await;

    assert!(
        outcome.is_err(),
        "an event stream sending keep-alives every 5 ms tripped a {idle:?} idle \
         limit: {outcome:?}"
    );
}

/// The other direction `docs/middleware.md` claims: keep-alives restart no
/// deadline, so the same event stream is ended once the deadline passes
/// although its connection is demonstrably alive.
#[cfg(all(feature = "openapi32", feature = "json"))]
#[tokio::test]
async fn a_deadline_ends_an_event_stream_its_keep_alives_hold_open() {
    let service = Router::<()>::new()
        .mount(kynos::routes![heartbeat])
        .intercept(
            kynos::middleware::limits::body_timeout::BodyTimeout::deadline(Duration::from_millis(
                100,
            )),
        )
        .build(())
        .expect("a describable router");

    let failure = tokio::time::timeout(
        Duration::from_secs(10),
        http_body_util::BodyExt::collect(body_of(&service, "/heartbeat").await),
    )
    .await
    .expect("the deadline ended the stream long before the window closed")
    .expect_err("an event stream held open by keep-alives outlived its deadline");

    let timed_out = failure
        .downcast_ref::<kynos::middleware::limits::body_timeout::BodyTimedOut>()
        .expect("the failure is the body timeout's own error");
    assert_eq!(timed_out.after(), Duration::from_millis(100));
    assert_eq!(
        failure.to_string(),
        "the response body did not finish within 100ms"
    );
}

/// Counts how a body ended, which is the only way a timed-out one is visible.
#[cfg(feature = "openapi32")]
struct EndCounts {
    responses: std::sync::atomic::AtomicUsize,
    disconnects: std::sync::atomic::AtomicUsize,
}

#[cfg(feature = "openapi32")]
struct CountingEnds(std::sync::Arc<EndCounts>);

#[cfg(feature = "openapi32")]
impl kynos::middleware::Observer<()> for CountingEnds {
    fn on_request(
        &self,
        _: &kynos::http::Request,
        _: Option<kynos::router::operation::Route<'_>>,
        (): &(),
    ) {
    }

    fn on_response(&self, _: &kynos::middleware::Exchange<'_>, (): &()) {
        self.0
            .responses
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    fn on_disconnect(&self, _: Option<kynos::router::operation::Route<'_>>, _: Duration, (): &()) {
        self.0
            .disconnects
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A body the timer destroyed is reported as interrupted, not as delivered.
///
/// The one event this interceptor exists to produce is also the one an operator
/// has to be able to see. `Watched` decides `Complete` against `Interrupted` by
/// asking the body whether it ended, so a `Bounded` that answered "yes" once
/// its timer had fired would count every killed response as a success and
/// `on_disconnect` would never fire. Nothing else in this suite can see that:
/// the wire behaviour is identical either way.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_body_the_timer_ended_is_reported_as_interrupted() {
    let counts = std::sync::Arc::new(EndCounts {
        responses: std::sync::atomic::AtomicUsize::new(0),
        disconnects: std::sync::atomic::AtomicUsize::new(0),
    });

    let service = Router::<()>::new()
        .mount(kynos::routes![stalled])
        .observe(CountingEnds(std::sync::Arc::clone(&counts)))
        .intercept(kynos::middleware::limits::body_timeout::BodyTimeout::idle(
            Duration::from_millis(100),
        ))
        .build(())
        .expect("a describable router");

    let body = body_of(&service, "/stalled").await;
    read_to_end(body)
        .await
        .expect_err("a stalled body outlived its idle limit");

    assert_eq!(
        counts.responses.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(
        counts.disconnects.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "a response the body timer destroyed was reported as delivered"
    );
}

/// The pass control: a body that really did end reports no disconnect, so the
/// assertion above is about the timer rather than about every response.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_body_that_finished_is_not_reported_as_interrupted() {
    let counts = std::sync::Arc::new(EndCounts {
        responses: std::sync::atomic::AtomicUsize::new(0),
        disconnects: std::sync::atomic::AtomicUsize::new(0),
    });

    let service = Router::<()>::new()
        .mount(kynos::routes![steady])
        .observe(CountingEnds(std::sync::Arc::clone(&counts)))
        .intercept(kynos::middleware::limits::body_timeout::BodyTimeout::idle(
            Duration::from_millis(200),
        ))
        .build(())
        .expect("a describable router");

    let body = body_of(&service, "/steady").await;
    read_to_end(body).await.expect("a steady stream completes");

    assert_eq!(
        counts.responses.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(
        counts.disconnects.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

/// The same report through `Compression`, which re-encodes a body of unknown
/// length as it streams and so stands between `Watched` and the body that
/// ended. Whether that body ended is a question it has to answer truthfully
/// too when this timer destroyed it. A producer that failed with no limit
/// mounted is `Compression`'s property alone, and is asserted in
/// `middleware.rs`.
#[cfg(all(feature = "openapi32", feature = "compression"))]
mod beneath_compression {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use kynos::{
        Router,
        http::{Request, body::Body, header},
        middleware::{compression::Compression, limits::body_timeout::BodyTimeout},
        router::service::Service,
    };

    use super::{CountingEnds, EndCounts, read_to_end, stalled, steady};

    /// Serves `target` gzip-encoded, reads the body to its end or its first
    /// error, and hands back the outcome with the disconnects observed.
    async fn ended(service: &Service<()>, counts: &EndCounts, target: &str) -> (bool, usize) {
        let mut request = Request::new(Body::empty());
        *request.uri_mut() = target.parse().expect("a usable request target");
        request.headers_mut().insert(
            header::ACCEPT_ENCODING,
            header::HeaderValue::from_static("gzip"),
        );

        let response = service.call(request).await;

        // Otherwise the case below is about the uncompressed path, which the
        // cases above already cover.
        assert_eq!(
            response.headers().get(header::CONTENT_ENCODING),
            Some(&header::HeaderValue::from_static("gzip"))
        );

        let finished = read_to_end(response.into_body()).await.is_ok();

        assert_eq!(counts.responses.load(Ordering::SeqCst), 1);

        (finished, counts.disconnects.load(Ordering::SeqCst))
    }

    fn counts() -> Arc<EndCounts> {
        Arc::new(EndCounts {
            responses: AtomicUsize::new(0),
            disconnects: AtomicUsize::new(0),
        })
    }

    /// `BodyTimeout` beneath `Compression`: the timer's error comes out
    /// through the encoder, and the killed response is still not delivered.
    #[tokio::test]
    async fn a_body_the_timer_ended_is_reported_as_interrupted() {
        let counts = counts();
        let service = Router::<()>::new()
            .mount(kynos::routes![stalled])
            .observe(CountingEnds(Arc::clone(&counts)))
            .intercept(Compression::new())
            .intercept(BodyTimeout::idle(Duration::from_millis(100)))
            .build(())
            .expect("a describable router");

        let (finished, disconnects) = ended(&service, &counts, "/stalled").await;

        assert!(!finished, "a stalled body outlived its idle limit");
        assert_eq!(
            disconnects, 1,
            "a compressed response the body timer destroyed was reported as delivered"
        );
    }

    /// The pass control: an encoded body that finished reports no disconnect.
    #[tokio::test]
    async fn a_body_that_finished_is_not_reported_as_interrupted() {
        let counts = counts();
        let service = Router::<()>::new()
            .mount(kynos::routes![steady])
            .observe(CountingEnds(Arc::clone(&counts)))
            .intercept(Compression::new())
            .intercept(BodyTimeout::idle(Duration::from_millis(200)))
            .build(())
            .expect("a describable router");

        let (finished, disconnects) = ended(&service, &counts, "/steady").await;

        assert!(finished, "a steady stream did not complete");
        assert_eq!(disconnects, 0);
    }
}

// --- The problem type a limit's refusal names -----------------------------

/// The type this fixture's 413 publishes.
///
/// A marker rather than a value: what an interceptor declares is read from its
/// associated types, so a URI chosen per request would reach the wire and leave
/// the description saying `about:blank` about it.
struct TooLarge;

impl ProblemType for TooLarge {
    const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/payload-too-large");
}

/// The URI a named limit publishes reaches the wire *and* the declaration.
///
/// Both halves from one mounted limit, because the failure this closes is the
/// two disagreeing — and the declaration is a narrowed schema rather than an
/// example, which is what makes `assert_conformance` able to see the
/// disagreement at all.
#[tokio::test]
async fn a_named_body_limit_publishes_one_type_on_both_halves() {
    const URI: &str = "https://errors.example.com/payload-too-large";

    let service = support::router()
        .intercept(BodySize::new(16).problem_type::<TooLarge>())
        .build(App::new())
        .expect("a describable router");

    let reply = support::post(&service, "/users")
        .json(&User {
            id: 1,
            name: "a name comfortably longer than sixteen bytes".to_owned(),
        })
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.json()["type"], URI);

    let declared = serde_json::to_value(service.openapi()).expect("a serializable document");

    // An operation reading no body declares no 413 at all, the limit's or
    // the default cap's.
    assert!(
        declared["paths"]["/users/{id}"]["delete"]["responses"]
            .get("413")
            .is_none(),
        "{declared}"
    );

    // One reading a body declares the limit's 413 alone: the limit replaces
    // the cap its body extractor refuses past, so that extractor's
    // `about:blank` 413 is never sent beneath it.
    assert_eq!(narrowed_type(&declared, "/users", "post", 413), URI);
}

/// A named limit's 413 replaces the body extractor's at every scope it is
/// mounted at, an endpoint's own included, since each one replaces the cap
/// that extractor reads under.
#[test]
fn a_named_body_limit_replaces_the_default_413_at_every_scope() {
    let limit = || BodySize::new(4096).problem_type::<TooLarge>();

    for (scope, document) in [
        ("router", support::router().intercept(limit()).openapi()),
        (
            "group",
            Router::<App>::new()
                .group(
                    kynos::router::group::Group::new("/")
                        .intercept(limit())
                        .mount(kynos::routes![create_user]),
                )
                .openapi(),
        ),
        (
            "endpoint",
            Router::<App>::new()
                .mount(kynos::routes![create_user.intercept(limit())])
                .openapi(),
        ),
    ] {
        let document = serde_json::to_value(document.expect("a describable router"))
            .expect("a serializable document");

        assert_eq!(
            narrowed_type(&document, "/users", "post", 413),
            "https://errors.example.com/payload-too-large",
            "{scope}"
        );
    }
}

/// Naming nothing declares and sends `about:blank`, which is what every
/// existing mount already carried on the wire.
///
/// The pass control for the case above, and the assertion that the default
/// narrows rather than referring to the shared component: a bare `$ref` admits
/// every problem document the service can produce.
#[tokio::test]
async fn an_unnamed_body_limit_publishes_about_blank_on_both_halves() {
    let service = support::router()
        .intercept(BodySize::new(16))
        .build(App::new())
        .expect("a describable router");

    let reply = support::post(&service, "/users")
        .json(&User {
            id: 1,
            name: "a name comfortably longer than sixteen bytes".to_owned(),
        })
        .call()
        .await;

    assert_eq!(reply.json()["type"], "about:blank");

    let declared = serde_json::to_value(service.openapi()).expect("a serializable document");

    assert_eq!(
        narrowed_type(&declared, "/users", "post", 413),
        "about:blank"
    );
}

/// A refusal compares by what it reports and never by the problem type it
/// names, so a marker that implements nothing beyond `ProblemType`, as
/// `TooLarge` does, still yields a refusal a caller can compare.
#[test]
fn a_refusal_compares_by_what_it_reports() {
    assert_eq!(
        BodySizeExceeded::<TooLarge>::new(16),
        BodySizeExceeded::new(16)
    );
    assert_ne!(
        BodySizeExceeded::<TooLarge>::new(16),
        BodySizeExceeded::new(17)
    );

    let after = Duration::from_millis(20);
    assert_eq!(TimedOut::<TooLarge>::new(after), TimedOut::new(after));
    assert_ne!(TimedOut::<TooLarge>::new(after), TimedOut::new(after * 2));

    let retry = Some(Duration::from_secs(1));
    assert_eq!(AtCapacity::<TooLarge>::new(retry), AtCapacity::new(retry));
    assert_ne!(AtCapacity::<TooLarge>::new(retry), AtCapacity::new(None));
}

/// The one URI an operation's declared problem response narrows `type` to.
///
/// The shape a single-branch narrowing takes: the shared component, and one
/// object fixing `type` to a `const`.
fn narrowed_type<'a>(
    document: &'a serde_json::Value,
    path: &str,
    method: &str,
    status: u16,
) -> &'a str {
    let schema = &document["paths"][path][method]["responses"][status.to_string()]["content"]["application/problem+json"]
        ["schema"];

    schema["allOf"][1]["properties"]["type"]["const"]
        .as_str()
        .unwrap_or_else(|| panic!("the declared {status} does not narrow `type`: {schema}"))
}
