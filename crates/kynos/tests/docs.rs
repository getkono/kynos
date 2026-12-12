//! A mounted reference, and the document that describes it.
//!
//! One reason: a docs mount is a *routing* surface whose operations and whose
//! served bytes only exist once a router is built. The description it serves is
//! the description that router emits, and it cannot be rendered any earlier
//! because it has to describe these two routes -- so nothing short of a built
//! service can check either half.

#![cfg(all(feature = "docs", feature = "macros", feature = "json"))]

use kynos::{
    Router,
    http::StatusCode,
    openapi::Info,
    router::{docs::Docs, error::RouterError},
};

#[path = "support/mod.rs"]
mod support;

use support::{App, get, post};

/// The fixture's four operations plus a reference, built.
fn served(docs: Docs) -> kynos::router::service::Service<App> {
    support::router()
        .info(Info::new("Example API", "1.0.0"))
        .docs(docs)
        .build(App::new())
        .expect("a describable router")
}

#[test]
fn both_docs_routes_are_described_where_they_are_mounted() {
    let document = support::router()
        .docs(Docs::scalar())
        .openapi()
        .expect("a describable router");

    for path in ["/docs", "/openapi.json"] {
        let item = document
            .paths
            .items
            .get(path)
            .unwrap_or_else(|| panic!("{path} is missing from the document"));
        assert!(item.get.is_some(), "{path} declares no GET");
    }
}

/// Both docs routes serve from the head alone, so a router's body limit
/// neither runs on them nor declares its 413 there.
#[tokio::test]
async fn a_body_limit_leaves_both_docs_routes_alone() {
    let router = support::router()
        .intercept(kynos::middleware::limits::body_size::BodySize::new(1))
        .docs(Docs::scalar());
    let document = router.openapi().expect("a describable router");
    let service = router.build(App::new()).expect("a describable router");

    for path in ["/docs", "/openapi.json"] {
        let reply = support::send(&service, kynos::http::Method::GET, path)
            .header("content-length", "4")
            .body(&b"left"[..])
            .call()
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");

        let operation = document.paths.items[path]
            .get
            .as_ref()
            .expect("a described GET");
        assert!(!operation.responses.responses.contains_key("413"), "{path}");
    }
}

#[test]
fn a_router_that_mounts_no_docs_describes_neither_path() {
    // The control for the case above. Without it, that test passes against a
    // `describe` pass emitting the two keys unconditionally.
    let document = support::router().openapi().expect("a describable router");

    for path in ["/docs", "/openapi.json"] {
        assert!(
            !document.paths.items.contains_key(path),
            "{path} is described by a router that mounts no reference",
        );
    }
}

#[test]
fn the_page_is_described_as_html_and_the_description_as_json() {
    let document = support::router()
        .docs(Docs::scalar())
        .openapi()
        .expect("a describable router");

    for (path, media_type) in [
        ("/docs", "text/html; charset=utf-8"),
        ("/openapi.json", "application/json"),
    ] {
        let operation = document.paths.items[path].get.as_ref().expect("a GET");
        let ok = operation
            .responses
            .responses
            .get("200")
            .and_then(kynos::openapi::RefOr::as_item)
            .expect("a described 200");

        assert!(
            ok.content.contains_key(media_type),
            "{path} does not declare {media_type}, only {:?}",
            ok.content.keys().collect::<Vec<_>>(),
        );
    }
}

/// Both docs routes' identifiers are derived from their paths, so the router's
/// case recases them as it does a handler's name.
#[test]
fn a_case_recases_both_docs_identifiers() {
    let document = Router::<App>::new()
        .operation_id_case(kynos::router::operation::OperationIdCase::LowerCamel)
        .docs(Docs::scalar())
        .openapi()
        .expect("a describable router");

    for (path, id) in [("/docs", "docsDocs"), ("/openapi.json", "docsOpenapiJson")] {
        let operation = document.paths.items[path].get.as_ref();
        assert_eq!(
            operation.and_then(|operation| operation.operation_id.as_deref()),
            Some(id),
            "{path}"
        );
    }
}

#[test]
fn a_description_only_reference_describes_the_description_alone() {
    let document = support::router()
        .docs(Docs::description_only())
        .openapi()
        .expect("a describable router");

    assert!(
        document.paths.items["/openapi.json"].get.is_some(),
        "the description route declares no GET",
    );
    assert!(
        !document.paths.items.contains_key("/docs"),
        "a description-only reference describes a page",
    );
}

#[tokio::test]
async fn a_description_only_reference_serves_the_emitted_document_and_no_page() {
    // The guarantee a hand-written handler loses: the served bytes are this
    // router's own `openapi` output, which here describes no page route.
    let router = support::router()
        .info(Info::new("Example API", "1.0.0"))
        .docs(Docs::description_only().description_at("/v1/openapi.json"));
    let expected = router
        .openapi()
        .expect("a describable router")
        .to_json()
        .expect("a serializable document");

    let service = router.build(App::new()).expect("a describable router");
    let reply = get(&service, "/v1/openapi.json").call().await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.field("content-type").as_deref(),
        Some("application/json"),
    );
    assert_eq!(reply.text(), expected);

    for absent in ["/docs", "/openapi.json"] {
        assert_eq!(
            get(&service, absent).call().await.status,
            StatusCode::NOT_FOUND,
            "{absent} is served",
        );
    }
}

/// Filed under the router's tag, as any other operation it mounts is.
#[derive(kynos::Tag)]
#[tag(name = "operations", description = "Running this service")]
struct Operations;

#[test]
fn a_description_only_route_takes_the_router_tag() {
    let document = Router::<App>::new()
        .tag::<Operations>()
        .docs(Docs::description_only())
        .openapi()
        .expect("a describable router");

    let operation = document.paths.items["/openapi.json"]
        .get
        .as_ref()
        .expect("a GET");
    assert_eq!(operation.tags, ["operations"]);
}

#[tokio::test]
async fn nesting_moves_a_description_only_route() {
    let service = Router::<App>::new()
        .info(Info::new("Example API", "1.0.0"))
        .nest("/api", support::router().docs(Docs::description_only()))
        .build(App::new())
        .expect("a describable router");

    let described = get(&service, "/api/openapi.json").call().await.json();
    let paths = described["paths"].as_object().expect("a paths object");
    assert!(paths.contains_key("/api/openapi.json"));
    assert!(!paths.contains_key("/api/docs"));
}

#[tokio::test]
async fn every_shipped_reference_is_served_as_html() {
    // Each constructor carries its own marker, so one wired to the other's page
    // fails here rather than rendering something plausible.
    for (docs, marker) in [
        (Docs::scalar(), "Scalar.createApiReference"),
        (Docs::redoc(), "Redoc.init"),
    ] {
        let service = served(docs);
        let reply = get(&service, "/docs").call().await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field("content-type").as_deref(),
            Some("text/html; charset=utf-8"),
        );
        assert!(
            reply.text().contains(marker),
            "the page does not boot the renderer that built it",
        );
    }
}

/// A shipped page confines its script; a custom page is left to the
/// application.
///
/// Which policy each page carries, and that it admits that page's scripts, is
/// stated over the templates in `src/router/docs/tests.rs`. This is the half
/// only a served response shows: that the page endpoint sends it, and sends
/// nothing for a page Kynos did not write.
#[tokio::test]
async fn only_a_shipped_page_is_served_with_a_policy_and_nosniff() {
    for docs in [Docs::scalar(), Docs::redoc()] {
        let reply = get(&served(docs), "/docs").call().await;

        assert!(
            reply
                .field("content-security-policy")
                .is_some_and(|policy| policy.starts_with("script-src ")),
            "a shipped page is served with no script policy",
        );
        assert_eq!(
            reply.field("x-content-type-options").as_deref(),
            Some("nosniff"),
        );
    }

    let reply = get(&served(Docs::custom("<!doctype html>")), "/docs")
        .call()
        .await;
    assert_eq!(reply.field("content-security-policy"), None);
    assert_eq!(reply.field("x-content-type-options"), None);
}

#[tokio::test]
async fn the_description_route_serves_the_document_this_router_emits() {
    // The strongest form of the claim, and it subsumes "parses as JSON" and
    // "carries both docs routes". Sound only because emission is byte-stable,
    // which `determinism.rs` is what establishes.
    let router = support::router()
        .info(Info::new("Example API", "1.0.0"))
        .docs(Docs::scalar());
    let emitted = router.openapi().expect("a describable router");
    let expected = emitted.to_json().expect("a serializable document");

    let service = router.build(App::new()).expect("a describable router");
    let reply = get(&service, "/openapi.json").call().await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.field("content-type").as_deref(),
        Some("application/json"),
    );
    assert_eq!(reply.text(), expected);
}

/// A `map_openapi` edit reaches the description a built service serves, as it
/// reaches the one `openapi` emits.
#[tokio::test]
async fn the_description_route_serves_the_mapped_document() {
    let router = support::router()
        .info(Info::new("Example API", "1.0.0"))
        .docs(Docs::scalar())
        .map_openapi(|document| document.info.description = Some("mapped".to_owned()));
    let emitted = router.openapi().expect("a describable router");
    // The premise: the edit is in what `openapi` emits.
    assert_eq!(emitted.info.description.as_deref(), Some("mapped"));
    let expected = emitted.to_json().expect("a serializable document");

    let service = router.build(App::new()).expect("a describable router");
    assert_eq!(*service.openapi(), emitted);
    let reply = get(&service, "/openapi.json").call().await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.text(), expected);
}

/// An edit made to a built service reaches the description it serves.
///
/// `into_tower_unchecked` flags every operation after `Router::build` rendered
/// the reference, so the served bytes are only the reported document if they
/// are rendered again. Mutual TLS, the other such edit, is held the same way
/// in `src/server/tests.rs`, the one place a bound service can be called
/// without a handshake.
#[cfg(feature = "unchecked")]
#[tokio::test]
async fn the_description_route_serves_the_flags_a_tower_conversion_adds() {
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;

    let unchecked = served(Docs::scalar())
        .into_tower_unchecked()
        .expect("an unshared service");
    // The premise: the conversion flagged every operation, not merely one.
    let mut flagged = 0;
    for (path, item) in &unchecked.openapi().paths.items {
        for (method, operation) in item.operations() {
            assert!(
                kynos::openapi::Opaque::of(operation)
                    .expect("a well-formed marker")
                    .is_some(),
                "{method:?} {path} was not flagged by the conversion"
            );
            flagged += 1;
        }
    }
    assert!(flagged > 0, "the document holds operations to flag");
    let expected = unchecked
        .openapi()
        .to_json()
        .expect("a serializable document");

    let mut request = kynos::http::Request::new(kynos::http::body::Body::empty());
    *request.uri_mut() = "/openapi.json".parse().expect("a usable request target");
    let reply = unchecked
        .oneshot(request)
        .await
        .expect("an infallible service");
    let served = reply
        .into_body()
        .collect()
        .await
        .expect("a buffered description")
        .to_bytes();

    assert_eq!(String::from_utf8_lossy(&served), expected);
}

/// A clone is the same router: one build serves its reference in process
/// through the clone and over a socket through the original, the same bytes
/// both ways.
#[cfg(all(feature = "server", feature = "test-util"))]
#[tokio::test]
async fn one_build_serves_its_reference_through_a_clone_and_a_server() {
    let service = served(Docs::scalar());
    let clone = service.clone();
    let expected = service
        .openapi()
        .to_json()
        .expect("a serializable document");
    let running = kynos::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();

    let in_process = get(&clone, "/openapi.json").call().await;
    let over_socket = kynos::test::TestClient::connect(&running)
        .get("/openapi.json")
        .send()
        .await
        .expect_status(200);

    assert_eq!(in_process.status, StatusCode::OK);
    assert_eq!(in_process.text(), expected);
    assert_eq!(over_socket.text(), expected);
    running
        .shutdown()
        .await
        .expect("an idle server drains cleanly");
}

/// The flags a conversion adds would reach the bytes a clone's reference
/// serves but not the clone's own document, so the conversion is refused
/// while a clone lives, leaving both untouched, and allowed once it is alone.
#[cfg(feature = "unchecked")]
#[tokio::test]
async fn a_tower_conversion_is_refused_while_a_clone_shares_the_reference() {
    let service = served(Docs::scalar());
    let clone = service.clone();
    let expected = clone.openapi().to_json().expect("a serializable document");

    let Err(refused) = service.into_tower_unchecked() else {
        panic!("a clone still serves the reference");
    };

    assert!(
        matches!(refused, kynos::Error::DescriptionShared),
        "{refused}"
    );
    assert_eq!(get(&clone, "/openapi.json").call().await.text(), expected);
    let unchecked = clone
        .into_tower_unchecked()
        .expect("the last handle edits alone");
    assert!(!unchecked.openapi().is_authoritative());
}

/// The control for the case above: without a reference, nothing serves the
/// document, so each handle's edit is its own and none is refused.
#[cfg(feature = "unchecked")]
#[test]
fn a_tower_conversion_of_a_clone_with_no_reference_edits_only_its_own_document() {
    let service = support::router()
        .build(App::new())
        .expect("a describable router");
    let clone = service.clone();

    let unchecked = service
        .into_tower_unchecked()
        .expect("no reference to share");

    assert!(!unchecked.openapi().is_authoritative());
    assert!(clone.openapi().is_authoritative());
}

/// The public API and an operator listener serving its reference: the public
/// contract and the snapshot the operator serves of it.
fn public_and_operator() -> (
    kynos::router::service::Service<App>,
    kynos::router::service::Service<App>,
) {
    let public = support::router()
        .info(Info::new("Public API", "1.0.0"))
        .build(App::new())
        .expect("a describable router");
    let operator = Router::<App>::new()
        .info(Info::new("Operator", "1.0.0"))
        .docs(Docs::scalar().serving(public.openapi().clone()))
        .build(App::new())
        .expect("a describable router");
    (public, operator)
}

/// A reference serving another document serves that document's bytes and
/// title, while its own two routes are described where they are mounted and
/// the served document gains neither.
#[tokio::test]
async fn a_reference_serving_another_document_serves_it_and_describes_itself_at_home() {
    let (public, operator) = public_and_operator();
    let expected = public.openapi().to_json().expect("a serializable document");

    let description = get(&operator, "/openapi.json").call().await;
    let page = get(&operator, "/docs").call().await;

    assert_eq!(description.status, StatusCode::OK);
    assert_eq!(description.text(), expected);
    let page = page.text();
    assert!(
        page.contains("Public API"),
        "the page is not titled by the served document"
    );
    assert!(!page.contains("Operator"), "the page is titled by its host");
    let hosted = &operator.openapi().paths.items;
    assert!(hosted.contains_key("/docs") && hosted.contains_key("/openapi.json"));
    let served = &public.openapi().paths.items;
    assert!(!served.contains_key("/docs") && !served.contains_key("/openapi.json"));
}

/// A snapshot is rendered once: a host edit does not reach it, so the edit is
/// not refused while a clone serves the same reference.
#[cfg(feature = "unchecked")]
#[tokio::test]
async fn a_reference_serving_a_snapshot_neither_follows_nor_refuses_a_host_edit() {
    let (public, operator) = public_and_operator();
    let expected = public.openapi().to_json().expect("a serializable document");
    let clone = operator.clone();

    let unchecked = operator
        .into_tower_unchecked()
        .expect("a snapshot is never rendered again, so nothing is shared");

    assert!(!unchecked.openapi().is_authoritative());
    assert_eq!(get(&clone, "/openapi.json").call().await.text(), expected);
}

#[tokio::test]
async fn the_configured_paths_move_the_routes_and_the_pointer_together() {
    let service = served(
        Docs::scalar()
            .at("/reference")
            .description_at("/v1/openapi.json"),
    );

    let page = get(&service, "/reference").call().await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(
        get(&service, "/v1/openapi.json").call().await.status,
        StatusCode::OK,
    );

    // A page pointing at a path nothing serves is the failure the two setters
    // share, so the pointer is checked rather than only the routes. The control
    // -- that rendering does not simply append the path to whatever page it was
    // handed -- is `a_custom_page_naming_no_token_is_served_as_written` in
    // `src/router/docs/tests.rs`, which states it over `page::render` itself.
    assert!(
        page.text().contains("/v1/openapi.json"),
        "the page still fetches somewhere else",
    );

    for stale in ["/docs", "/openapi.json"] {
        assert_eq!(
            get(&service, stale).call().await.status,
            StatusCode::NOT_FOUND,
            "{stale} is still served",
        );
    }
}

#[tokio::test]
async fn nesting_moves_both_routes_and_the_page_follows_them() {
    // The prefix is applied while the outer router builds, long after the
    // `Docs` value was constructed -- so a page rendered at construction time
    // is broken and nothing else in this file notices.
    let service = Router::<App>::new()
        .info(Info::new("Example API", "1.0.0"))
        .nest("/api", support::router().docs(Docs::scalar()))
        .build(App::new())
        .expect("a describable router");

    let page = get(&service, "/api/docs").call().await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(
        get(&service, "/api/openapi.json").call().await.status,
        StatusCode::OK,
    );
    assert_eq!(
        get(&service, "/docs").call().await.status,
        StatusCode::NOT_FOUND,
    );

    assert!(
        page.text().contains("/api/openapi.json"),
        "the nested page fetches the unprefixed path",
    );

    let described = get(&service, "/api/openapi.json").call().await.json();
    let paths = described["paths"].as_object().expect("a paths object");
    assert!(paths.contains_key("/api/docs"));
    assert!(paths.contains_key("/api/openapi.json"));
}

/// With no title configured, the page carries the document's own.
///
/// `render` resolves this against the finished `Document`, so no test of
/// `page::render` can reach it: `the_defaults_are_the_documented_ones` in
/// `src/router/docs/tests.rs` proves only that the default is `None`.
#[tokio::test]
async fn the_title_defaults_to_the_document_title() {
    let service = served(Docs::scalar());

    assert!(
        get(&service, "/docs")
            .call()
            .await
            .text()
            .contains("Example API"),
        "the page does not carry the document's own title",
    );
}

/// A configured title replaces the document's rather than joining it.
///
/// The negative half is what makes this the other branch of the same
/// `unwrap_or` rather than a second reading of the sweep in
/// `src/router/docs/tests.rs`: that one proves a title reaches every shipped
/// page, and says nothing about which of the two titles a built router picks.
#[tokio::test]
async fn a_configured_title_wins_over_the_document() {
    let service = served(Docs::scalar().title("Widgets"));
    let page = get(&service, "/docs").call().await.text();

    assert!(
        page.contains("Widgets"),
        "the configured title did not reach the page",
    );
    assert!(
        !page.contains("Example API"),
        "the document's own title is on the page beside the configured one",
    );
}

#[tokio::test]
async fn either_docs_route_answers_only_get() {
    // These are hand-written endpoints rather than `#[kynos::get]` expansions,
    // because the paths are configured at run time -- so `method()` is their
    // own claim and is worth checking.
    let service = served(Docs::scalar());

    for path in ["/docs", "/openapi.json"] {
        let reply = post(&service, path).call().await;

        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "{path}");
        assert_eq!(reply.field("allow").as_deref(), Some("GET, HEAD"), "{path}");
    }
}

/// A malformed docs path is reported, not thrown.
///
/// `Docs::at` used to panic on a literal `PathTemplate` could not parse, which
/// made a path written at a mount site the one malformed path in a description
/// that stopped the program rather than being collected with the rest.
/// `Group::new` already recorded a `Violation` for the same situation, and this
/// is the case that pins the two to one answer.
#[test]
fn a_docs_path_that_is_not_a_template_is_reported_rather_than_panicking() {
    // No leading slash, which is `MissingLeadingSlash` and the simplest thing
    // a Paths key can be wrong about.
    let router = support::router().docs(Docs::scalar().at("docs"));

    let names_the_bad_path = |violations: &[kynos::openapi::Violation<RouterError>]| {
        violations.iter().any(|violation| {
            matches!(
                &violation.error,
                RouterError::Spec(kynos::openapi::SpecError::InvalidPathTemplate {
                    template, ..
                }) if template == "docs"
            )
        })
    };

    let violations = router.validate().expect("validation itself succeeds");
    assert!(
        names_the_bad_path(&violations),
        "expected the bad path among the violations, got {violations:?}"
    );

    // And the router refuses to build, rather than serving a reference at a
    // path it could not describe -- for that path, not for some other reason.
    match router.build(App::new()) {
        Err(kynos::Error::Invalid { violations }) => assert!(
            names_the_bad_path(&violations),
            "expected the bad path among the violations, got {violations:?}"
        ),
        Err(other) => panic!("refused for another reason: {other}"),
        Ok(_) => panic!("a reference at a path that is not a template was built"),
    }
}
