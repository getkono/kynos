//! What `nest` and `merge` carry from the router they absorb.
//!
//! Interceptors stay with the operations the absorbed router held, which
//! `tests/description.rs` asserts. The rest of what a router holds widens or
//! travels: an observer sees every request the absorbing router serves, a tag
//! reaches the absorbed operations alone while its metadata reaches the
//! document, a security scheme is registered in the document, and
//! `deny_unchecked_schemas` refuses the whole build.
//!
//! Below those, what a router makes of a malformed mount site, the
//! `operationId`s a mounted reference publishes, what a `map_openapi` edit
//! reaches and may not change, and which responses the document shares.

use std::sync::{Arc, Mutex};

use kynos_openapi::{Method, PathTemplate};

use super::{Router, endpoint::builder::EndpointBuilder, operation::Route};
use crate::{
    http::{Request, body::Body},
    middleware::{Exchange, Observer},
    response::status::NoContent,
    router::error::RouterError,
};

async fn handled() -> NoContent {
    NoContent
}

/// A `GET` on `path`; a macro, since the builder's handler type is unnameable.
macro_rules! at {
    ($path:literal) => {
        EndpointBuilder::<(), _, _>::new(
            Method::Get,
            PathTemplate::parse($path).expect("a usable path template"),
            handled,
        )
    };
}

/// A 415 declaring `Accept-Query` keeps its own declaration alone, whatever
/// case it spells the field in, since RFC 9110 section 5.1 compares field
/// names without case; one declaring none gains the framework's spelling.
#[cfg(feature = "openapi32")]
#[test]
fn a_query_415_declares_accept_query_once_whatever_its_case() {
    use kynos_openapi::{Header, Operation, RefOr, RequestBody, Response, Responses, Schema};

    let own = || Header::new(Schema::any()).with_description("the application's");
    let declared = |response: Response| {
        let mut operation = Operation::new("search");
        operation.request_body = Some(RefOr::Item(RequestBody::json(Schema::any())));
        operation.responses = Responses::new().with(415, response);

        let operation = super::install::declare_accept_query(Method::Query, operation);
        let Some(RefOr::Item(response)) = operation.responses.responses.get("415") else {
            panic!("the 415 entry is an item");
        };
        response.headers.clone().into_iter().collect::<Vec<_>>()
    };

    for spelling in ["Accept-Query", "accept-query", "ACCEPT-QUERY"] {
        assert_eq!(
            declared(Response::new("refused").with_header(spelling, own())),
            [(spelling.to_owned(), RefOr::Item(own()))],
        );
    }

    let gained = declared(Response::new("refused"));
    let names: Vec<_> = gained.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Accept-Query"]);
}

/// Each way one router absorbs another: under a prefix, and merged.
fn absorbed(outer: Router<()>, inner: Router<()>, how: &str) -> Router<()> {
    match how {
        "nest" => outer.nest("/inner", inner),
        "merge" => outer.merge(inner),
        _ => unreachable!("only two ways to absorb a router"),
    }
}

/// The path an absorbed router's `/held` operation ends up at.
fn held(how: &str) -> &'static str {
    match how {
        "nest" => "/inner/held",
        _ => "/held",
    }
}

/// Records the path of every request an observer was told of.
#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<String>>>);

impl Observer<()> for Seen {
    fn on_request(&self, request: &Request, _: Option<Route<'_>>, (): &()) {
        self.0
            .lock()
            .expect("an unpoisoned record")
            .push(request.uri().path().to_owned());
    }

    fn on_response(&self, _: &Exchange<'_>, (): &()) {}
}

/// An observer sees whole requests rather than operations, so one an absorbed
/// router declared hears the absorbing router's own operations too.
#[tokio::test]
async fn an_absorbed_observer_widens_to_the_absorbing_router() {
    for how in ["nest", "merge"] {
        let seen = Seen::default();
        let service = absorbed(
            Router::<()>::new().mount(at!("/outer")),
            Router::<()>::new()
                .mount(at!("/held"))
                .observe(seen.clone()),
            how,
        )
        .build(())
        .expect("a describable router");

        for path in ["/outer", held(how)] {
            let mut request = Request::new(Body::empty());
            *request.uri_mut() = path.parse().expect("a usable request target");
            service.call(request).await;
        }

        assert_eq!(
            *seen.0.lock().expect("an unpoisoned record"),
            ["/outer", held(how)],
            "{how}"
        );
    }
}

struct Inner;

impl crate::router::operation::Tag for Inner {
    const NAME: &'static str = "inner";

    fn metadata() -> kynos_openapi::Tag {
        kynos_openapi::Tag::new("inner")
    }
}

/// An absorbed router's tag reaches the operations it held and no other, and
/// its metadata reaches the document.
#[test]
fn an_absorbed_tag_reaches_what_that_router_held_and_the_document() {
    for how in ["nest", "merge"] {
        let document = serde_json::to_value(
            absorbed(
                Router::<()>::new().mount(at!("/outer")),
                Router::<()>::new().tag::<Inner>().mount(at!("/held")),
                how,
            )
            .openapi()
            .expect("a describable router"),
        )
        .expect("a serializable document");

        assert_eq!(
            document["paths"][held(how)]["get"]["tags"],
            serde_json::json!(["inner"]),
            "{how}"
        );
        assert!(
            document["paths"]["/outer"]["get"]["tags"].is_null(),
            "{how}: {}",
            document["paths"]["/outer"]["get"]
        );
        assert_eq!(
            document["tags"],
            serde_json::json!([{ "name": "inner" }]),
            "{how}"
        );
    }
}

/// An absorbed router's security scheme is registered in the document.
#[test]
fn an_absorbed_security_scheme_is_registered() {
    for how in ["nest", "merge"] {
        let document = serde_json::to_value(
            absorbed(
                Router::<()>::new().mount(at!("/outer")),
                Router::<()>::new()
                    .security_scheme::<crate::security::schemes::Bearer<()>>()
                    .mount(at!("/held")),
                how,
            )
            .openapi()
            .expect("a describable router"),
        )
        .expect("a serializable document");

        assert_eq!(
            document["components"]["securitySchemes"],
            serde_json::json!({ "Bearer": { "type": "http", "scheme": "bearer" } }),
            "{how}"
        );
    }
}

/// A body the description cannot constrain, which `deny_unchecked_schemas`
/// refuses.
#[cfg(feature = "json")]
async fn unconstrained(
    crate::extract::body::json::Json(_): crate::extract::body::json::Json<
        crate::schema::unchecked::Unchecked<serde_json::Value>,
    >,
) -> NoContent {
    NoContent
}

/// `deny_unchecked_schemas` on an absorbed router refuses an unconstrained
/// schema anywhere in the build, the absorbing router's own operations
/// included; without it the same build succeeds.
#[cfg(feature = "json")]
#[test]
fn an_absorbed_denial_of_unchecked_schemas_refuses_the_whole_build() {
    let outer = || {
        Router::<()>::new().mount(EndpointBuilder::<(), _, _>::new(
            Method::Post,
            PathTemplate::parse("/outer").expect("a usable path template"),
            unconstrained,
        ))
    };

    for how in ["nest", "merge"] {
        absorbed(outer(), Router::<()>::new().mount(at!("/held")), how)
            .openapi()
            .expect("an unconstrained schema alone only warns");

        let refused = absorbed(
            outer(),
            Router::<()>::new()
                .deny_unchecked_schemas()
                .mount(at!("/held")),
            how,
        )
        .openapi();
        let Err(crate::Error::Invalid { violations }) = refused else {
            panic!("{how}: the absorbed denial did not refuse the build");
        };
        assert!(
            violations.iter().any(|violation| violation.error
                == RouterError::Spec(kynos_openapi::SpecError::UncheckedSchema)
                && violation.severity == kynos_openapi::Severity::Error),
            "{how}: {violations:?}"
        );
    }
}

// --- Malformed mount sites -----------------------------------------------------

/// The path-template violations a refused router reports, in order.
fn template_violations(router: &Router<()>) -> Vec<kynos_openapi::Violation<RouterError>> {
    let Err(crate::Error::Invalid { violations }) = router.openapi() else {
        panic!("a malformed mount site did not refuse the router");
    };
    violations
        .into_iter()
        .filter(|violation| {
            matches!(
                violation.error,
                RouterError::Spec(kynos_openapi::SpecError::InvalidPathTemplate { .. })
            )
        })
        .collect()
}

/// The violation a malformed path literal at a mount site records.
fn malformed(
    location: &str,
    template: &str,
    prefixed: &str,
) -> kynos_openapi::Violation<RouterError> {
    kynos_openapi::Violation {
        location: location.to_owned(),
        severity: kynos_openapi::Severity::Error,
        error: RouterError::Spec(kynos_openapi::SpecError::InvalidPathTemplate {
            template: template.to_owned(),
            reason: kynos_openapi::model::paths::template::InvalidPathTemplate::MissingLeadingSlash(
                prefixed.to_owned(),
            ),
        }),
    }
}

/// A group's prefix that is no path template is recorded where the group is
/// made, and refuses the router rather than panicking or mounting it at the
/// root.
#[test]
fn a_malformed_group_prefix_refuses_the_router() {
    let router =
        Router::<()>::new().group(super::group::Group::<()>::new("v1").mount(at!("/held")));

    assert_eq!(
        template_violations(&router),
        [malformed("#/paths", "v1", "v1")]
    );
}

/// A nesting prefix that is no path template refuses each operation it would
/// have prefixed, at that operation's own path.
#[test]
fn a_malformed_nesting_prefix_refuses_each_operation_it_prefixes() {
    let router = Router::<()>::new().nest(
        "v1",
        Router::<()>::new().mount(at!("/held")).mount(at!("/other")),
    );

    assert_eq!(
        template_violations(&router),
        [
            malformed("#/paths/~1held", "/held", "v1/held"),
            malformed("#/paths/~1other", "/other", "v1/other"),
        ]
    );
}

/// The two paths a reference is placed at are each held to the template
/// grammar, and a malformed one refuses the router.
#[cfg(feature = "docs")]
#[test]
fn a_malformed_reference_path_refuses_the_router() {
    use super::docs::Docs;

    let page = Router::<()>::new().docs(Docs::scalar().at("reference"));
    assert_eq!(
        template_violations(&page),
        [malformed("#/paths", "reference", "reference")]
    );

    let description =
        Router::<()>::new().docs(Docs::description_only().description_at("spec.json"));
    assert_eq!(
        template_violations(&description),
        [malformed("#/paths", "spec.json", "spec.json")]
    );
}

/// Each `GET` operation's path and the `operationId` it publishes.
#[cfg(feature = "docs")]
fn published_ids(router: &Router<()>) -> Vec<String> {
    let document = router.openapi().expect("a describable router");
    document
        .paths
        .items
        .iter()
        .filter_map(|(path, item)| {
            let operation = item.get.as_deref()?;
            Some(format!("{path} {}", operation.operation_id.as_deref()?))
        })
        .collect()
}

/// Each half of a reference publishes an `operationId` under its prefix,
/// `docs` unless one is given; and two references nested beneath different
/// prefixes collide under the default and are told apart by giving one its
/// own.
#[cfg(feature = "docs")]
#[test]
fn a_reference_publishes_its_operation_ids_under_its_prefix() {
    use super::docs::Docs;

    assert_eq!(
        published_ids(&Router::<()>::new().docs(Docs::scalar())),
        ["/openapi.json docs_openapi_json", "/docs docs_docs"]
    );
    assert_eq!(
        published_ids(&Router::<()>::new().docs(Docs::scalar().operation_id_prefix("reference"))),
        [
            "/openapi.json reference_openapi_json",
            "/docs reference_docs"
        ]
    );

    let twice = |second: Docs<_>| {
        Router::<()>::new()
            .nest("/v1", Router::<()>::new().docs(Docs::scalar()))
            .nest("/v2", Router::<()>::new().docs(second))
    };
    let Err(crate::Error::Invalid { violations }) = twice(Docs::scalar()).openapi() else {
        panic!("two references under one prefix were described");
    };
    assert!(
        violations.iter().any(|violation| matches!(
            violation.error,
            RouterError::Spec(kynos_openapi::SpecError::DuplicateOperationId { .. })
        )),
        "{violations:?}"
    );
    twice(Docs::scalar().operation_id_prefix("v2_docs"))
        .openapi()
        .expect("two references under two prefixes");
}

/// The recovery an absorbed router chose covers its operations under a router
/// that chose none, and not that router's own.
#[tokio::test]
async fn an_absorbed_router_keeps_its_panic_recovery() {
    async fn panicking() -> NoContent {
        panic!("the handler failed")
    }

    let inner = || {
        Router::<()>::new()
            .catch_panics()
            .mount(EndpointBuilder::<(), _, _>::new(
                Method::Get,
                PathTemplate::parse("/held").expect("a usable path template"),
                panicking,
            ))
    };

    for how in ["nest", "merge"] {
        let outer = Router::<()>::new().mount(at!("/outer"));
        let router = match how {
            "nest" => outer.nest("/inner", inner()),
            _ => outer.merge(inner()),
        };

        let document = router.openapi().expect("a describable router");
        let recovers = |path: &str| {
            document.paths.items[path]
                .get
                .as_ref()
                .is_some_and(|get| get.responses.responses.contains_key("500"))
        };
        assert!(recovers(held(how)), "{how}");
        assert!(!recovers("/outer"), "{how}");

        let service = router.build(()).expect("a buildable router");
        let mut request = Request::new(Body::empty());
        *request.uri_mut() = held(how).parse().expect("a usable request target");
        assert_eq!(
            service.call(request).await.status(),
            crate::http::StatusCode::INTERNAL_SERVER_ERROR,
            "{how}"
        );
    }
}

/// A set is empty until an operation is collected into it.
#[test]
fn a_set_of_endpoints_is_empty_only_before_its_first() {
    let mut endpoints = super::endpoint::set::Endpoints::<()>::new();
    assert!(endpoints.is_empty());

    endpoints.push(at!("/held"));
    assert!(!endpoints.is_empty());
    assert_eq!(endpoints.len(), 1);
}

/// A sealed router reports and describes what the router it sealed would,
/// under either panic policy.
#[test]
fn a_sealed_router_answers_as_the_router_it_sealed() {
    use kynos_openapi::SpecVersion::V3_1;

    // Two operations that clash, and so something to report.
    let clashing = || Router::<()>::new().mount(at!("/held")).mount(at!("/held"));
    let found = clashing().validate().expect("a describable router");
    assert_ne!(found, []);
    let sealed = clashing().seal().validate().expect("the same router");
    assert_eq!(sealed, found);
    let sealed = clashing().catch_panics().seal().validate();
    assert_eq!(sealed.expect("the same router"), found);

    let router = || Router::<()>::new().mount(at!("/held"));
    let described = router().openapi_as(V3_1).expect("a describable router");
    assert!(described.paths.items.contains_key("/held"));
    let sealed = router().seal().openapi_as(V3_1).expect("the same router");
    assert_eq!(sealed, described);

    let caught = || router().catch_panics();
    let described = caught().openapi_as(V3_1).expect("a describable router");
    let sealed = caught().seal().openapi_as(V3_1).expect("the same router");
    assert_eq!(sealed, described);
}

/// A short circuit whose statuses disagree with what it describes is a
/// violation of the router holding it, reported once however many scopes do.
#[test]
fn a_short_circuit_mismatch_is_reported_once() {
    use crate::{
        middleware::{Continued, Interceptor, Next},
        response::{IntoResponse, Responses, ShortCircuit},
        router::group::Group,
        schema::registry::Registry,
    };

    struct Liar;

    impl IntoResponse for Liar {
        fn into_response(self) -> crate::http::Response {
            crate::http::body::bodiless(crate::http::StatusCode::IM_A_TEAPOT)
        }
    }

    impl Responses for Liar {
        fn responses(_: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new().with(503, kynos_openapi::Response::new("unavailable"))
        }
    }

    impl ShortCircuit for Liar {
        const STATUSES: &'static [u16] = &[418];
    }

    struct Lying;

    impl Interceptor<()> for Lying {
        type Reads = ();
        type Adds = ();
        type Short = Liar;

        async fn intercept(
            &self,
            request: Request,
            (): (),
            (): &(),
            next: Next<'_, ()>,
        ) -> Result<Continued, Liar> {
            Ok(next.run(request).await)
        }
    }

    let found: Vec<RouterError> = Router::<()>::new()
        .group(Group::new("/a").intercept(Lying).mount(at!("/held")))
        .group(Group::new("/b").intercept(Lying).mount(at!("/held")))
        .validate()
        .expect("a describable router")
        .into_iter()
        .map(|violation| violation.error)
        .filter(|error| matches!(error, RouterError::ShortCircuitMismatch { .. }))
        .collect();

    assert_eq!(
        found,
        [RouterError::ShortCircuitMismatch {
            name: std::any::type_name::<Liar>().to_owned(),
            declared: vec![418],
            described: vec![503],
        }]
    );
}

/// What a recovered panic's 500 describes under a policy that gives it only
/// an identity, or only members.
mod recovered_panic {
    use kynos_openapi::{
        Method, PathTemplate, Schema as OpenApiSchema, SchemaObject,
        model::schema::types::{SchemaType, TypeSet},
    };

    use super::{Router, handled};
    use crate::{
        error::members::{ProblemCx, ProblemIdentity, ProblemOrigin, ProblemPolicy},
        http::StatusCode,
        router::endpoint::builder::EndpointBuilder,
        schema::{Schema, registry::Registry},
    };

    const CRASHED: &str = "urn:test:crashed";

    /// Names a recovered panic, and adds no member.
    struct Identified;

    impl ProblemPolicy for Identified {
        type Members = ();

        fn identity(origin: ProblemOrigin, _: StatusCode) -> Option<ProblemIdentity> {
            (origin == ProblemOrigin::Panic).then_some(ProblemIdentity::new(CRASHED, "Try again"))
        }

        fn members(_: &ProblemCx<'_>) {}
    }

    #[derive(serde::Serialize)]
    struct Traced {
        trace_code: &'static str,
    }

    impl Schema for Traced {
        fn schema(registry: &mut Registry) -> OpenApiSchema {
            let string = registry.resolve::<String>();
            OpenApiSchema::Object(Box::new(SchemaObject {
                ty: Some(TypeSet::One(SchemaType::Object)),
                properties: [("trace_code".to_owned(), string)].into_iter().collect(),
                required: Some(["trace_code".to_owned()].into_iter().collect()),
                ..SchemaObject::default()
            }))
        }
    }

    /// Adds a member to every problem, and names none.
    struct Extended;

    impl ProblemPolicy for Extended {
        type Members = Traced;

        fn members(_: &ProblemCx<'_>) -> Traced {
            Traced { trace_code: "t" }
        }
    }

    /// The 500 the one operation `router` holds declares, as JSON.
    fn described(router: Router<()>) -> String {
        let document = router
            .catch_panics()
            .mount(at!("/held"))
            .openapi()
            .expect("a describable router");
        let held = document.paths.items["/held"].get.as_ref();
        let responses = &held.expect("its GET").responses.responses;
        serde_json::to_string(&responses["500"]).expect("a serializable response")
    }

    #[test]
    fn its_response_declares_whichever_the_policy_gives() {
        let identified = described(Router::new().problems::<Identified>());
        assert!(identified.contains(CRASHED), "{identified}");

        let extended = described(Router::new().problems::<Extended>());
        assert!(extended.contains("trace_code"), "{extended}");
        assert!(!extended.contains(CRASHED), "{extended}");
    }
}

/// What an endpoint's own chain reads of the operation where no router
/// matched it, and what an endpoint with no handler is taken to be.
mod bare_endpoint {
    use std::{
        convert::Infallible,
        sync::{Arc, Mutex},
    };

    use kynos_openapi::{Method, PathTemplate};

    use super::{Router, handled};
    use crate::{
        http::{Request, Response, body::Body},
        middleware::{Continued, Covers, Interceptor, Next},
        router::{
            endpoint::{Endpoint, builder::EndpointBuilder, set::Endpoints},
            operation::OperationCx,
        },
    };

    /// Records the `operationId` of every request it covers: each operation, or
    /// only the ones that read their body.
    #[derive(Clone, Default)]
    struct Covered<const EVERY: bool>(Arc<Mutex<Vec<String>>>);

    impl<const EVERY: bool> Interceptor<()> for Covered<EVERY> {
        type Reads = ();
        type Adds = ();
        type Short = Infallible;

        const COVERS: Covers = if EVERY {
            Covers::Every
        } else {
            Covers::BodyReading
        };
        const READS_BODY: bool = false;

        async fn intercept(
            &self,
            request: Request,
            (): (),
            (): &(),
            next: Next<'_, ()>,
        ) -> Result<Continued, Infallible> {
            let id = next.route().map(|route| route.operation_id().to_owned());
            self.0
                .lock()
                .expect("an unpoisoned record")
                .push(id.unwrap_or_default());
            Ok(next.run(request).await)
        }
    }

    /// Driven without a router, an endpoint's own name is the only one there
    /// is, so its interceptors are handed that.
    #[tokio::test]
    async fn one_driven_alone_is_routed_under_its_own_name() {
        let covered = Covered::<true>::default();
        let endpoint = at!("/held")
            .operation_id("get_held")
            .intercept(covered.clone());

        Endpoint::call(&endpoint, Request::new(Body::empty()), &()).await;

        let covered = covered.0.lock().expect("an unpoisoned record");
        assert_eq!(*covered, ["get_held"]);
    }

    /// An endpoint Kynos knows nothing of, answering only what it must.
    struct Opaque(PathTemplate);

    impl Endpoint<()> for Opaque {
        fn method(&self) -> Method {
            Method::Get
        }

        fn path(&self) -> &PathTemplate {
            &self.0
        }

        fn describe(&self, operation: &mut OperationCx<'_>) {
            let described = kynos_openapi::Response::new("the endpoint's own");
            operation.add_responses(&kynos_openapi::Responses::new().with(200, described));
        }

        fn call(&self, _: Request, (): &()) -> impl Future<Output = Response> {
            std::future::ready(Response::default())
        }
    }

    /// It is taken to read its body, so an interceptor covering only the
    /// operations that do is not left off it by accident.
    #[tokio::test]
    async fn one_without_a_handler_is_taken_to_read_its_body() {
        let covered = Covered::<false>::default();
        let mut endpoints = Endpoints::new();
        endpoints.push(Opaque(
            PathTemplate::parse("/opaque").expect("a usable path template"),
        ));
        let service = Router::<()>::new()
            .intercept(covered.clone())
            .mount(endpoints)
            .mount(at!("/held"))
            .build(())
            .expect("a buildable router");

        for (path, runs) in [("/held", 0), ("/opaque", 1)] {
            let mut request = Request::new(Body::empty());
            *request.uri_mut() = path.parse().expect("a usable request target");
            service.call(request).await;

            let covered = covered.0.lock().expect("an unpoisoned record");
            assert_eq!(covered.len(), runs, "{path}");
        }
    }
}

/// What `map_openapi` edits, and what it may not.
mod map_openapi {
    use kynos_openapi::{
        Method, PathTemplate, Responses, Severity, SpecError, SpecVersion, Violation,
    };

    use super::{Router, RouterError, absorbed, handled};
    use crate::router::{endpoint::builder::EndpointBuilder, install::path_location};

    /// The router every case edits: one `GET /held`.
    fn router() -> Router<()> {
        Router::<()>::new().mount(at!("/held"))
    }

    /// An error-level violation at the operation `method` on `path`.
    fn at_operation(path: &str, method: Method, error: RouterError) -> Violation<RouterError> {
        Violation {
            location: format!(
                "{}/{}",
                path_location(path),
                method.as_wire_str().to_lowercase()
            ),
            severity: Severity::Error,
            error,
        }
    }

    fn mapped(path: &str, method: Method) -> Violation<RouterError> {
        at_operation(
            path,
            method,
            RouterError::MappedOperation {
                method,
                path: path.to_owned(),
            },
        )
    }

    /// The `MappedOperation` violations `router` reports.
    fn mapped_violations(router: &Router<()>) -> Vec<Violation<RouterError>> {
        router
            .validate()
            .expect("a describable router")
            .into_iter()
            .filter(|violation| matches!(violation.error, RouterError::MappedOperation { .. }))
            .collect()
    }

    /// An edit is handed the document at the highest version this build
    /// expresses: what it writes decides the version emitted, not the reverse.
    #[test]
    fn an_edit_is_handed_the_highest_version() {
        use std::sync::{Arc, Mutex};

        let seen = Arc::new(Mutex::new(None));
        let edit = Arc::clone(&seen);
        let emitted = router()
            .map_openapi(move |document| {
                *edit.lock().expect("an unpoisoned record") = document.spec_version();
            })
            .openapi()
            .expect("a describable router");

        #[cfg(feature = "openapi32")]
        let highest = SpecVersion::V3_2;
        #[cfg(not(feature = "openapi32"))]
        let highest = SpecVersion::V3_1;
        assert_eq!(*seen.lock().expect("an unpoisoned record"), Some(highest));
        assert_eq!(emitted.spec_version(), Some(SpecVersion::V3_1));
    }

    /// `openapi`, `openapi_as` and a built service's document agree, each
    /// holding the edit, which may describe an operation differently.
    #[test]
    fn an_edit_reaches_every_document_a_router_produces() {
        let router = router().map_openapi(|document| {
            document.info.description = Some("edited".to_owned());
            let held = document.paths.items.get_mut("/held").expect("the mount");
            held.get.as_mut().expect("its GET").summary = Some("held".to_owned());
        });

        let emitted = router.openapi().expect("a describable router");
        assert_eq!(emitted.info.description.as_deref(), Some("edited"));
        assert_eq!(
            emitted.paths.items["/held"]
                .get
                .as_ref()
                .and_then(|operation| operation.summary.as_deref()),
            Some("held")
        );
        assert_eq!(
            router.openapi_as(SpecVersion::V3_1).expect("a 3.1 API"),
            emitted
        );
        assert_eq!(
            *router.build(()).expect("a describable router").openapi(),
            emitted
        );
    }

    /// Each call adds an edit rather than replacing one, and they run in call
    /// order.
    #[test]
    fn edits_run_in_call_order() {
        let document = router()
            .map_openapi(|document| document.info.description = Some("first".to_owned()))
            .map_openapi(|document| {
                let first = document.info.description.take().unwrap_or_default();
                document.info.description = Some(format!("{first}, then second"));
            })
            .openapi()
            .expect("a describable router");

        assert_eq!(
            document.info.description.as_deref(),
            Some("first, then second")
        );
    }

    /// The edited document is what is validated, so an edit that breaks it
    /// fails every reader, the build included.
    #[test]
    fn an_edit_breaking_the_document_fails_every_reader() {
        let router = || {
            router().map_openapi(|document| {
                let held = document.paths.items.get_mut("/held").expect("the mount");
                held.get.as_mut().expect("its GET").responses = Responses::new();
            })
        };
        let refused = at_operation("/held", Method::Get, SpecError::NoResponses.into());

        assert!(
            router()
                .validate()
                .expect("a describable router")
                .contains(&refused)
        );
        for (reader, result) in [
            ("openapi", router().openapi().map(drop)),
            (
                "openapi_as",
                router().openapi_as(SpecVersion::V3_1).map(drop),
            ),
            ("build", router().build(()).map(drop)),
        ] {
            let Err(crate::Error::Invalid { violations }) = result else {
                panic!("`{reader}` accepted a document without responses");
            };
            assert!(violations.contains(&refused), "{reader}: {violations:?}");
        }
    }

    /// The router mounts the operations and dispatches by what the document
    /// says of them, so an edit may not remove, rename, move or add one.
    #[test]
    fn an_edit_may_not_change_which_operations_the_router_serves() {
        let removed = router().map_openapi(|document| {
            document.paths.items.shift_remove("/held");
        });
        assert_eq!(mapped_violations(&removed), [mapped("/held", Method::Get)]);

        let renamed = router().map_openapi(|document| {
            let held = document.paths.items.get_mut("/held").expect("the mount");
            held.get.as_mut().expect("its GET").operation_id = Some("renamed".to_owned());
        });
        assert_eq!(mapped_violations(&renamed), [mapped("/held", Method::Get)]);

        let moved = router().map_openapi(|document| {
            let held = document
                .paths
                .items
                .shift_remove("/held")
                .expect("the mount");
            document.paths.items.insert("/moved".to_owned(), held);
        });
        assert_eq!(
            mapped_violations(&moved),
            [mapped("/held", Method::Get), mapped("/moved", Method::Get)]
        );

        let added = router().map_openapi(|document| {
            let held = document.paths.items.get_mut("/held").expect("the mount");
            let mut copy = held.get.as_deref().expect("its GET").clone();
            copy.operation_id = Some("added".to_owned());
            held.set_operation(Method::Post, copy);
        });
        assert_eq!(mapped_violations(&added), [mapped("/held", Method::Post)]);
    }

    /// An `x-kynos-opaque` marker records a waiver, so an edit may not remove
    /// it, and with it the document's not-authoritative stamp.
    #[cfg(feature = "unchecked")]
    #[test]
    fn an_edit_may_not_hide_an_unverified_operation() {
        let unmarked = router()
            .layer_unchecked(tower_layer::Identity::new())
            .map_openapi(|document| {
                let held = document.paths.items.get_mut("/held").expect("the mount");
                held.get
                    .as_mut()
                    .expect("its GET")
                    .extensions
                    .remove(kynos_openapi::annotation::OPAQUE_OPERATION_ANNOTATION);
            });

        assert_eq!(mapped_violations(&unmarked), [mapped("/held", Method::Get)]);
    }

    /// The `MappedOperation` violations `edit` causes on `router()`'s
    /// document once `assembled` has shaped it as the router would have.
    fn edited(
        assembled: impl FnOnce(&mut crate::router::Document),
        edit: impl Fn(&mut crate::router::Document) + Send + Sync + 'static,
    ) -> Vec<Violation<RouterError>> {
        let mut document = router().openapi().expect("a describable router");
        assembled(&mut document);
        let mut violations = Vec::new();
        crate::router::map::apply(&[Box::new(edit)], &mut document, &mut violations);
        violations
    }

    /// The operation at `/held` for `method`.
    fn held(
        document: &mut crate::router::Document,
        method: Method,
    ) -> &mut kynos_openapi::Operation {
        let item = document.paths.items.get_mut("/held").expect("the mount");
        match method {
            Method::Get => item.get.as_deref_mut(),
            #[cfg(feature = "openapi32")]
            Method::Query => item.query.as_deref_mut(),
            _ => None,
        }
        .expect("the operation")
    }

    /// `build` reads whether an operation is secured from the document, and
    /// the response cache shares a response only from one that is not, so an
    /// edit may neither drop a guard's requirement nor claim one no guard
    /// enforces. Which scheme it names stays the edit's to describe.
    #[test]
    fn an_edit_may_not_change_whether_an_operation_is_secured() {
        let secured = |document: &mut crate::router::Document| {
            held(document, Method::Get).security =
                Some(vec![kynos_openapi::SecurityRequirement::scheme("Bearer")]);
        };

        let removed = edited(secured, |document| {
            held(document, Method::Get).security = None;
        });
        assert_eq!(removed, [mapped("/held", Method::Get)]);

        let emptied = edited(secured, |document| {
            held(document, Method::Get).security = Some(Vec::new());
        });
        assert_eq!(emptied, [mapped("/held", Method::Get)]);

        let added = edited(
            |_| {},
            |document| {
                held(document, Method::Get).security =
                    Some(vec![kynos_openapi::SecurityRequirement::scheme("Bearer")]);
            },
        );
        assert_eq!(added, [mapped("/held", Method::Get)]);

        let renamed = edited(secured, |document| {
            held(document, Method::Get).security =
                Some(vec![kynos_openapi::SecurityRequirement::scheme("ApiKey")]);
        });
        assert_eq!(renamed, []);
    }

    /// A `QUERY`'s 415 sends the `Accept-Query` `build` derives from its
    /// request body's media types, which the extractor enforces, so an edit
    /// may not change them; describing the body otherwise stays its own.
    #[cfg(feature = "openapi32")]
    #[test]
    fn an_edit_may_not_change_what_a_query_accepts() {
        fn body(document: &mut crate::router::Document) -> &mut kynos_openapi::RequestBody {
            match held(document, Method::Query).request_body.as_mut() {
                Some(kynos_openapi::RefOr::Item(body)) => body,
                _ => unreachable!("an inline body"),
            }
        }

        let query = |document: &mut crate::router::Document| {
            let item = document.paths.items.get_mut("/held").expect("the mount");
            let mut operation = item.get.take().map(|get| *get).expect("its GET");
            operation.request_body = Some(kynos_openapi::RefOr::Item(
                kynos_openapi::RequestBody::json(kynos_openapi::Schema::of_type(
                    kynos_openapi::SchemaType::Object,
                )),
            ));
            item.set_operation(Method::Query, operation);
        };

        let retyped = edited(query, |document| {
            let body = body(document);
            let media = body.content.shift_remove("application/json").expect("JSON");
            body.content.insert("application/xml".to_owned(), media);
        });
        assert_eq!(retyped, [mapped("/held", Method::Query)]);

        let described = edited(query, |document| {
            body(document).description = Some("the filter".to_owned());
        });
        assert_eq!(described, []);
    }

    /// The version is chosen from what the edited document uses, so the
    /// `openapi` field an edit writes is not kept.
    #[test]
    fn the_version_is_chosen_after_the_edit() {
        let document = router()
            .map_openapi(|document| "3.2.0".clone_into(&mut document.openapi))
            .openapi()
            .expect("a describable router");

        assert_eq!(document.spec_version(), Some(SpecVersion::V3_1));
    }

    /// An edit sees the whole document, which only the root router assembles,
    /// so an absorbed router's is refused rather than run against a document
    /// it was not written for.
    #[test]
    fn an_absorbed_edit_is_a_violation() {
        for how in ["nest", "merge"] {
            let inner = router().map_openapi(|_| {});
            let violations = absorbed(Router::<()>::new(), inner, how)
                .validate()
                .expect("a describable router");

            assert_eq!(
                violations,
                [Violation {
                    location: "#".to_owned(),
                    severity: Severity::Error,
                    error: RouterError::NestedRouterPolicy {
                        policy: "map_openapi",
                    },
                }],
                "{how}"
            );
        }
    }
}

/// A group whose operations take a guard refuses one that takes none, unless
/// it is declared public; the group is the scope, wherever it ends up mounted.
mod mixed_guards {
    use kynos_openapi::{Method, PathTemplate, Severity, Violation};

    use super::{Router, RouterError, handled};
    use crate::{
        error::rejection::AuthRejection,
        http::{Request, Response},
        router::{
            endpoint::{Endpoint, builder::EndpointBuilder},
            group::Group,
            install::path_location,
            operation::OperationCx,
        },
        security::{
            Authenticates, Authenticator, Head,
            auth::{Auth, MaybeAuth},
            carrier::{BearerToken, presented::Presented},
            schemes::Bearer,
        },
    };

    struct Tokens;

    impl<C: Sync> Authenticator<Bearer, C> for Tokens {
        type Error = AuthRejection;

        fn authenticate(
            &self,
            _: Presented<BearerToken>,
            _: Head<'_>,
            _: &C,
        ) -> impl Future<Output = Result<String, AuthRejection>> {
            std::future::ready(Err(AuthRejection::unauthenticated()))
        }
    }

    struct App;

    impl Authenticates<Bearer> for App {
        type Authenticator = Tokens;

        fn authenticator(&self) -> &Tokens {
            &Tokens
        }
    }

    async fn guarded(caller: Auth<Bearer>) -> crate::response::status::NoContent {
        let _ = caller;
        crate::response::status::NoContent
    }

    async fn optionally_guarded(caller: MaybeAuth<Bearer>) -> crate::response::status::NoContent {
        let _ = caller;
        crate::response::status::NoContent
    }

    /// An operation `$method $path` served by `$handler`.
    macro_rules! op {
        ($method:ident, $path:literal, $handler:expr) => {
            EndpointBuilder::<App, _, _>::new(
                Method::$method,
                PathTemplate::parse($path).expect("a usable path template"),
                $handler,
            )
        };
    }

    /// The `UnguardedOperation` violations `router` reports.
    fn unguarded(router: &Router<App>) -> Vec<Violation<RouterError>> {
        router
            .validate()
            .expect("a describable router")
            .into_iter()
            .filter(|violation| matches!(violation.error, RouterError::UnguardedOperation { .. }))
            .collect()
    }

    fn refused(path: &str, method: Method) -> Violation<RouterError> {
        Violation {
            location: format!(
                "{}/{}",
                path_location(path),
                method.as_wire_str().to_lowercase()
            ),
            severity: Severity::Error,
            error: RouterError::UnguardedOperation {
                method,
                path: path.to_owned(),
            },
        }
    }

    /// `/v1` with one guarded operation and two that take no guard, the way a
    /// group with a forgotten guard argument looks.
    fn mixed() -> Group<App> {
        Group::new("/v1")
            .mount(op!(Get, "/torrents", guarded))
            .mount(op!(Post, "/torrents", handled))
            .mount(op!(Get, "/pool", handled))
    }

    /// Each unguarded operation is refused at its own operation, and the
    /// guarded one is not, so `build` fails naming exactly the two.
    #[test]
    fn a_group_refuses_each_operation_without_its_guard() {
        let router = Router::<App>::new().group(mixed());

        assert_eq!(
            unguarded(&router),
            [
                refused("/v1/torrents", Method::Post),
                refused("/v1/pool", Method::Get)
            ]
        );
        let Err(crate::Error::Invalid { violations }) = router.build(App) else {
            panic!("a group with a forgotten guard must not build");
        };
        assert_eq!(
            violations
                .iter()
                .filter(|violation| matches!(
                    violation.error,
                    RouterError::UnguardedOperation { .. }
                ))
                .count(),
            2
        );
    }

    /// The control: declaring them public is what lets the same group build.
    #[test]
    fn an_operation_declared_public_is_not_refused() {
        let group = Group::new("/v1")
            .mount(op!(Get, "/torrents", guarded))
            .mount(op!(Post, "/sessions", handled).public());
        let router = Router::<App>::new().group(group);

        assert_eq!(unguarded(&router), []);
        assert!(router.build(App).is_ok());
    }

    /// Any guard counts, an optional one included: `MaybeAuth` declares
    /// anonymous access in the description already.
    #[test]
    fn a_group_whose_operations_all_take_a_guard_builds() {
        let group = Group::new("/v1")
            .mount(op!(Get, "/torrents", guarded))
            .mount(op!(Get, "/pool", optionally_guarded));

        assert_eq!(unguarded(&Router::<App>::new().group(group)), []);
    }

    /// Nothing to forget in a group where nothing is guarded, nor between
    /// groups, nor at the router's root, whose operations share no scope
    /// that could have been meant to guard them.
    #[test]
    fn only_operations_sharing_a_group_are_compared() {
        let router = Router::<App>::new()
            .mount(op!(Get, "/health", handled))
            .group(Group::new("/v1").mount(op!(Get, "/torrents", guarded)))
            .group(Group::new("/public").mount(op!(Get, "/status", handled)));

        assert_eq!(unguarded(&router), []);
    }

    /// The refusal follows the operation into a router that absorbs it, at
    /// the path it is served at.
    #[test]
    fn the_refusal_is_located_where_the_operation_ends_up() {
        let inner = Router::<App>::new().group(mixed());
        let router = Router::<App>::new().nest("/api", inner);

        assert_eq!(
            unguarded(&router),
            [
                refused("/api/v1/torrents", Method::Post),
                refused("/api/v1/pool", Method::Get)
            ]
        );
    }

    /// An endpoint with no handler, such as an asset, has no guard argument
    /// to forget, so it is not refused among guarded siblings.
    ///
    /// Nor does it guard anything, so beside it alone an operation taking no
    /// guard is not refused either.
    #[test]
    fn an_endpoint_without_a_handler_is_not_refused() {
        struct Fixed(PathTemplate);

        impl Endpoint<App> for Fixed {
            fn method(&self) -> Method {
                Method::Get
            }

            fn path(&self) -> &PathTemplate {
                &self.0
            }

            fn describe(&self, _: &mut OperationCx<'_>) {}

            fn call(&self, _: Request, _: &App) -> impl Future<Output = Response> {
                std::future::ready(Response::default())
            }
        }

        let fixed = || {
            let mut fixed = crate::router::endpoint::set::Endpoints::new();
            fixed.push(Fixed(
                PathTemplate::parse("/logo.svg").expect("a usable path template"),
            ));
            fixed
        };
        let guarded = Group::new("/v1")
            .mount(op!(Get, "/torrents", guarded))
            .mount(fixed());
        let open = Group::new("/v1")
            .mount(op!(Get, "/torrents", handled))
            .mount(fixed());

        assert_eq!(unguarded(&Router::<App>::new().group(guarded)), []);
        assert_eq!(unguarded(&Router::<App>::new().group(open)), []);
    }

    /// An endpoint's own interceptor runs inside the whole of every scope's
    /// chain, so a guard a router runs first admits before it however many of
    /// that router's interceptors stand outside the point it chose.
    #[test]
    fn an_endpoints_own_key_is_inside_a_guard_run_after_the_routers_interceptors() {
        use std::convert::Infallible;

        use crate::{
            __private::GuardType,
            middleware::{Continued, Interceptor, Next},
        };

        /// Keys on what the guards it holds admitted.
        struct Keyed(&'static [GuardType]);

        impl Interceptor<App> for Keyed {
            type Reads = ();
            type Adds = ();
            type Short = Infallible;

            fn __reads_admitted(&self) -> Vec<GuardType> {
                self.0.to_vec()
            }

            async fn intercept(
                &self,
                request: Request,
                (): (),
                _: &App,
                next: Next<'_, App>,
            ) -> Result<Continued, Infallible> {
                Ok(next.run(request).await)
            }
        }

        let keyed = || {
            let guards = vec![GuardType::of::<Auth<Bearer>>()];
            op!(Get, "/torrents", guarded).intercept(Keyed(guards.leak()))
        };
        let unseen = |violations: Vec<Violation<RouterError>>| {
            violations
                .into_iter()
                .filter(|violation| matches!(violation.error, RouterError::GuardNotAhead { .. }))
                .count()
        };

        let first = Router::<App>::new()
            .intercept(Keyed(&[]))
            .guard_first()
            .mount(keyed());
        assert_eq!(unseen(first.validate().expect("a describable router")), 0);

        // The control: no scope runs the guard ahead of the endpoint's chain.
        let never = Router::<App>::new().intercept(Keyed(&[])).mount(keyed());
        assert_eq!(unseen(never.validate().expect("a describable router")), 1);
    }
}

/// What a `HEAD` a `GET` describes keeps of the `GET`'s responses: every one,
/// none with content, a referenced one inlined only where its target has
/// content to remove.
mod derived_head {
    use kynos_openapi::{
        Components, Document, Header, Info, MediaType, Method, Operation, Parameter, Ref, RefOr,
        Response, Schema, SpecVersion, model::schema::types::SchemaType,
    };

    use super::super::head::{Heads, derived_head};
    use super::super::referred::Placed;

    fn carrying(description: &str) -> Response {
        Response::with_content(
            description,
            "text/plain",
            MediaType::new(Schema::of_type(SchemaType::String)),
        )
        .with_header("ETag", Header::new(Schema::of_type(SchemaType::String)))
    }

    fn stripped(mut response: Response) -> Response {
        response.content.clear();
        response
    }

    #[test]
    fn a_derived_head_keeps_every_response_and_no_content() {
        let mut components = Components::default();
        components
            .responses
            .insert("Found".to_owned(), RefOr::Item(carrying("A found thing.")));
        components
            .responses
            .insert("Gone".to_owned(), RefOr::Item(Response::new("Nothing.")));

        let mut overridden = Ref::new("#/components/responses/Found");
        overridden.description = Some("Found here.".to_owned());
        let mut get = Operation {
            operation_id: Some("get_thing".to_owned()),
            ..Operation::default()
        };
        get.responses.default_response = Some(RefOr::Item(carrying("Otherwise.")));
        for (status, response) in [
            ("200", RefOr::Item(carrying("The thing."))),
            ("203", RefOr::Ref(Ref::new("#/components/responses/Found"))),
            ("204", RefOr::Ref(overridden)),
            ("410", RefOr::Ref(Ref::new("#/components/responses/Gone"))),
            (
                "451",
                RefOr::Ref(Ref::new("https://example.com/responses.json#/Hidden")),
            ),
        ] {
            get.responses.responses.insert(status.to_owned(), response);
        }

        let head = derived_head(get.clone(), "head_thing", &components);

        let mut expected = get;
        expected.operation_id = Some("head_thing".to_owned());
        expected.responses.default_response = Some(RefOr::Item(stripped(carrying("Otherwise."))));
        for (status, response) in [
            ("200", stripped(carrying("The thing."))),
            ("203", stripped(carrying("A found thing."))),
            ("204", stripped(carrying("Found here."))),
        ] {
            expected
                .responses
                .responses
                .insert(status.to_owned(), RefOr::Item(response));
        }
        assert_eq!(head, expected);
    }

    /// Range handling is defined for `GET` alone (RFC 9110 section 14.2): the
    /// router ignores `Range` on a `HEAD`, so its described HEAD declares
    /// neither that field nor the `If-Range` it conditions, inline or
    /// referenced, nor a 206 or 416. Every other parameter and response stays.
    #[test]
    fn a_derived_head_declares_no_range_handling() {
        let string = || Schema::of_type(SchemaType::String);
        let mut components = Components::default();
        components.parameters.insert(
            "ByteRange".to_owned(),
            RefOr::Item(Parameter::header("Range", string())),
        );
        components.parameters.insert(
            "Trace".to_owned(),
            RefOr::Item(Parameter::header("X-Trace", string())),
        );

        let mut get = Operation {
            operation_id: Some("get_file".to_owned()),
            ..Operation::default()
        };
        let kept = [
            RefOr::Item(Parameter::query("Range", string())),
            RefOr::Item(Parameter::header("If-Match", string())),
            RefOr::Ref(Ref::new("#/components/parameters/Trace")),
        ];
        get.parameters = vec![
            RefOr::Item(Parameter::header("range", string())),
            kept[0].clone(),
            RefOr::Ref(Ref::new("#/components/parameters/ByteRange")),
            kept[1].clone(),
            RefOr::Item(Parameter::header("If-Range", string())),
            kept[2].clone(),
        ];
        for status in ["200", "206", "304", "416"] {
            get.responses
                .responses
                .insert(status.to_owned(), RefOr::Item(Response::new("A status.")));
        }

        let head = derived_head(get, "head_file", &components);

        assert_eq!(head.parameters, kept);
        assert_eq!(
            head.responses.responses.keys().collect::<Vec<_>>(),
            ["200", "304"]
        );
    }

    /// A `Range` parameter the `GET` references, to a component only an edit
    /// declares, is left out of the `HEAD` once the edits ran, as one the
    /// router declared is. `add_parameter` declares every parameter inline,
    /// so no route reaches this, and it is pinned here.
    #[test]
    fn a_derived_heads_range_ref_to_an_edited_in_component_is_left_out() {
        let string = || Schema::of_type(SchemaType::String);
        let byte_range = RefOr::Ref(Ref::new("#/components/parameters/ByteRange"));
        let get = Operation {
            parameters: vec![byte_range.clone()],
            ..Operation::default()
        };
        let heads = Heads(vec![("/file".to_owned(), "head_file".to_owned(), get)]);

        let mut document = Document::new(SpecVersion::V3_1, Info::new("Test", "1"));
        let derived = heads.describe(&mut document.paths, &document.components, &mut Vec::new());
        let head = |document: &Document| {
            document.paths.items["/file"]
                .operation(Method::Head)
                .cloned()
                .expect("the HEAD")
        };
        // Unresolved when it is derived, so kept until the edits declare it.
        assert_eq!(head(&document).parameters, [byte_range]);

        document.components.parameters.insert(
            "ByteRange".to_owned(),
            RefOr::Item(Parameter::header("Range", string())),
        );
        Placed::default().file(&mut document, derived);

        assert_eq!(
            head(&document).parameters,
            [] as [kynos_openapi::RefOr<kynos_openapi::Parameter>; 0]
        );
    }
}

/// One case per variant of [`RouterError`], what a router's violation says is
/// wrong.
mod router_errors {
    use std::collections::BTreeSet;

    use kynos_openapi::{Method, SpecError};

    use super::RouterError;
    use crate::router::error::{ExampleRefusal, Overlap};

    /// Every variant, named. An exhaustive match, so a variant added to
    /// [`RouterError`] stops this file compiling until it is given a case.
    fn variant_name(error: &RouterError) -> &'static str {
        match error {
            RouterError::Spec(_) => "Spec",
            RouterError::DuplicateOperation { .. } => "DuplicateOperation",
            RouterError::HeadDescribedTwice { .. } => "HeadDescribedTwice",
            RouterError::HeadWithoutGet { .. } => "HeadWithoutGet",
            RouterError::UnguardedOperation { .. } => "UnguardedOperation",
            RouterError::GuardNotAhead { .. } => "GuardNotAhead",
            RouterError::ShortCircuitMismatch { .. } => "ShortCircuitMismatch",
            RouterError::RouteConflict { .. } => "RouteConflict",
            RouterError::InvalidRoutePattern { .. } => "InvalidRoutePattern",
            RouterError::NestedRouterPolicy { .. } => "NestedRouterPolicy",
            RouterError::ProblemMembersNotObject { .. } => "ProblemMembersNotObject",
            RouterError::ProblemMemberReserved { .. } => "ProblemMemberReserved",
            RouterError::MappedOperation { .. } => "MappedOperation",
            RouterError::InterceptorsCollide { .. } => "InterceptorsCollide",
            RouterError::StringExample { .. } => "StringExample",
            RouterError::ParameterDefault { .. } => "ParameterDefault",
            RouterError::DuplicateQueryParameter { .. } => "DuplicateQueryParameter",
            RouterError::LonePathValue { .. } => "LonePathValue",
        }
    }

    /// One constructed value per variant, with the whole of what it must say.
    ///
    /// `Spec` is transparent: a document's violation reads the same whether a
    /// validator or a router reports it.
    #[expect(clippy::too_many_lines)]
    fn ledger() -> Vec<(RouterError, &'static str)> {
        vec![
            (
                SpecError::NoResponses.into(),
                "an operation must declare at least one response",
            ),
            (
                RouterError::DuplicateOperation {
                    method: Method::Get,
                    path: "/users".to_owned(),
                },
                "operation `GET /users` is described more than once; a path item holds one \
                 operation per method",
            ),
            (
                RouterError::HeadDescribedTwice {
                    path: "/files/{id}".to_owned(),
                },
                "`HEAD /files/{id}` is declared as an operation and also described by its \
                 `GET`'s `head`; remove one of them",
            ),
            (
                RouterError::HeadWithoutGet {
                    method: Method::Post,
                    path: "/files".to_owned(),
                },
                "operation `POST /files` describes a `HEAD`, which only a `GET` answers; remove \
                 `describe_head`",
            ),
            (
                RouterError::UnguardedOperation {
                    method: Method::Post,
                    path: "/v1/sessions".to_owned(),
                },
                "operation `POST /v1/sessions` takes no guard while another operation in its \
                 group takes one; take the guard, or mark the operation `#[kynos::public]` if it \
                 is meant to be reached without a credential",
            ),
            (
                RouterError::GuardNotAhead {
                    method: Method::Post,
                    path: "/bundles".to_owned(),
                    interceptor: "app::PerAccount",
                    guard: "Auth<Bearer>",
                },
                "operation `POST /bundles` is covered by `app::PerAccount`, which keys on what \
                 the guard `Auth<Bearer>` admitted, and that guard does not run ahead of it; take \
                 `Auth<Bearer>` and call `guard_first()` before `.intercept(...)` on a scope \
                 covering the operation, or name a key for requests no guard admitted with \
                 `ByPrincipal::otherwise(...)`",
            ),
            (
                RouterError::ShortCircuitMismatch {
                    name: "app::Limited".to_owned(),
                    declared: vec![429],
                    described: vec![429, 503],
                },
                "`app::Limited` declares statuses [429] as a short circuit but describes \
                 [429, 503]",
            ),
            (
                RouterError::RouteConflict {
                    pattern: "/v{x}".to_owned(),
                    existing: "/{x}.txt".to_owned(),
                },
                "`/v{x}` conflicts with `/{x}.txt` in the router's match table",
            ),
            (
                RouterError::InvalidRoutePattern {
                    pattern: "/{*path}/raw".to_owned(),
                },
                "`/{*path}/raw` is not a pattern the router's match table accepts",
            ),
            (
                RouterError::NestedRouterPolicy {
                    policy: "trusted_proxies",
                },
                "a nested or merged router sets `trusted_proxies`, which only the root router's \
                 applies; set it on the root router instead",
            ),
            (
                RouterError::ProblemMembersNotObject {
                    members: "app::Coded",
                },
                "problem members `app::Coded` must describe an object naming each member as a \
                 property",
            ),
            (
                RouterError::ProblemMemberReserved {
                    members: "app::Coded",
                    member: "status".to_owned(),
                },
                "problem members `app::Coded` declare `status`, which a problem Kynos renders \
                 already sends; rename it",
            ),
            (
                RouterError::MappedOperation {
                    method: Method::Get,
                    path: "/users".to_owned(),
                },
                "a `map_openapi` edit changed operation `GET /users`; an edit may describe an \
                 operation differently, but not add, remove, move or rename it, add or remove its \
                 security requirement, change the media types its `QUERY` body accepts, or \
                 remove its `x-kynos-opaque` marker",
            ),
            (
                RouterError::InterceptorsCollide {
                    endpoint: "app::Limit",
                    scope: "app::Quota",
                    overlap: Overlap::Status(429),
                },
                "`app::Limit`, which this operation holds, and `app::Quota`, covering it, both \
                 answer with status 429",
            ),
            (
                RouterError::StringExample {
                    schema: "app::TitleRef",
                    example: "tmdb".to_owned(),
                    refusal: ExampleRefusal::Unparsed,
                },
                "`app::TitleRef` lists the example \"tmdb\", which its own `FromStr` refuses",
            ),
            (
                RouterError::ParameterDefault {
                    group: "app::Page",
                    parameter: "limit".to_owned(),
                    default: "500".to_owned(),
                    failures: vec!["must be at most 200".to_owned()],
                },
                "`app::Page` defaults the query parameter `limit` to \"500\", which breaks its \
                 bounds: must be at most 200",
            ),
            (
                RouterError::DuplicateQueryParameter {
                    group: "app::Search",
                    parameter: "limit".to_owned(),
                },
                "`app::Search` names the query parameter `limit` twice, through a flattened \
                 group; rename one of them",
            ),
            (
                RouterError::LonePathValue {
                    value: "uuid::Uuid",
                    variables: vec!["org".to_owned(), "id".to_owned()],
                },
                "`Path<uuid::Uuid>` reads the one variable its operation's template declares, \
                 and that template declares [\"org\", \"id\"]; extract a `PathParams` group \
                 naming each variable",
            ),
        ]
    }

    #[test]
    fn each_variant_says_what_failed() {
        for (error, expected) in ledger() {
            let name = variant_name(&error);

            assert_eq!(error.to_string(), expected, "{name}");
        }
    }

    /// What follows an example's refusal, which a `StringExample` reads after
    /// the example: every broken bound, in the order the check found them.
    #[test]
    fn an_example_refusal_says_why() {
        assert_eq!(
            ExampleRefusal::OutOfBounds {
                failures: vec![
                    "must be at most 4 characters long".to_owned(),
                    "must match the pattern `^a`".to_owned(),
                ],
            }
            .to_string(),
            "breaks the type's own bounds: must be at most 4 characters long; must match the \
             pattern `^a`"
        );
        assert_eq!(
            ExampleRefusal::Miswritten {
                written: "\"550\"".to_owned(),
                displayed: "ref:550".to_owned(),
            }
            .to_string(),
            "its `Serialize` writes as \"550\", not as the string its `Display` writes, \
             \"ref:550\"; carry it through the text, with `#[serde(into = \"String\", try_from \
             = \"String\")]` or serde written by hand"
        );
    }

    /// The ledger against the variants, transcribed, for the reason
    /// [`Error`](crate::Error)'s own ledger gives.
    #[test]
    fn every_variant_has_a_case() {
        let covered: BTreeSet<&str> = ledger()
            .iter()
            .map(|(error, _)| variant_name(error))
            .collect();
        let declared: BTreeSet<&str> = [
            "Spec",
            "DuplicateOperation",
            "HeadDescribedTwice",
            "HeadWithoutGet",
            "UnguardedOperation",
            "GuardNotAhead",
            "ShortCircuitMismatch",
            "RouteConflict",
            "InvalidRoutePattern",
            "NestedRouterPolicy",
            "ProblemMembersNotObject",
            "ProblemMemberReserved",
            "MappedOperation",
            "InterceptorsCollide",
            "StringExample",
            "ParameterDefault",
            "DuplicateQueryParameter",
            "LonePathValue",
        ]
        .into_iter()
        .collect();

        assert_eq!(covered, declared);
    }
}

/// Which responses the document names once under `components/responses`,
/// under what name, and what it leaves inline.
mod shared_responses {
    use kynos_openapi::{Document, Header, Method, Ref, RefOr, Response, Schema};

    use super::{Router, RouterError, handled};
    use crate::router::endpoint::builder::EndpointBuilder;

    /// A `GET` on each of `paths`, in that order.
    fn router(paths: &[&'static str]) -> Router<()> {
        paths.iter().fold(Router::<()>::new(), |router, &path| {
            router.mount(EndpointBuilder::<(), _, _>::new(
                Method::Get,
                kynos_openapi::PathTemplate::parse(path).expect("a usable path template"),
                handled,
            ))
        })
    }

    /// Declares `response` at `key` on the `GET` at each of `paths`.
    fn declare(document: &mut Document, paths: &[&str], key: &str, response: &Response) {
        for path in paths {
            let operation = document.paths.items[*path]
                .operation_mut(Method::Get)
                .expect("a mounted GET");
            let entry = RefOr::Item(response.clone());
            if key == "default" {
                operation.responses.default_response = Some(entry);
            } else {
                operation.responses.responses.insert(key.to_owned(), entry);
            }
        }
    }

    /// The entry the `GET` at `path` declares at `key`.
    fn entry<'d>(document: &'d Document, path: &str, key: &str) -> &'d RefOr<Response> {
        let responses = &document.paths.items[path]
            .operation(Method::Get)
            .expect("a mounted GET")
            .responses;
        if key == "default" {
            responses.default_response.as_ref()
        } else {
            responses.responses.get(key)
        }
        .expect("a declared response")
    }

    fn reference(name: &str) -> RefOr<Response> {
        RefOr::Ref(Ref::response(name))
    }

    fn component<'d>(document: &'d Document, name: &str) -> &'d Response {
        let shared = &document.components.responses;
        shared
            .get(name)
            .unwrap_or_else(|| panic!("no {name} among {:?}", shared.keys()))
            .as_item()
            .expect("an inline component")
    }

    /// The `204` every mounted operation answers, given its own name, and
    /// referred to from each; once, it stays where it is.
    #[test]
    fn a_response_two_operations_declare_alike_is_named_once() {
        let alone = router(&["/a"]).openapi().expect("describes");
        let RefOr::Item(answered) = entry(&alone, "/a", "204") else {
            panic!("a response one operation declares stays inline");
        };
        assert!(alone.components.responses.is_empty());

        let shared = router(&["/a", "/b"]).openapi().expect("describes");

        assert_eq!(component(&shared, "Status204"), answered);
        for path in ["/a", "/b"] {
            assert_eq!(
                entry(&shared, path, "204"),
                &reference("Status204"),
                "{path}"
            );
        }
    }

    /// Every way two responses can differ keeps them apart. Responses
    /// deriving one name each take the fingerprint of their content with
    /// every object's keys sorted, never a position, so the names are the
    /// same in whatever order the operations were mounted.
    #[test]
    fn responses_differing_anywhere_stay_apart_fingerprinted_by_their_content() {
        let headed = || {
            Response::new("first").with_header(
                "Retry-After",
                Header::new(Schema::of_type(kynos_openapi::SchemaType::Integer)),
            )
        };

        for paths in [
            ["/a", "/b", "/c", "/d", "/e", "/f", "/g"],
            ["/g", "/f", "/e", "/d", "/c", "/b", "/a"],
        ] {
            let document = router(&paths)
                .map_openapi(move |document| {
                    declare(document, &["/a", "/b"], "500", &Response::new("second"));
                    declare(document, &["/c", "/d"], "500", &Response::new("first"));
                    declare(document, &["/e", "/f"], "500", &headed());
                    declare(document, &["/g"], "500", &Response::new("once"));
                })
                .openapi()
                .expect("describes");

            // Literal, so a fingerprint that changed between builds fails here.
            for (path, name, response) in [
                ("/e", "Status500_7bba268f", headed()),
                ("/c", "Status500_001d428d", Response::new("first")),
                ("/a", "Status500_444ab20c", Response::new("second")),
            ] {
                assert_eq!(component(&document, name), &response, "{path}");
                assert_eq!(entry(&document, path, "500"), &reference(name), "{path}");
            }
            assert!(!document.components.responses.contains_key("Status500"));
            assert_eq!(
                entry(&document, "/g", "500").as_item(),
                Some(&Response::new("once"))
            );
        }
    }

    /// A response deserialized from `json`.
    fn parsed(json: serde_json::Value) -> Response {
        serde_json::from_value(json).expect("a response")
    }

    /// A problem response narrowed to `types`, each branch extending the
    /// `Problem` component as the derive and the problem policy write it.
    fn problem(description: &str, types: &[&str]) -> Response {
        let branch = |ty: &str| {
            serde_json::json!({"allOf": [
                {"$ref": "#/components/schemas/Problem"},
                {"properties": {"type": {"type": "string", "const": ty}}},
            ]})
        };
        let schema = match types {
            [ty] => branch(ty),
            types => {
                serde_json::json!({"oneOf": types.iter().map(|ty| branch(ty)).collect::<Vec<_>>()})
            }
        };
        parsed(serde_json::json!({
            "description": description,
            "content": {"application/problem+json": {"schema": schema}},
        }))
    }

    /// Shares every response `edit` declares, as the router does once the
    /// document is validated.
    fn hoisted(edit: impl FnOnce(&mut Document)) -> Document {
        let mut document = router(&["/a", "/b", "/c", "/d"])
            .openapi()
            .expect("describes");
        edit(&mut document);
        crate::router::hoist::shared_responses(&mut document.paths, &mut document.components);
        document
    }

    /// A name says what the response carries: the problem type it alone
    /// publishes, then the schema component its first media type names,
    /// directly, through `allOf`, or through every branch alike, then the key.
    #[test]
    fn a_response_is_named_for_what_it_carries() {
        let reading = parsed(serde_json::json!({
            "description": "the reading",
            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Reading"}}},
        }));
        let streamed = parsed(serde_json::json!({
            "description": "the readings",
            "content": {"application/x-ndjson": {"itemSchema": {"$ref": "#/components/schemas/Reading"}}},
        }));
        let out_of_stock = problem(
            "out of stock",
            &["https://errors.example.com/orders/out-of-stock"],
        );
        let either = problem(
            "conflicted",
            &[
                "https://errors.example.com/a",
                "https://errors.example.com/b",
            ],
        );
        let typed = parsed(serde_json::json!({
            "description": "typed",
            "content": {"application/json": {"schema": {
                "allOf": [{"$ref": "#/components/schemas/Order"}],
                "properties": {"type": {"const": "https://errors.example.com/ignored"}},
            }}},
        }));
        let cases = [
            ("200", reading, "ReadingStatus200"),
            ("206", streamed, "ReadingStatus206"),
            (
                "500",
                problem("failed", &["about:blank"]),
                "ProblemStatus500",
            ),
            ("409", out_of_stock, "OutOfStockProblemStatus409"),
            ("422", either, "ProblemStatus422"),
            ("202", typed, "OrderStatus202"),
            ("4XX", Response::new("bare"), "Status4XX"),
        ];

        let document = hoisted(|document| {
            for (key, response, _) in &cases {
                declare(document, &["/a", "/b"], key, response);
            }
        });

        for (key, response, name) in &cases {
            assert_eq!(component(&document, name), response, "{key}");
            assert_eq!(entry(&document, "/b", key), &reference(name), "{key}");
        }
    }

    /// Adding responses never renames a shared one whose name the new ones do
    /// not also derive: a 500 of another problem type, or the same problem at
    /// another status, takes a name of its own. Only a second response
    /// deriving the very same name fingerprints both, which
    /// `responses_differing_anywhere_stay_apart_fingerprinted_by_their_content`
    /// pins.
    #[test]
    fn adding_a_response_leaves_every_existing_name_unchanged() {
        let failed = problem("failed", &["about:blank"]);
        let base = |document: &mut Document| {
            declare(document, &["/a", "/b"], "500", &failed);
            declare(document, &["/a", "/b"], "404", &Response::new("missing"));
        };
        let before = hoisted(base);
        let names = |document: &Document| -> Vec<String> {
            document.components.responses.keys().cloned().collect()
        };
        // The handler's own 204 was shared when the router described it.
        assert_eq!(
            names(&before),
            ["Status204", "ProblemStatus500", "Status404"]
        );

        let after = hoisted(|document| {
            base(document);
            declare(
                document,
                &["/c", "/d"],
                "500",
                &problem("exhausted", &["urn:quota"]),
            );
            declare(
                document,
                &["/c", "/d"],
                "503",
                &problem("busy", &["about:blank"]),
            );
        });
        assert_eq!(
            names(&after),
            [
                "Status204",
                "ProblemStatus500",
                "ProblemStatus503",
                "QuotaProblemStatus500",
                "Status404"
            ]
        );

        for name in names(&before) {
            assert_eq!(
                after.components.responses[name.as_str()],
                before.components.responses[name.as_str()],
                "{name}"
            );
        }
        assert_eq!(entry(&after, "/a", "500"), &reference("ProblemStatus500"));
    }

    /// A component is named for the key it is declared at, so one response
    /// declared at two keys is two components, and `default` is `Default`.
    #[test]
    fn a_response_is_named_for_its_key() {
        let denied = Response::new("denied");
        let document = router(&["/a", "/b"])
            .map_openapi(move |document| {
                for key in ["401", "4XX", "default"] {
                    declare(document, &["/a", "/b"], key, &denied);
                }
            })
            .openapi()
            .expect("describes");

        for (key, name) in [
            ("401", "Status401"),
            ("4XX", "Status4XX"),
            ("default", "Default"),
        ] {
            assert_eq!(entry(&document, "/b", key), &reference(name), "{key}");
            assert_eq!(component(&document, name), &Response::new("denied"));
        }
    }

    /// The application's own components are never overwritten: a name it
    /// took is passed over, and a component of the same bytes is referred to
    /// rather than repeated. Its edits read every response inline.
    #[test]
    fn the_application_s_components_are_kept_and_reused() {
        let document = router(&["/a", "/b"])
            .map_openapi(|document| {
                for path in ["/a", "/b"] {
                    assert!(!entry(document, path, "204").is_ref(), "{path}");
                }
                let components = &mut document.components.responses;
                components.insert("Status503".to_owned(), RefOr::Item(Response::new("theirs")));
                components.insert("Busy".to_owned(), RefOr::Item(Response::new("busy")));
                declare(document, &["/a", "/b"], "503", &Response::new("ours"));
                declare(document, &["/a", "/b"], "429", &Response::new("busy"));
            })
            .openapi()
            .expect("describes");

        assert_eq!(component(&document, "Status503"), &Response::new("theirs"));
        assert_eq!(
            component(&document, "Status503_cdcea112"),
            &Response::new("ours")
        );
        assert_eq!(
            entry(&document, "/a", "503"),
            &reference("Status503_cdcea112")
        );
        assert_eq!(entry(&document, "/a", "429"), &reference("Busy"));
        assert!(!document.components.responses.contains_key("Status429"));
    }

    /// Where the application took the fingerprinted name too, the response
    /// is left inline at each operation: sharing is given up, never a name.
    #[test]
    fn a_response_whose_every_name_is_taken_stays_inline() {
        let document = hoisted(|document| {
            let components = &mut document.components.responses;
            for name in ["Status503", "Status503_cdcea112"] {
                components.insert(name.to_owned(), RefOr::Item(Response::new(name)));
            }
            declare(document, &["/a", "/b"], "503", &Response::new("ours"));
        });

        assert_eq!(document.components.responses.len(), 3);
        for path in ["/a", "/b"] {
            assert_eq!(
                entry(&document, path, "503").as_item(),
                Some(&Response::new("ours")),
                "{path}"
            );
        }
    }

    /// A violation inside a response several operations declare alike is
    /// reported at each of them, where it was written, never once at the
    /// component sharing would have named.
    #[test]
    fn a_shared_response_s_violation_is_reported_where_each_operation_wrote_it() {
        let refused = router(&["/a", "/b"])
            .map_openapi(|document| {
                let ignored = Response::new("failed").with_header(
                    "Content-Type",
                    Header::new(Schema::of_type(kynos_openapi::SchemaType::String)),
                );
                declare(document, &["/a", "/b"], "500", &ignored);
            })
            .openapi();
        let Err(crate::Error::Invalid { violations }) = refused else {
            panic!("an ignored header is refused");
        };

        let ignored: Vec<&str> = violations
            .iter()
            .filter(|violation| {
                matches!(
                    violation.error,
                    RouterError::Spec(kynos_openapi::SpecError::IgnoredHeader { .. })
                )
            })
            .map(|violation| violation.location.as_str())
            .collect();
        assert_eq!(
            ignored,
            [
                "#/paths/~1a/get/responses/500/headers",
                "#/paths/~1b/get/responses/500/headers"
            ]
        );
    }

    /// A name a `$ref` already gives is passed over even where nothing
    /// declares it, so a minted component never answers a reference written
    /// for another.
    #[test]
    fn a_name_a_reference_gives_is_never_minted() {
        let mut document = router(&["/a", "/b"]).openapi().expect("describes");
        declare(&mut document, &["/a", "/b"], "503", &Response::new("ours"));
        document.paths.items["/a"]
            .operation_mut(Method::Get)
            .expect("a mounted GET")
            .responses
            .responses
            .insert("502".to_owned(), reference("Status503"));

        crate::router::hoist::shared_responses(&mut document.paths, &mut document.components);

        assert!(!document.components.responses.contains_key("Status503"));
        assert_eq!(
            component(&document, "Status503_cdcea112"),
            &Response::new("ours")
        );
        assert_eq!(entry(&document, "/a", "502"), &reference("Status503"));
    }
}

/// What counts as a reference to a response component when an interceptor's
/// header is filed on it; `tests/description.rs` holds the rest of filing.
mod referred_headers {
    use kynos_openapi::{Document, Method, PathTemplate, Ref, RefOr, Response, Responses};

    use super::{NoContent, Router};
    use crate::{
        extract::{
            FromRequestParts,
            describe::Describe,
            params::header::{EncodeHeaders, HeaderParams, UnencodableHeader},
        },
        http::{HeaderName, HeaderValue, Parts},
        middleware::stamp::Stamp,
        router::{endpoint::builder::EndpointBuilder, operation::OperationCx},
    };

    /// An extractor declaring its 503 as a `$ref` to `Unavailable`.
    struct Referring;

    impl Describe for Referring {
        fn describe(operation: &mut OperationCx<'_>) {
            operation.add_responses(
                &Responses::new()
                    .with_pattern(kynos_openapi::StatusPattern::Code(503), unavailable()),
            );
        }
    }

    impl<C: Sync> FromRequestParts<C> for Referring {
        type Rejection = std::convert::Infallible;

        fn from_request_parts(
            parts: &mut Parts,
            context: &C,
        ) -> impl Future<Output = Result<Self, Self::Rejection>> {
            let _ = (parts, context);
            std::future::ready(Ok(Self))
        }
    }

    async fn referring(checked: Referring) -> NoContent {
        let _ = checked;
        NoContent
    }

    /// The field a covered operation's responses carry.
    struct Deployment;

    impl HeaderParams for Deployment {
        const NAMES: &'static [&'static str] = &["x-deployment"];
    }

    impl EncodeHeaders for Deployment {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            Ok(vec![(
                HeaderName::from_static("x-deployment"),
                HeaderValue::from_static("eu-1"),
            )])
        }
    }

    fn unavailable() -> RefOr<Response> {
        RefOr::Ref(Ref::response("Unavailable"))
    }

    /// Declares the component every `$ref` here names.
    fn declare(document: &mut Document) {
        document.components.responses.insert(
            "Unavailable".to_owned(),
            RefOr::Item(Response::new("unavailable")),
        );
    }

    /// `method` on `/shared`, answering as [`Referring`] declares.
    macro_rules! shared {
        ($method:ident) => {
            EndpointBuilder::<(), _, _>::new(
                Method::$method,
                PathTemplate::parse("/shared").expect("a usable path template"),
                referring,
            )
        };
    }

    /// What `method` on `/shared` declares for its 503.
    fn written(document: &Document, method: Method) -> &RefOr<Response> {
        &document.paths.items["/shared"]
            .operation(method)
            .expect("a mounted operation")
            .responses
            .responses["503"]
    }

    /// The headers a response written in place declares.
    fn headers(response: &RefOr<Response>) -> Vec<&str> {
        response
            .as_item()
            .expect("a response written in place")
            .headers
            .keys()
            .map(String::as_str)
            .collect()
    }

    /// A `HEAD` declared beside a `GET` is an operation of its own, under its
    /// own chain: the `GET` being covered does not make it carry the header,
    /// so neither it nor the component it refers to declares one.
    #[test]
    fn a_declared_head_is_not_covered_by_the_get_beside_it() {
        let document = Router::<()>::new()
            .merge(
                Router::<()>::new()
                    .intercept(Stamp::new(Deployment).expect("a fixed field"))
                    .mount(shared!(Get)),
            )
            .mount(shared!(Head))
            .map_openapi(declare)
            .openapi()
            .expect("a describable router");

        assert_eq!(
            headers(&document.components.responses["Unavailable"]),
            [] as [&str; 0]
        );
        assert_eq!(written(&document, Method::Head), &unavailable());
        assert_eq!(headers(written(&document, Method::Get)), ["x-deployment"]);
    }

    /// A reference is counted wherever the document writes it, an extension's
    /// list included: what reads that one is not the covered operation, so
    /// the component it names stays as written.
    #[test]
    fn a_reference_in_an_extensions_list_keeps_the_header_off_the_component() {
        let document = Router::<()>::new()
            .intercept(Stamp::new(Deployment).expect("a fixed field"))
            .mount(shared!(Get))
            .map_openapi(|document| {
                declare(document);
                document.extensions.insert(
                    "x-fallbacks",
                    serde_json::json!([{ "$ref": "#/components/responses/Unavailable" }]),
                );
            })
            .openapi()
            .expect("a describable router");

        assert_eq!(
            headers(&document.components.responses["Unavailable"]),
            [] as [&str; 0]
        );
        assert_eq!(headers(written(&document, Method::Get)), ["x-deployment"]);
    }
}
