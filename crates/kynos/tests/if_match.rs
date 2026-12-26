//! `If-Match` evaluated by a handler: the group it reads, and the 412 it
//! refuses with.
//!
//! One reason: RFC 9110 section 13.1.1 leaves the condition to the handler,
//! which alone knows the current representation, so whether a request's
//! field reaches it, and whether the 412 is declared on exactly the
//! operations that can send it, is a property of the path from argument to
//! wire and description that no unit test of either end sees.

#![cfg(all(
    feature = "macros",
    feature = "json",
    feature = "test-util",
    feature = "openapi31"
))]

use kynos::{
    ApiError, Router,
    error::{precondition::PreconditionFailed, problem::ProblemType},
    extract::params::header::Headers,
    http::{etag::ETag, if_match::IfMatch},
    response::status::NoContent,
    test::TestClient,
};
use serde_json::Value;

/// The tag the document's current representation carries.
const CURRENT: &str = "v2";

/// Replaces the document, where the client's copy is the current one.
#[kynos::put("/document")]
async fn replace(Headers(condition): Headers<IfMatch>) -> Result<NoContent, PreconditionFailed> {
    if condition.holds(Some(&ETag::strong(CURRENT))) {
        Ok(NoContent)
    } else {
        Err(PreconditionFailed::new())
    }
}

/// Reads the document, which evaluates no precondition.
#[kynos::get("/document")]
async fn read() -> NoContent {
    NoContent
}

/// Creates a draft, which has no current representation yet.
#[kynos::put("/draft")]
async fn create(Headers(condition): Headers<IfMatch>) -> Result<NoContent, PreconditionFailed> {
    if condition.holds(None) {
        Ok(NoContent)
    } else {
        Err(PreconditionFailed::new())
    }
}

/// The application's own type for a write against a stale copy.
struct StaleWrite;

impl ProblemType for StaleWrite {
    const TYPE_URI: Option<&'static str> = Some("urn:test:problem:stale-write");
}

/// An operation's error holding the 412 beside nothing else.
#[derive(Debug, ApiError)]
#[problem(transparent)]
enum RenameError {
    Stale(PreconditionFailed<StaleWrite>),
}

/// Renames the document, refusing a stale copy through its own error type.
#[kynos::put("/document/name")]
async fn rename(Headers(condition): Headers<IfMatch>) -> Result<NoContent, RenameError> {
    if condition.holds(Some(&ETag::strong(CURRENT))) {
        Ok(NoContent)
    } else {
        Err(RenameError::Stale(PreconditionFailed::new()))
    }
}

/// Edits a note whose tag names its row version, so it is weak and the
/// handler compares the listed versions itself.
#[kynos::put("/note")]
async fn edit(Headers(condition): Headers<IfMatch>) -> Result<NoContent, PreconditionFailed> {
    if !condition.is_present()
        || condition.is_any()
        || condition.tags().any(|tag| tag.value == CURRENT)
    {
        Ok(NoContent)
    } else {
        Err(PreconditionFailed::new())
    }
}

/// The client over every operation here, and the document it serves.
fn serving() -> (TestClient<()>, Value) {
    let service = Router::<()>::new()
        .mount(kynos::routes![replace, read, create, rename, edit])
        .build(())
        .expect("a buildable router");
    let document = serde_json::to_value(service.openapi()).expect("a document serializes");
    (TestClient::new(service), document)
}

/// The tag the client holds decides the write: the current one, `*`, or no
/// condition proceeds; another tag, or the current one weak, is a 412
/// problem.
#[tokio::test]
async fn the_condition_decides_whether_the_write_proceeds() {
    let (client, _) = serving();

    for (condition, status) in [
        (Some(r#""v2""#), 204),
        (Some(r#""v1", "v2""#), 204),
        (Some("*"), 204),
        (None, 204),
        (Some(r#""v1""#), 412),
        (Some(r#"W/"v2""#), 412),
    ] {
        let request = client.put("/document");
        let request = match condition {
            Some(condition) => request.header("if-match", condition),
            None => request,
        };
        let reply = request.send().await;

        reply.assert_status(status);
        if status == 412 {
            let problem: Value = reply.json();
            assert_eq!(problem["status"], 412, "{condition:?}: {problem}");
            assert_eq!(problem["type"], "about:blank", "{condition:?}: {problem}");
            assert_eq!(
                problem["title"], "Precondition Failed",
                "{condition:?}: {problem}"
            );
        }
    }

    client.assert_conformance();
}

/// A handler reading the listed tags accepts the weak one `holds` refuses,
/// still refuses another version, and does not mistake a field naming no tag
/// for no condition.
#[tokio::test]
async fn a_handler_comparing_the_listed_tags_accepts_a_weak_one() {
    let (client, _) = serving();

    for (condition, status) in [
        (Some(r#"W/"v2""#), 204),
        (Some(r#"W/"v1", W/"v2""#), 204),
        (Some("*"), 204),
        (None, 204),
        (Some(r#"W/"v1""#), 412),
        (Some("v2"), 412),
    ] {
        let request = client.put("/note");
        let request = match condition {
            Some(condition) => request.header("if-match", condition),
            None => request,
        };

        request.send().await.assert_status(status);
    }

    client.assert_conformance();
}

/// `*` asks that a current representation exist, so it refuses a write to a
/// resource that has none, which no condition at all does not.
#[tokio::test]
async fn the_wildcard_refuses_a_resource_with_no_representation() {
    let (client, _) = serving();

    client
        .put("/draft")
        .header("if-match", "*")
        .send()
        .await
        .assert_status(412);
    client.put("/draft").send().await.assert_status(204);

    client.assert_conformance();
}

/// The field and the 412 are declared on the operations that read and refuse
/// with them, and not on the one beside them that does neither. Reading the
/// field never refuses, so the argument declares no 400 beside them.
#[tokio::test]
async fn the_field_and_the_412_are_declared_where_they_are_used() {
    let (_, document) = serving();

    let replace = &document["paths"]["/document"]["put"];
    assert_eq!(replace["parameters"][0]["name"], "If-Match", "{replace}");
    assert_eq!(replace["parameters"][0]["in"], "header", "{replace}");
    assert!(replace["responses"]["412"].is_object(), "{replace}");
    assert!(replace["responses"]["400"].is_null(), "{replace}");

    let read = &document["paths"]["/document"]["get"];
    assert!(read["parameters"].is_null(), "{read}");
    assert!(read["responses"]["412"].is_null(), "{read}");
}

/// An `ApiError` holding the 412 transparently answers and declares it under
/// the type it names.
#[tokio::test]
async fn an_error_holding_the_412_answers_with_its_type() {
    let (client, document) = serving();

    let reply = client
        .put("/document/name")
        .header("if-match", r#""v1""#)
        .send()
        .await;

    reply.assert_status(412);
    let problem: Value = reply.json();
    assert_eq!(problem["type"], "urn:test:problem:stale-write", "{problem}");

    let declared = &document["paths"]["/document/name"]["put"]["responses"]["412"];
    assert!(
        declared
            .to_string()
            .contains("urn:test:problem:stale-write"),
        "{declared}"
    );

    client.assert_conformance();
}
