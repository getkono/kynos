//! A service checked against its own description.
//!
//! The runnable form of [`examples/testing.rs`](../examples/testing.rs), and
//! the one integration test that asserts something no other kind of test can:
//! that the responses a suite actually observed match what the emitted document
//! promises.
//!
//! Both directions run. `every_declared_response_is_exercised` was once
//! `#[ignore]`d for a declaration this fixture could not exercise: every body
//! extractor promised a 413 through `BodyRejection` that only
//! `middleware::limits` produced. The 413 is declared again now because every
//! buffering extractor enforces a default cap, so the promise is kept and the
//! test exercises it — the fix for a promise nothing can keep is to keep it or
//! stop making it, never to stop asking.

#![cfg(all(feature = "macros", feature = "json", feature = "test-util"))]

use kynos::{
    http::StatusCode,
    openapi::{RefOr, Response, StatusPattern},
    prelude::*,
    router::service::Service,
    test::{Coverage, Exemptions, TestClient},
};
use serde::{Deserialize, Serialize};

/// A user of the service.
#[derive(Schema, Serialize, Deserialize)]
struct User {
    id: u64,
    name: String,
}

/// What `/users/{id}` captures.
#[allow(dead_code)]
#[derive(Schema, PathParams)]
struct UserPath {
    id: u64,
}

/// What creating a user can fail with.
#[allow(dead_code)]
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum StoreError {
    #[error("that name is already taken")]
    #[problem(status = 409, type = "https://errors.example.com/name-taken")]
    NameTaken,
}

/// Fetches one user.
#[kynos::get("/users/{id}")]
async fn get_user(Path(path): Path<UserPath>) -> Json<User> {
    Json(User {
        id: path.id,
        name: "Ada Lovelace".to_owned(),
    })
}

/// Creates a user.
#[kynos::post("/users")]
async fn create_user(Json(user): Json<User>) -> Result<Created<Json<User>>, StoreError> {
    if user.name == "taken" {
        return Err(StoreError::NameTaken);
    }

    Ok(Created::at(
        get_user::relative_uri(UserPath { id: user.id }),
        Json(user),
    ))
}

fn service() -> kynos::Result<Service<()>> {
    Router::<()>::new()
        .mount(kynos::routes![get_user, create_user])
        .build(())
}

/// Every response this test produced is one the description declares.
///
/// The assertion checks each observed response against the `Responses` entry
/// for its operation and status: that the status is declared at all, that the
/// body validates against the declared schema, and that every declared required
/// header was sent.
#[tokio::test]
async fn observed_responses_match_the_description() {
    let client = TestClient::new(service().expect("a describable router"));

    client
        .get("/users/42")
        .send()
        .await
        .assert_status(StatusCode::OK);

    // No `head` is declared: the router answers from `get`, and the harness
    // reads the exchange against it.
    client
        .head("/users/42")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client.assert_conformance();
}

/// The failing direction: every response the description does not declare is
/// reported, each on its own line under one count.
///
/// Two failures rather than one, so the count's plural and the join between
/// lines are pinned along with each reason.
#[tokio::test]
#[should_panic(expected = "2 responses did not conform to the description:\n  \
                           GET /nowhere -> 404: no declared path matches this request\n  \
                           POST /users/42 -> 405: `/users/{id}` declares no `POST` operation")]
async fn an_undeclared_response_fails_conformance() {
    let client = TestClient::new(service().expect("a describable router"));

    client
        .get("/nowhere")
        .send()
        .await
        .assert_status(StatusCode::NOT_FOUND);

    client
        .post("/users/42")
        .send()
        .await
        .assert_status(StatusCode::METHOD_NOT_ALLOWED);

    client.assert_conformance();
}

/// A HEAD answered by a `get` exercises none of that operation's responses: its
/// content is never observed, so it cannot stand in for the GET exchange a
/// declared response describes.
#[tokio::test]
#[should_panic(expected = "GET /users/{id} -> 200")]
async fn a_head_exercises_none_of_the_get_responses() {
    let client = TestClient::new(service().expect("a describable router"));

    client
        .head("/users/42")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client.assert_declared_responses_covered();
}

/// Every response the description declares was produced at least once.
///
/// Coverage over the contract rather than over the code. This is the assertion
/// that finds the 409 a description promises and no test has ever exercised —
/// a gap line coverage cannot see, because the promise lives in the document.
///
/// The clock is paused, so the stalled body's idle timeout costs no real time.
#[tokio::test(start_paused = true)]
async fn every_declared_response_is_exercised() {
    let client = TestClient::new(service().expect("a describable router"));

    exercise_reads(&client).await;
    exercise_writes(&client).await;

    client.assert_declared_responses_covered();
}

/// Every response `GET /users/{id}` declares.
async fn exercise_reads(client: &TestClient<()>) {
    client
        .get("/users/42")
        .send()
        .await
        .assert_status(StatusCode::OK);

    client
        .get("/users/not-a-number")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);
}

/// Every response `POST /users` declares.
async fn exercise_writes(client: &TestClient<()>) {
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
        .post("/users")
        .json(&User {
            id: 2,
            name: "taken".to_owned(),
        })
        .send()
        .await
        .assert_status(StatusCode::CONFLICT)
        .assert_problem_type("https://errors.example.com/name-taken");

    // An empty body ends before any value begins, which is a syntax error
    // rather than a schema one.
    client
        .post("/users")
        .header("content-type", "application/json")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);

    client
        .post("/users")
        .header("content-type", "text/plain")
        .send()
        .await
        .assert_status(StatusCode::UNSUPPORTED_MEDIA_TYPE);

    client
        .post("/users")
        .json(&serde_json::json!({ "id": "one", "name": 1 }))
        .send()
        .await
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);

    // No limit is mounted, so this is the default cap every buffering body
    // extractor applies, and the 413 `BodyRejection` declares for it.
    client
        .post("/users")
        .json(&User {
            id: 3,
            name: "n".repeat(2 * 1024 * 1024),
        })
        .send()
        .await
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);

    // A body that stops part-way is answered with the 408 `BodyRejection`
    // declares, once a served body's idle timeout passes.
    #[cfg(feature = "server")]
    client
        .post("/users")
        .body_stream(
            "application/json",
            Stalls(Some(b"{\"id\": 1, ".as_slice().into())),
        )
        .send()
        .await
        .assert_status(StatusCode::REQUEST_TIMEOUT);
}

/// Yields its one chunk, then waits for good.
#[cfg(feature = "server")]
struct Stalls(Option<bytes::Bytes>);

#[cfg(feature = "server")]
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

/// Responses exercised through two clients are covered by the two together,
/// for a description no one client's service can produce all of.
#[tokio::test(start_paused = true)]
async fn coverage_shared_by_two_clients_covers_what_both_exercised() {
    let coverage = Coverage::new();
    let reads = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);
    let writes = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);

    exercise_reads(&reads).await;
    exercise_writes(&writes).await;

    // The document either client serves, which describes both.
    coverage.assert_declared_responses_covered(writes.openapi());
}

/// A coverage bound to its document is asserted with no argument, and each
/// clone of it is the same record: what clients built over two clones
/// exercised covers the description together.
#[tokio::test(start_paused = true)]
async fn clones_of_a_bound_coverage_cover_its_document_together() {
    let document = service().expect("a describable router").openapi().clone();
    let coverage = Coverage::for_document(document);
    let reads =
        TestClient::new(service().expect("a describable router")).with_coverage(&coverage.clone());
    let writes =
        TestClient::new(service().expect("a describable router")).with_coverage(&coverage.clone());

    exercise_reads(&reads).await;
    exercise_writes(&writes).await;

    coverage.assert_covered();
}

/// A bound coverage is asserted against the document it was built for, so
/// what no clone's client exercised is reported missing, and only that.
#[tokio::test(start_paused = true)]
#[cfg_attr(
    feature = "server",
    should_panic(expected = "7 responses declared but never exercised:\n  \
                             POST /users -> 400\n  POST /users -> 413\n  \
                             POST /users -> 415\n  POST /users -> 422\n  \
                             POST /users -> 201\n  POST /users -> 409\n  \
                             POST /users -> 408")
)]
#[cfg_attr(
    not(feature = "server"),
    should_panic(expected = "6 responses declared but never exercised:\n  \
                             POST /users -> 400\n  POST /users -> 413\n  \
                             POST /users -> 415\n  POST /users -> 422\n  \
                             POST /users -> 201\n  POST /users -> 409")
)]
async fn a_bound_coverage_reports_what_its_document_declares_and_nobody_exercised() {
    let document = service().expect("a describable router").openapi().clone();
    let coverage = Coverage::for_document(std::sync::Arc::new(document));
    let reads =
        TestClient::new(service().expect("a describable router")).with_coverage(&coverage.clone());

    exercise_reads(&reads).await;

    coverage.assert_covered();
}

/// A coverage built with no document has nothing for `assert_covered` to
/// assert against, which is refused rather than passed vacuously.
#[test]
#[should_panic(expected = "a Coverage built without a document has nothing to assert against")]
fn an_unbound_coverage_refuses_to_assert_covered() {
    Coverage::new().assert_covered();
}

/// A predicate scopes coverage to the operations it selects: the reads alone
/// cover `GET /users/{id}`, whatever `POST /users` declares, whether the
/// document is the bound one or named.
#[tokio::test]
async fn a_scoped_coverage_asks_only_of_the_operations_it_selects() {
    let document = service().expect("a describable router").openapi().clone();
    let coverage = Coverage::for_document(document.clone());
    let reads = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);

    exercise_reads(&reads).await;

    coverage.assert_covered_where(|op| op.method == "GET");
    coverage
        .assert_declared_responses_covered_where(&document, |op| op.path == Some("/users/{id}"));
}

/// What a selected operation declares and nobody exercised is reported, and
/// nothing of the operations the predicate left out.
#[test]
#[should_panic(expected = "2 responses declared but never exercised:\n  \
                           GET /users/{id} -> 400\n  GET /users/{id} -> 200")]
fn a_scoped_coverage_reports_only_what_its_operations_declare() {
    let document = service().expect("a describable router").openapi().clone();

    Coverage::for_document(document).assert_covered_where(|op| op.method == "GET");
}

/// A predicate selecting nothing, as a misspelt tag does, would assert
/// nothing, which is refused rather than passed vacuously.
#[test]
#[should_panic(expected = "the predicate selects no operation under the description's `paths`")]
fn a_predicate_selecting_no_operation_is_refused() {
    let document = service().expect("a describable router").openapi().clone();

    Coverage::new().assert_declared_responses_covered_where(&document, |op| {
        op.operation.tags.iter().any(|tag| tag == "lsits")
    });
}

/// A coverage bound to the fixture's document, with every response but
/// `POST /users`'s 409 recorded by hand.
fn coverage_without_the_conflict() -> Coverage {
    let coverage =
        Coverage::for_document(service().expect("a describable router").openapi().clone());
    let written = [201, 400, 413, 415, 422];
    #[cfg(feature = "server")]
    let written = [written.as_slice(), &[408]].concat();
    for status in written {
        let status = StatusCode::from_u16(status).expect("a status code");
        coverage.record(&kynos::http::Method::POST, "/users", status);
    }
    for status in [StatusCode::OK, StatusCode::BAD_REQUEST] {
        coverage.record(&kynos::http::Method::GET, "/users/1", status);
    }
    coverage
}

/// An exempted response needs no exchange, against the bound document or a
/// named one, whichever way its method and status are written.
#[test]
fn an_exempted_response_needs_no_exchange() {
    let coverage = coverage_without_the_conflict();
    let document = service().expect("a describable router").openapi().clone();

    coverage.assert_covered_except(&Exemptions::new().except(
        "POST",
        "/users",
        409,
        "the store never holds a name twice",
    ));
    coverage.assert_declared_responses_covered_except(
        &document,
        &Exemptions::new().except(
            kynos::http::Method::POST,
            "/users",
            StatusCode::CONFLICT,
            "the store never holds a name twice",
        ),
    );
}

/// A range and `default` are exempted by the key the document writes, the
/// first by its `StatusPattern` and the second by its text.
#[test]
fn a_range_and_the_default_are_exempted_by_their_keys() {
    let mut document = service().expect("a describable router").openapi().clone();
    let responses = &mut document
        .paths
        .items
        .get_mut("/users/{id}")
        .and_then(|item| item.operation_mut(kynos::openapi::Method::Get))
        .expect("the fixture declares `GET /users/{id}`")
        .responses;
    *responses = std::mem::take(responses)
        .with_pattern(
            StatusPattern::ServerError,
            RefOr::Item(Response::new("A failure upstream.")),
        )
        .with_default(Response::new("Anything else."));

    coverage_without_the_conflict().assert_declared_responses_covered_except(
        &document,
        &Exemptions::new()
            .except("POST", "/users", 409, "the store never holds a name twice")
            .except(
                "GET",
                "/users/{id}",
                StatusPattern::ServerError,
                "nothing upstream fails in a test",
            )
            .except(
                "GET",
                "/users/{id}",
                "default",
                "no handler answers otherwise",
            ),
    );
}

/// An exemption leaves every response it does not name asserted.
#[test]
#[should_panic(expected = "1 response declared but never exercised:\n  POST /users -> 409")]
fn an_exemption_leaves_every_other_response_asserted() {
    let mut exempt = Exemptions::new();
    #[cfg(feature = "server")]
    {
        exempt = exempt.except("POST", "/users", 408, "unrelated to the 409");
    }
    exempt = exempt.except("POST", "/users", 413, "unrelated to the 409");
    let coverage =
        Coverage::for_document(service().expect("a describable router").openapi().clone());
    for status in [201, 400, 415, 422] {
        coverage.record(
            &kynos::http::Method::POST,
            "/users",
            StatusCode::from_u16(status).expect("a status code"),
        );
    }
    for status in [StatusCode::OK, StatusCode::BAD_REQUEST] {
        coverage.record(&kynos::http::Method::GET, "/users/1", status);
    }

    coverage.assert_covered_except(&exempt);
}

/// An exemption whose response a test exercised is refused, so it is
/// dropped rather than left to hide the response once it stops being seen.
#[test]
#[should_panic(
    expected = "1 exemption names a response a test exercised, which needs no \
                           exemption:\n  GET /users/{id} -> 200 (never reached)"
)]
fn an_exemption_of_an_exercised_response_is_refused() {
    coverage_without_the_conflict().assert_covered_except(
        &Exemptions::new()
            .except("POST", "/users", 409, "the store never holds a name twice")
            .except("GET", "/users/{id}", 200, "never reached"),
    );
}

/// An exemption naming no declared response is refused, each saying what
/// the description declares instead: a key the operation lacks, an
/// operation the path lacks, a request target written for its template,
/// and a path the description lacks. A missing response is reported first.
#[test]
#[should_panic(expected = "1 response declared but never exercised:\n  \
                           POST /users -> 409\n\
                           4 exemptions name no declared response:\n  \
                           GET /users/{id} -> 5XX (a range): the operation declares no `5XX` \
                           response, only `400`, `200`\n  \
                           DELETE /users/{id} -> 500 (an operation): `/users/{id}` declares \
                           no `DELETE` operation\n  \
                           GET /users/1 -> 200 (a target): `/users/1` is a request target; \
                           name the template it matches, `/users/{id}`\n  \
                           GET /health -> 500 (a path): no path `/health` is declared")]
fn a_stale_exemption_is_refused_naming_what_is_declared() {
    coverage_without_the_conflict().assert_covered_except(
        &Exemptions::new()
            .except("GET", "/users/{id}", "5XX", "a range")
            .except("DELETE", "/users/{id}", 500, "an operation")
            .except("GET", "/users/1", 200, "a target")
            .except("GET", "/health", 500, "a path"),
    );
}

/// An exemption with no reason is refused when it is written, as one
/// repeating another is.
#[test]
#[should_panic(expected = "the exemption of `GET /users/{id} -> 400` gives no reason")]
fn an_exemption_without_a_reason_is_refused() {
    let _ = Exemptions::new().except("GET", "/users/{id}", 400, " ");
}

#[test]
#[should_panic(expected = "`GET /users/{id} -> 400` is exempted twice")]
fn an_exemption_repeated_is_refused() {
    let _ = Exemptions::new()
        .except("GET", "/users/{id}", 400, "once")
        .except("GET", "/users/{id}", StatusCode::BAD_REQUEST, "twice");
}

/// A key a `Responses` object cannot hold is refused, in text or as a
/// number: the lowercase range a reader would not match, and a status past
/// 599.
#[test]
#[should_panic(expected = "`5xx` is no response key")]
fn an_exemption_of_a_lowercase_range_is_refused() {
    let _ = Exemptions::new().except("GET", "/users/{id}", "5xx", "a range");
}

#[test]
#[should_panic(expected = "`600` is no response key")]
fn an_exemption_of_a_status_past_599_is_refused() {
    let _ = Exemptions::new().except("GET", "/users/{id}", 600, "no class");
}

/// Every client recording into one coverage is checked for conformance by
/// one assertion, against the bound document or a named one; an exchange
/// recorded by hand carries no response, so nothing of it is checked.
#[tokio::test(start_paused = true)]
async fn a_coverage_checks_every_client_recording_into_it_for_conformance() {
    let document = service().expect("a describable router").openapi().clone();
    let coverage = Coverage::for_document(document.clone());
    let reads = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);
    let writes = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);

    exercise_reads(&reads).await;
    exercise_writes(&writes).await;
    coverage.record(&kynos::http::Method::GET, "/nowhere", StatusCode::NOT_FOUND);

    coverage.assert_conformance();
    coverage.assert_conformance_to(&document);
}

/// A response one client received is reported by the shared coverage, though
/// that client's own conformance was never asserted.
#[tokio::test]
#[should_panic(expected = "1 response did not conform to the description:\n  \
                           GET /nowhere -> 404: no declared path matches this request")]
async fn a_coverage_reports_the_response_a_client_never_checked() {
    let coverage =
        Coverage::for_document(service().expect("a describable router").openapi().clone());
    let reads = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);
    let strays = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);

    exercise_reads(&reads).await;
    strays
        .get("/nowhere")
        .send()
        .await
        .assert_status(StatusCode::NOT_FOUND);

    reads.assert_conformance();
    coverage.assert_conformance();
}

/// What a description of `/users/{id}` other than this service's own promises.
#[derive(Schema, Serialize)]
struct Account {
    email: String,
}

/// Fetches one account where this service fetches a user.
#[kynos::get("/users/{id}")]
async fn get_account(Path(path): Path<UserPath>) -> Json<Account> {
    Json(Account {
        email: format!("{}@example.com", path.id),
    })
}

/// A body streamed to its end through a client recording into a coverage is
/// checked by the coverage's own conformance, as a buffered one is.
#[tokio::test]
#[should_panic(expected = "1 response did not conform to the description:\n  \
                           GET /users/42 -> 200: the body does not match the declared schema")]
async fn a_coverage_checks_the_body_a_client_streamed() {
    let accounts = Router::<()>::new()
        .mount(kynos::routes![get_account])
        .build(())
        .expect("a describable router");
    let coverage = Coverage::for_document(accounts.openapi().clone());
    let users = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);

    let mut stream = users.get("/users/42").send_streaming().await;
    assert_eq!(stream.status(), StatusCode::OK);
    while stream.next_chunk().await.is_some() {}

    coverage.assert_conformance();
}

/// A coverage built with no document has nothing for `assert_conformance` to
/// check against, which is refused rather than passed vacuously.
#[test]
#[should_panic(expected = "name the document with `assert_conformance_to`")]
fn an_unbound_coverage_refuses_to_assert_conformance() {
    Coverage::new().assert_conformance();
}

/// Naming a document asserts against that document even on a bound record:
/// bound to one declaring nothing, the record still reports what the named
/// document declares and nobody exercised.
#[tokio::test(start_paused = true)]
#[cfg_attr(
    feature = "server",
    should_panic(expected = "7 responses declared but never exercised:\n  \
                             POST /users -> 400\n  POST /users -> 413\n  \
                             POST /users -> 415\n  POST /users -> 422\n  \
                             POST /users -> 201\n  POST /users -> 409\n  \
                             POST /users -> 408")
)]
#[cfg_attr(
    not(feature = "server"),
    should_panic(expected = "6 responses declared but never exercised:\n  \
                             POST /users -> 400\n  POST /users -> 413\n  \
                             POST /users -> 415\n  POST /users -> 422\n  \
                             POST /users -> 201\n  POST /users -> 409")
)]
async fn a_named_document_overrides_the_bound_one() {
    let document = service().expect("a describable router").openapi().clone();
    let coverage = Coverage::for_document(kynos::openapi::Document::default());
    let reads = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);

    exercise_reads(&reads).await;

    coverage.assert_declared_responses_covered(&document);
}

/// A client not built over the coverage records nothing into it, so what it
/// exercised is still reported missing, and only that.
#[tokio::test(start_paused = true)]
#[cfg_attr(
    feature = "server",
    should_panic(expected = "7 responses declared but never exercised:\n  \
                             POST /users -> 400\n  POST /users -> 413\n  \
                             POST /users -> 415\n  POST /users -> 422\n  \
                             POST /users -> 201\n  POST /users -> 409\n  \
                             POST /users -> 408")
)]
#[cfg_attr(
    not(feature = "server"),
    should_panic(expected = "6 responses declared but never exercised:\n  \
                             POST /users -> 400\n  POST /users -> 413\n  \
                             POST /users -> 415\n  POST /users -> 422\n  \
                             POST /users -> 201\n  POST /users -> 409")
)]
async fn a_client_without_the_coverage_does_not_count_toward_it() {
    let coverage = Coverage::new();
    let reads = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);
    let writes = TestClient::new(service().expect("a describable router"));

    exercise_reads(&reads).await;
    exercise_writes(&writes).await;

    let document = service().expect("a describable router").openapi().clone();
    coverage.assert_declared_responses_covered(&document);
}

/// An absolute-form target (RFC 9112 section 3.2.2) is routed by its path, so
/// the harness matches it to the template its path instantiates: it conforms,
/// and it counts toward coverage, in the client and in a shared `Coverage`.
#[tokio::test(start_paused = true)]
async fn an_absolute_form_target_is_matched_by_its_path() {
    let coverage = Coverage::new();
    let client = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);

    client
        .get("http://example.com/users/42")
        .send()
        .await
        .assert_status(StatusCode::OK);
    client
        .get("http://example.com/users/not-a-number?verbose=1")
        .send()
        .await
        .assert_status(StatusCode::BAD_REQUEST);
    exercise_writes(&client).await;

    client.assert_conformance();
    client.assert_declared_responses_covered();
    let document = service().expect("a describable router").openapi().clone();
    coverage.assert_declared_responses_covered(&document);
}

/// An exchange no client made counts once recorded by hand, its concrete path
/// matched to the template as a client's own is, so one client and the
/// recorded responses cover the description together.
#[tokio::test]
async fn an_exchange_recorded_by_hand_counts_toward_coverage() {
    let coverage = Coverage::new();
    let reads = TestClient::new(service().expect("a describable router")).with_coverage(&coverage);
    exercise_reads(&reads).await;

    let written = [201, 400, 409, 413, 415, 422];
    #[cfg(feature = "server")]
    let written = [written.as_slice(), &[408]].concat();
    for status in written {
        let status = StatusCode::from_u16(status).expect("a status code");
        coverage.record(&kynos::http::Method::POST, "/users?dry-run=1", status);
    }

    let document = service().expect("a describable router").openapi().clone();
    coverage.assert_declared_responses_covered(&document);
}

/// A client driven through a configured server is answered by that server:
/// a stalled body waits out the server's own request-body idle timeout, not
/// the in-process default, and observation, conformance and shared coverage
/// hold as over the service directly.
#[cfg(feature = "server")]
#[tokio::test(start_paused = true)]
async fn a_client_through_a_server_is_answered_under_its_settings() {
    const IDLE: std::time::Duration = std::time::Duration::from_secs(3);
    let coverage = Coverage::new();
    let server = kynos::server::Server::new(service().expect("a describable router"))
        .request_body_idle_timeout(Some(IDLE));
    let client = TestClient::through_server(server).with_coverage(&coverage);

    exercise_reads(&client).await;
    exercise_writes(&client).await;
    let started = tokio::time::Instant::now();
    client
        .post("/users")
        .body_stream("application/json", Stalls(Some(b"{".as_slice().into())))
        .send()
        .await
        .assert_status(StatusCode::REQUEST_TIMEOUT);
    let waited = started.elapsed();
    assert!(
        (IDLE..IDLE * 2).contains(&waited),
        "answered after {waited:?}"
    );

    client.assert_conformance();
    client.assert_declared_responses_covered();
    coverage.assert_declared_responses_covered(client.openapi());
}

/// A failure on an absolute-form target is reported with the target as the
/// test wrote it, not only its path.
#[tokio::test]
#[should_panic(expected = "GET http://example.com/nowhere -> 404: \
                           no declared path matches this request")]
async fn an_absolute_form_target_is_reported_as_written() {
    let client = TestClient::new(service().expect("a describable router"));

    client
        .get("http://example.com/nowhere")
        .send()
        .await
        .assert_status(StatusCode::NOT_FOUND);

    client.assert_conformance();
}

// --- A scheme that never forbids ---------------------------------------------
//
// `forbids = false` says a scheme's authenticator never refuses a valid
// credential, so its guards declare the 401 alone. The promise is the
// application's, and the harness is what holds it.

/// A scrape token: right or wrong, with nothing to forbid.
#[derive(kynos::SecurityScheme)]
#[security(bearer, carrier = optional, credential = (), forbids = false)]
struct ScrapeToken;

/// Admits `secret`, and breaks the scheme's promise on `suspended`.
struct Scrape;

impl kynos::security::Authenticator<ScrapeToken, ()> for Scrape {
    type Error = kynos::error::rejection::AuthRejection;

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "`?` refuses early, which `async fn` states plainly"
    )]
    async fn authenticate(
        &self,
        presented: kynos::security::carrier::presented::Presented<
            kynos::security::carrier::BearerToken,
        >,
        _: kynos::security::Head<'_>,
        (): &(),
    ) -> Result<(), kynos::error::rejection::AuthRejection> {
        match presented
            .into_result()?
            .as_ref()
            .map(kynos::security::carrier::BearerToken::as_str)
        {
            Some("secret") => Ok(()),
            Some("suspended") => Err(kynos::error::rejection::AuthRejection::forbidden()),
            _ => Err(kynos::error::rejection::AuthRejection::unauthenticated()),
        }
    }
}

impl kynos::security::Authenticates<ScrapeToken> for () {
    type Authenticator = Scrape;

    fn authenticator(&self) -> &Scrape {
        &Scrape
    }
}

#[kynos::get("/metrics")]
async fn metrics(caller: kynos::security::auth::Auth<ScrapeToken>) -> NoContent {
    caller.into_inner();
    NoContent
}

fn scraped() -> kynos::Result<Service<()>> {
    Router::<()>::new().mount(kynos::routes![metrics]).build(())
}

/// A guard over a scheme that never forbids declares no 403, so a right and a
/// wrong token exercise every response it does declare.
#[tokio::test]
async fn a_scheme_that_never_forbids_is_covered_by_a_right_and_a_wrong_token() {
    let client = TestClient::new(scraped().expect("a describable router"));

    client
        .get("/metrics")
        .send()
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    client
        .get("/metrics")
        .header("authorization", "Bearer secret")
        .send()
        .await
        .assert_status(StatusCode::NO_CONTENT);

    client.assert_conformance();
    client.assert_declared_responses_covered();
}

/// An authenticator that forbids under such a scheme anyway sends a status the
/// description does not name, and the harness reports it.
#[tokio::test]
#[should_panic(expected = "GET /metrics -> 403: status 403 is not declared")]
async fn a_403_from_a_scheme_that_never_forbids_fails_conformance() {
    let client = TestClient::new(scraped().expect("a describable router"));

    client
        .get("/metrics")
        .header("authorization", "Bearer suspended")
        .send()
        .await
        .assert_status(StatusCode::FORBIDDEN);

    client.assert_conformance();
}

/// What a `QUERY` reads its query from.
#[cfg(feature = "openapi32")]
#[kynos::query("/search")]
async fn search(
    kynos::extract::body::text::Text(query): kynos::extract::body::text::Text,
) -> kynos::extract::body::text::Text {
    kynos::extract::body::text::Text(query)
}

/// A `QUERY`'s 415 sends the `Accept-Query` its description declares there
/// (RFC 10008 section 2.1): the field is declared on that 415 and no other
/// response, optional since a 415 for a content coding carries none, and its
/// example is the value sent, which names the operation's content keys.
#[cfg(feature = "openapi32")]
#[tokio::test]
async fn a_query_415_sends_the_accept_query_its_description_declares() {
    let service = Router::<()>::new()
        .mount(kynos::routes![search])
        .build(())
        .expect("a describable router");
    let document = serde_json::to_value(service.openapi()).expect("a serializable document");
    let client = TestClient::new(service);

    let refused = client
        .query("/search")
        .body("application/xml", "<q/>")
        .send()
        .await;
    refused.assert_status(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    client
        .query("/search")
        .text("q")
        .send()
        .await
        .assert_status(StatusCode::OK);
    client.assert_conformance();

    let responses = &document["paths"]["/search"]["query"]["responses"];
    let declared = &responses["415"]["headers"]["Accept-Query"];
    assert_eq!(refused.header("accept-query"), Some("text/plain"));
    assert_eq!(declared["example"].as_str(), refused.header("accept-query"));
    assert_eq!(declared["required"], serde_json::Value::Null);

    let carrying: Vec<&String> = responses
        .as_object()
        .expect("a responses object")
        .iter()
        .filter(|(_, response)| !response["headers"]["Accept-Query"].is_null())
        .map(|(status, _)| status)
        .collect();
    assert_eq!(carrying, ["415"]);
}
