//! Every interceptor Kynos ships, doing what it declares.
//!
//! One reason: an interceptor's declaration and its behaviour are the same text
//! by construction, but *that the text is right* is not something the compiler
//! can check. These drive a built service and read what came back.

#![cfg(all(feature = "macros", feature = "json"))]

use kynos::{
    error::problem::ProblemType,
    http::{Method, Request, StatusCode, header},
    middleware::rate_limit::{
        RateLimit,
        decision::{Decision, QuotaPolicy, QuotaUnit, RateLimitPolicy, ServiceLimit},
        key::AdmittedReads,
    },
    router::operation::Route,
};

#[path = "support/mod.rs"]
mod support;

#[path = "support/inline.rs"]
mod inline;

use inline::inlined;
use support::{App, get, send};

/// The one policy both fixtures advertise.
fn advertised() -> Vec<QuotaPolicy> {
    vec![QuotaPolicy::new(
        "default",
        100,
        Some(std::time::Duration::from_secs(60)),
        QuotaUnit::Requests,
    )]
}

/// A policy that always allows, reporting a fixed remaining count and reset.
#[derive(Clone, Debug)]
struct AlwaysAllows(Vec<QuotaPolicy>);

impl AlwaysAllows {
    fn new() -> Self {
        Self(advertised())
    }
}

impl RateLimitPolicy<App> for AlwaysAllows {
    fn advertised(&self) -> &[QuotaPolicy] {
        &self.0
    }

    fn reads_admitted(&self) -> AdmittedReads {
        AdmittedReads::none()
    }

    fn check(&self, _: &Request, _: Route<'_>, _: &App) -> impl Future<Output = Decision> {
        std::future::ready(Decision::allow(ServiceLimit::new(
            "default",
            100,
            97,
            std::time::Duration::from_secs(42),
        )))
    }
}

/// A policy that always denies, for 30 seconds, while its one quota resets in
/// 45: two numbers, so each field shows which of them it reports.
#[derive(Clone, Debug)]
struct AlwaysDenies(Vec<QuotaPolicy>);

impl AlwaysDenies {
    fn new() -> Self {
        Self(advertised())
    }
}

impl RateLimitPolicy<App> for AlwaysDenies {
    fn advertised(&self) -> &[QuotaPolicy] {
        &self.0
    }

    fn reads_admitted(&self) -> AdmittedReads {
        AdmittedReads::none()
    }

    fn check(&self, _: &Request, _: Route<'_>, _: &App) -> impl Future<Output = Decision> {
        std::future::ready(Decision::deny(
            std::time::Duration::from_secs(30),
            ServiceLimit::new("default", 100, 0, std::time::Duration::from_secs(45)),
        ))
    }
}

/// The module doc promised `RateLimit-*` headers and `Adds` was `()`, so there
/// was no header the interceptor could set — a declaration that said one thing
/// and did another, which is the failure this whole design exists to prevent.
#[tokio::test]
async fn a_rate_limited_service_attaches_the_headers_its_declaration_names() {
    let service = support::router()
        .intercept(RateLimit::new(AlwaysAllows::new()))
        .build(App::new())
        .expect("a describable router");

    let reply = send(&service, Method::DELETE, "/users/1").call().await;

    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(reply.field("x-ratelimit-limit").as_deref(), Some("100"));
    assert_eq!(reply.field("x-ratelimit-remaining").as_deref(), Some("97"));
    assert_eq!(reply.field("x-ratelimit-reset").as_deref(), Some("42"));
}

/// A denial reports no remaining requests, and reuses the delay it already
/// computed rather than asking the policy for a second number: the 30-second
/// `Retry-After`, not the 45 seconds the quota itself resets in.
#[tokio::test]
async fn a_denial_carries_the_headers_its_own_response_type_describes() {
    let service = support::router()
        .intercept(RateLimit::new(AlwaysDenies::new()))
        .build(App::new())
        .expect("a describable router");

    let reply = get(&service, "/users/1").call().await;

    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        reply.field(header::RETRY_AFTER.as_str()).as_deref(),
        Some("30")
    );
    assert_eq!(reply.field("x-ratelimit-limit").as_deref(), Some("100"));
    assert_eq!(reply.field("x-ratelimit-remaining").as_deref(), Some("0"));
    assert_eq!(reply.field("x-ratelimit-reset").as_deref(), Some("30"));

    // The default type, so that naming one is visibly a decision rather than
    // the only way to get a usable document.
    assert_eq!(reply.json()["type"], "about:blank");
}

/// The header names each covered operation's success response declares, by
/// operation, sorted.
fn success_headers(document: &impl serde::Serialize) -> Vec<(String, Vec<String>)> {
    let document = serde_json::to_value(document).expect("a serializable document");
    let operations = [
        ("/users/{id}", "get", "200"),
        ("/users", "get", "200"),
        ("/users", "post", "201"),
        ("/users/{id}", "delete", "204"),
    ];

    operations
        .into_iter()
        .map(|(path, method, status)| {
            let mut names: Vec<String> =
                document["paths"][path][method]["responses"][status]["headers"]
                    .as_object()
                    .map(|headers| headers.keys().cloned().collect())
                    .unwrap_or_default();
            names.sort();
            (format!("{method} {path} {status}"), names)
        })
        .collect()
}

/// Every covered operation's success response declaring `names` beside its
/// own: the `Location` a 201 states.
fn every_success_declaring(names: &[&str]) -> Vec<(String, Vec<String>)> {
    [
        ("get /users/{id} 200", None),
        ("get /users 200", None),
        ("post /users 201", Some("Location")),
        ("delete /users/{id} 204", None),
    ]
    .into_iter()
    .map(|(operation, own)| {
        let mut declared: Vec<String> = names
            .iter()
            .copied()
            .chain(own)
            .map(str::to_owned)
            .collect();
        declared.sort();
        (operation.to_owned(), declared)
    })
    .collect()
}

/// Setting a header means declaring it, and declaring it means a client
/// generator can see it: every covered operation's success response declares
/// the triple, and nothing else.
#[test]
fn the_description_carries_the_rate_limit_headers_on_a_success() {
    let document = support::router()
        .intercept(RateLimit::new(AlwaysAllows::new()))
        .openapi()
        .expect("a describable router");

    assert_eq!(
        success_headers(&document),
        every_success_declaring(&[
            "X-RateLimit-Limit",
            "X-RateLimit-Remaining",
            "X-RateLimit-Reset"
        ])
    );
}

/// The standard spelling reports every quota, which is why it exists.
///
/// The `X-` triple has room for one, so a limiter enforcing a per-second and a
/// per-day window can only report half of what it enforced. Opting in is a
/// type-state rather than a flag, because it changes what every covered
/// operation declares.
#[tokio::test]
async fn the_standard_spelling_reports_what_the_legacy_triple_cannot() {
    let service = support::router()
        .intercept(RateLimit::new(AlwaysAllows::new()).standard_fields())
        .build(App::new())
        .expect("a describable router");

    let reply = send(&service, Method::DELETE, "/users/1").call().await;

    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(
        reply.field("ratelimit").as_deref(),
        Some(r#""default";r=97;t=42"#)
    );
    assert_eq!(
        reply.field("ratelimit-policy").as_deref(),
        Some(r#""default";q=100;w=60"#)
    );

    // And the other spelling is absent, because a response carrying both is two
    // statements of one fact.
    assert!(reply.field("x-ratelimit-limit").is_none());
}

/// A refusal in the standard spelling carries the same fields.
#[tokio::test]
async fn a_standard_spelling_refusal_reports_every_quota_too() {
    let service = support::router()
        .intercept(RateLimit::new(AlwaysDenies::new()).standard_fields())
        .build(App::new())
        .expect("a describable router");

    let reply = get(&service, "/users/1").call().await;

    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        reply.field(header::RETRY_AFTER.as_str()).as_deref(),
        Some("30")
    );
    // Each quota's own reset, where the `X-` triple has room only for the
    // retry delay.
    assert_eq!(
        reply.field("ratelimit").as_deref(),
        Some(r#""default";r=0;t=45"#)
    );
    assert_eq!(
        reply.field("ratelimit-policy").as_deref(),
        Some(r#""default";q=100;w=60"#)
    );
}

/// The standard spelling declares its own field names, not the `X-` ones, on
/// every covered operation's success response.
#[test]
fn the_description_carries_whichever_spelling_was_selected() {
    let document = support::router()
        .intercept(RateLimit::new(AlwaysAllows::new()).standard_fields())
        .openapi()
        .expect("a describable router");

    assert_eq!(
        success_headers(&document),
        every_success_declaring(&["RateLimit", "RateLimit-Policy"])
    );
}

/// The problem type this fixture's refusals carry.
///
/// A marker rather than a value, because the declaration is read from
/// `Interceptor`'s associated types and never from an instance -- so a URI
/// supplied at run time could reach the wire and nothing else.
struct Throttled;

impl ProblemType for Throttled {
    const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/rate-limited");
}

/// One statement of the type, reaching both halves of the promise.
///
/// The defect: a service branching on `type` had no way to make its 429 say
/// anything but `about:blank`, and adding one that reached only the wire would
/// leave the document contradicting it -- which is the failure the short-circuit
/// sweep exists to catch. So both halves are read here, from one mounted
/// limiter, and the untyped document is read beside them: naming no type must
/// still declare no example, or every existing description changes.
#[tokio::test]
async fn a_named_refusal_type_reaches_the_wire_and_the_document_it_declares() {
    const URI: &str = "https://errors.example.com/rate-limited";

    let service = support::router()
        .intercept(RateLimit::new(AlwaysDenies::new()).problem_type::<Throttled>())
        .build(App::new())
        .expect("a describable router");

    let reply = get(&service, "/users/1").call().await;

    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(reply.json()["type"], URI);

    let declared = serde_json::to_value(inlined(
        support::router()
            .intercept(RateLimit::new(AlwaysDenies::new()).problem_type::<Throttled>())
            .openapi()
            .expect("a describable router"),
    ))
    .expect("a serializable document");

    assert_eq!(
        narrowed_type(&declared, 429),
        URI,
        "the description does not narrow to the type the wire sent: {declared}"
    );

    // And the untyped limiter narrows to the URI *it* sends, so a service that
    // names nothing still declares what it really carries.
    let untyped = serde_json::to_value(inlined(
        support::router()
            .intercept(RateLimit::new(AlwaysDenies::new()))
            .openapi()
            .expect("a describable router"),
    ))
    .expect("a serializable document");

    assert_eq!(
        narrowed_type(&untyped, 429),
        "about:blank",
        "an unnamed type did not declare the URI it sends: {untyped}"
    );
}

/// The one URI the fixture operation's `status` response narrows `type` to.
///
/// The shape a single-branch narrowing takes: the shared component, and one
/// object fixing `type` to a `const`.
fn narrowed_type(document: &serde_json::Value, status: u16) -> &str {
    let schema = &document["paths"]["/users/{id}"]["get"]["responses"][status.to_string()]["content"]
        ["application/problem+json"]["schema"];

    schema["allOf"][1]["properties"]["type"]["const"]
        .as_str()
        .unwrap_or_else(|| panic!("the declared {status} does not narrow `type`: {schema}"))
}

/// Naming the type and taking the draft's fields are two decisions, in either
/// order.
///
/// `standard_fields` was widened to preserve `T` rather than resetting it to
/// `()`, and nothing else mounts it at `T != ()`: narrowing it back to
/// `RateLimit<P, Legacy, ()>` would reinstate the rule that the type must be
/// named last, and every other test would stay green while it did. This one
/// stops compiling.
///
/// Both halves again, because the pair is what the widening put at risk: the
/// wire could keep the URI while the description that a `Structured` refusal
/// declares lost it.
#[tokio::test]
async fn a_named_refusal_type_survives_taking_the_standard_fields() {
    const URI: &str = "https://errors.example.com/rate-limited";

    let service = support::router()
        .intercept(
            RateLimit::new(AlwaysDenies::new())
                .problem_type::<Throttled>()
                .standard_fields(),
        )
        .build(App::new())
        .expect("a describable router");

    let reply = get(&service, "/users/1").call().await;

    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(reply.json()["type"], URI);

    // The spelling survived the naming, so this really is the composition and
    // not the legacy limiter under another name.
    assert_eq!(
        reply.field("ratelimit").as_deref(),
        Some(r#""default";r=0;t=45"#)
    );
    assert!(reply.field("x-ratelimit-limit").is_none());

    let declared = serde_json::to_value(inlined(
        support::router()
            .intercept(
                RateLimit::new(AlwaysDenies::new())
                    .problem_type::<Throttled>()
                    .standard_fields(),
            )
            .openapi()
            .expect("a describable router"),
    ))
    .expect("a serializable document");

    let operation = &declared["paths"]["/users/{id}"]["get"];

    assert_eq!(
        narrowed_type(&declared, 429),
        URI,
        "the standard spelling's description does not narrow to the type the wire sent: {declared}"
    );
    assert!(
        operation["responses"]["429"]["headers"]["RateLimit"].is_object(),
        "the standard spelling was lost on the way through: {declared}"
    );
}

// --- The problem type a cross-site refusal names ---------------------------

/// The type this fixture's 403 publishes.
struct CrossSiteRefused;

impl ProblemType for CrossSiteRefused {
    const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/cross-site");
}

/// A named `Csrf` publishes one URI on the wire and in the declaration.
///
/// The second short circuit driven end to end this way, and it is a different
/// shape from the limiter's: `CrossSite` carries no data at all, so a marker is
/// the only thing that distinguishes one 403 from another.
#[tokio::test]
async fn a_named_cross_site_refusal_publishes_one_type_on_both_halves() {
    const URI: &str = "https://errors.example.com/cross-site";

    let service = support::router()
        .intercept(kynos::middleware::csrf::Csrf::new().problem_type::<CrossSiteRefused>())
        .build(App::new())
        .expect("a describable router");

    let reply = send(&service, Method::POST, "/users")
        .header("sec-fetch-site", "cross-site")
        .json(&serde_json::json!({ "id": 1, "name": "fresh" }))
        .call()
        .await;

    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.json()["type"], URI);

    let declared =
        serde_json::to_value(inlined(service.openapi().clone())).expect("a serializable document");
    let schema = &declared["paths"]["/users"]["post"]["responses"]["403"]["content"]["application/problem+json"]
        ["schema"];

    assert_eq!(
        schema["allOf"][1]["properties"]["type"]["const"], URI,
        "the declared 403 does not narrow to the type the wire sent: {declared}"
    );
}

/// The pass control: unnamed, both halves say `about:blank`.
#[tokio::test]
async fn an_unnamed_cross_site_refusal_publishes_about_blank_on_both_halves() {
    let service = support::router()
        .intercept(kynos::middleware::csrf::Csrf::new())
        .build(App::new())
        .expect("a describable router");

    let reply = send(&service, Method::POST, "/users")
        .header("sec-fetch-site", "cross-site")
        .json(&serde_json::json!({ "id": 1, "name": "fresh" }))
        .call()
        .await;

    assert_eq!(reply.json()["type"], "about:blank");

    let declared =
        serde_json::to_value(inlined(service.openapi().clone())).expect("a serializable document");
    let schema = &declared["paths"]["/users"]["post"]["responses"]["403"]["content"]["application/problem+json"]
        ["schema"];

    assert_eq!(
        schema["allOf"][1]["properties"]["type"]["const"],
        "about:blank"
    );
}

// --- A stamped group on every response beneath it --------------------------

mod stamp {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use kynos::{
        HeaderParams, Router,
        extract::params::header::{EncodeHeaders, UnencodableHeader},
        http::{HeaderName, HeaderValue, StatusCode},
        middleware::{
            Interceptor, MiddlewareError, Placement, limits::body_size::BodySize, stamp::Stamp,
        },
        openapi::{Method, PathTemplate},
        response::{headers::WithHeaders, status::NoContent},
        router::{endpoint::builder::EndpointBuilder, group::Group},
    };

    use super::support::{App, caught, get, post, router};

    const API_VERSION: &str = "2026-11-01";

    /// The group every response carries, its value named by a constant.
    #[derive(HeaderParams)]
    struct Versioned {
        /// The version of the API that answered.
        #[header(rename = "X-Api-Version", value = API_VERSION)]
        version: (),
    }

    fn versioned() -> Stamp<Versioned> {
        Stamp::new(Versioned { version: () }).expect("a fixed group always encodes")
    }

    /// The handler's own value for the stamped field.
    #[derive(HeaderParams)]
    struct OwnVersion {
        #[header(rename = "X-Api-Version")]
        version: String,
    }

    #[kynos::get("/own-version")]
    async fn own_version() -> WithHeaders<NoContent, OwnVersion> {
        WithHeaders::new(
            NoContent,
            OwnVersion {
                version: "1999-01-01".to_owned(),
            },
        )
    }

    async fn panics() -> NoContent {
        panic!("the handler gave up")
    }

    /// Where [`panics`] is served.
    fn panics_at() -> PathTemplate {
        PathTemplate::parse("/panics").expect("a valid path")
    }

    /// A body longer than the eight octets `BodySize::new(8)` admits.
    fn long_user() -> super::support::User {
        super::support::User {
            id: 1,
            name: "a name longer than the limit".to_owned(),
        }
    }

    /// Mounted outermost, the group reaches what the handler answered, an
    /// extractor's refusal, an inner interceptor's short circuit, a panic the
    /// endpoint recovered and the router's own 404, and replaces a value the
    /// handler set, so each response carries the one value the description
    /// states.
    #[test]
    fn a_stamp_reaches_every_response_beneath_it() {
        let service = router()
            .mount(kynos::routes![own_version])
            .mount(EndpointBuilder::new(Method::Get, panics_at(), panics).catch_panics())
            .intercept(versioned())
            .intercept(BodySize::new(8))
            .build(App::new())
            .expect("a describable router");

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let replies = [
            (get(&service, "/users/1"), StatusCode::OK),
            (get(&service, "/users/one"), StatusCode::BAD_REQUEST),
            (
                post(&service, "/users").json(&long_user()),
                StatusCode::PAYLOAD_TOO_LARGE,
            ),
            (get(&service, "/nowhere"), StatusCode::NOT_FOUND),
            (get(&service, "/own-version"), StatusCode::NO_CONTENT),
        ];
        for (pending, status) in replies {
            let reply = runtime.block_on(pending.call());
            assert_eq!(reply.status, status);
            assert_eq!(reply.fields("x-api-version"), [API_VERSION], "{status}");
        }

        let recovered = caught(&service, "/panics").expect("the endpoint recovered its panic");
        assert_eq!(recovered.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(recovered.fields("x-api-version"), [API_VERSION]);
    }

    /// A response answered outside the stamp never passes through it, so it
    /// goes out without the group: an outer interceptor's refusal, and a panic
    /// the router recovers, since router- and group-scope recovery wraps
    /// every interceptor of both scopes.
    #[test]
    fn what_is_answered_outside_a_stamp_goes_without_it() {
        let service = router()
            .mount(EndpointBuilder::new(Method::Get, panics_at(), panics))
            .catch_panics()
            .intercept(BodySize::new(8))
            .intercept(versioned())
            .build(App::new())
            .expect("a describable router");

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let refused = runtime.block_on(post(&service, "/users").json(&long_user()).call());
        let answered = runtime.block_on(get(&service, "/users/1").call());
        let recovered = caught(&service, "/panics").expect("the router recovered the panic");

        assert_eq!(refused.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(refused.field("x-api-version"), None);
        assert_eq!(recovered.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(recovered.field("x-api-version"), None);
        assert_eq!(
            answered.field("x-api-version").as_deref(),
            Some(API_VERSION)
        );
    }

    /// What `X-Api-Version` is described as, wherever it is.
    fn described_version() -> serde_json::Value {
        serde_json::json!({
            "description": "The version of the API that answered.",
            "required": true,
            "schema": {"type": "string", "const": API_VERSION},
        })
    }

    /// `response`, or the `components/responses` entry its `$ref` names.
    fn resolved<'d>(
        document: &'d serde_json::Value,
        response: &'d serde_json::Value,
    ) -> &'d serde_json::Value {
        match response["$ref"].as_str() {
            Some(location) => {
                let name = location
                    .strip_prefix("#/components/responses/")
                    .expect("a response component");
                &document["components"]["responses"][name]
            }
            None => response,
        }
    }

    /// The stamped field is described on every response an operation
    /// declares, as the one value it sends: a framework refusal is described
    /// in place like any other response and only then shared under
    /// `components/responses`, so the shared entry carries the field.
    #[test]
    fn a_stamped_group_is_described_on_every_response_as_its_value() {
        let document = router()
            .intercept(versioned())
            .openapi()
            .expect("a describable router");
        let document = serde_json::to_value(&document).expect("the document serializes");

        let responses = document["paths"]["/users/{id}"]["get"]["responses"]
            .as_object()
            .expect("the operation declares responses");
        assert_eq!(
            responses["400"],
            serde_json::json!({"$ref": "#/components/responses/ProblemStatus400"})
        );
        let mut statuses = Vec::new();
        for (status, response) in responses {
            assert_eq!(
                resolved(&document, response)["headers"]["X-Api-Version"],
                described_version(),
                "{status}"
            );
            statuses.push(status.as_str());
        }
        assert_eq!(statuses, ["200", "400"]);

        // Every response, not only a success: `tests/description.rs` holds
        // where each placement files a header.
        assert_eq!(
            <Stamp<Versioned> as Interceptor<App>>::ADDS_ON,
            Placement::Every
        );
    }

    /// Refuses a path as `get_user` does, outside the stamped group.
    #[kynos::get("/plain/{id}")]
    async fn plain_user(path: kynos::prelude::Path<super::support::UserPath>) -> NoContent {
        let _ = path;
        NoContent
    }

    /// A refusal the stamped operations share is a component of its own,
    /// apart from the one the unstamped operations share, so neither claims
    /// the field for an operation that does not send it.
    #[test]
    fn a_refusal_shared_beyond_a_stamp_is_named_apart() {
        let document = Router::<App>::new()
            .mount(kynos::routes![super::support::list_users, plain_user])
            .group(
                Group::<App>::new("/stamped")
                    .intercept(versioned())
                    .mount(kynos::routes![
                        super::support::get_user,
                        super::support::delete_user
                    ]),
            )
            .openapi()
            .expect("a describable router");
        let document = serde_json::to_value(&document).expect("the document serializes");

        let refusal = |path: &str, method: &str| {
            let reference = &document["paths"][path][method]["responses"]["400"]["$ref"];
            reference
                .as_str()
                .unwrap_or_else(|| panic!("{method} {path}'s 400 is shared"))
                .to_owned()
        };
        let stamped = refusal("/stamped/users/{id}", "get");
        let plain = refusal("/users", "get");
        assert_eq!(refusal("/stamped/users/{id}", "delete"), stamped);
        assert_eq!(refusal("/plain/{id}", "get"), plain);
        assert_ne!(stamped, plain);

        let field = |location: &str| {
            let reference = serde_json::json!({ "$ref": location });
            resolved(&document, &reference)["headers"]["X-Api-Version"].clone()
        };
        assert_eq!(field(&stamped), described_version());
        assert_eq!(field(&plain), serde_json::Value::Null);
    }

    /// How many times `Counted` has been encoded in this process.
    static ENCODED: AtomicUsize = AtomicUsize::new(0);

    /// A group counting its encodes, holding the value it encodes as.
    struct Counted(&'static str);

    impl kynos::extract::params::header::HeaderParams for Counted {
        const NAMES: &'static [&'static str] = &["x-counted"];
    }

    impl EncodeHeaders for Counted {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            ENCODED.fetch_add(1, Ordering::Relaxed);
            let name = HeaderName::from_static("x-counted");
            match HeaderValue::from_str(self.0) {
                Ok(value) => Ok(vec![(name, value)]),
                Err(_) => Err(UnencodableHeader::new(name)),
            }
        }
    }

    /// The group is encoded once, when the stamp is constructed, however many
    /// responses carry it; a group no response could carry is refused there,
    /// before the router is built, rather than answered with a 500.
    #[tokio::test]
    async fn a_stamp_encodes_its_group_once() {
        let refused = Stamp::new(Counted("a\nb")).map(drop);
        assert!(
            matches!(&refused, Err(MiddlewareError::UnencodableStamp(unencodable))
                if unencodable.name() == "x-counted"),
            "{refused:?}"
        );

        let service = Router::<App>::new()
            .mount(kynos::routes![super::support::get_user])
            .intercept(Stamp::new(Counted("one")).expect("a field value"))
            .build(App::new())
            .expect("a describable router");
        let constructed = ENCODED.load(Ordering::Relaxed);

        for _ in 0..3 {
            let reply = get(&service, "/users/1").call().await;
            assert_eq!(reply.field("x-counted").as_deref(), Some("one"));
        }
        assert_eq!(constructed, 2, "each construction encodes once");
        assert_eq!(ENCODED.load(Ordering::Relaxed), constructed);
    }
}

// --- HSTS over plain transport ----------------------------------------------

mod security_headers {
    use std::time::Duration;

    use kynos::{
        Router,
        extract::params::header::{EncodeHeaders, HeaderParams, UnencodableHeader},
        http::{HeaderName, HeaderValue, header},
        middleware::security_headers::{SecurityHeaders, StrictTransportSecurity},
        response::{headers::WithHeaders, status::NoContent},
    };

    use super::support::get;

    /// A policy the handler sets on its own response.
    #[derive(Clone, Copy, Debug)]
    struct OwnPolicy;

    impl HeaderParams for OwnPolicy {
        const NAMES: &'static [&'static str] = &["strict-transport-security"];
        const DESCRIBED: bool = false;
    }

    impl EncodeHeaders for OwnPolicy {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            Ok(vec![(
                header::STRICT_TRANSPORT_SECURITY,
                HeaderValue::from_static("max-age=60"),
            )])
        }
    }

    #[kynos::get("/plain")]
    async fn plain() -> NoContent {
        NoContent
    }

    #[kynos::get("/pinned")]
    async fn pinned() -> WithHeaders<NoContent, OwnPolicy> {
        WithHeaders::new(NoContent, OwnPolicy)
    }

    /// RFC 6797 section 7.2: an in-process request has no socket, so nothing
    /// conveyed it securely and no `Strict-Transport-Security` may go out —
    /// neither the interceptor's policy nor one the handler set, since the
    /// field is the interceptor's to replace.
    #[tokio::test]
    async fn hsts_never_reaches_a_request_no_secure_transport_conveyed() {
        let service = Router::<()>::new()
            .mount(kynos::routes![plain, pinned])
            .intercept(SecurityHeaders::new().strict_transport_security(
                StrictTransportSecurity::max_age(Duration::from_secs(31_536_000)),
            ))
            .build(())
            .expect("a describable router");

        for path in ["/plain", "/pinned"] {
            let reply = get(&service, path).call().await;

            assert_eq!(
                reply.field("cache-control").as_deref(),
                Some("no-store"),
                "{path}"
            );
            assert_eq!(
                reply.field(header::STRICT_TRANSPORT_SECURITY.as_str()),
                None,
                "{path}"
            );
        }
    }

    /// A request a trusted hop says arrived over HTTPS is answered with the
    /// configured policy — one field, replacing whatever the handler set —
    /// and one the hop says arrived over HTTP gets none.
    #[tokio::test]
    async fn hsts_reaches_a_request_a_trusted_hop_says_was_secure() {
        use kynos::http::forwarded::{ProxyHeader, TrustedProxies};

        let policies = [
            (
                StrictTransportSecurity::max_age(Duration::from_secs(31_536_000)),
                "max-age=31536000",
            ),
            (
                StrictTransportSecurity::max_age(Duration::from_secs(600)).include_subdomains(),
                "max-age=600; includeSubDomains",
            ),
        ];

        for (policy, sent) in policies {
            let service = Router::<()>::new()
                .mount(kynos::routes![plain, pinned])
                .trusted_proxies(TrustedProxies::hops(ProxyHeader::Forwarded, 1))
                .intercept(SecurityHeaders::new().strict_transport_security(policy))
                .build(())
                .expect("a describable router");

            for path in ["/plain", "/pinned"] {
                let secure = get(&service, path)
                    .header("forwarded", "for=203.0.113.7;proto=https")
                    .call()
                    .await;
                let plain = get(&service, path)
                    .header("forwarded", "for=203.0.113.7;proto=http")
                    .call()
                    .await;

                assert_eq!(
                    secure.fields(header::STRICT_TRANSPORT_SECURITY.as_str()),
                    [sent],
                    "{path}"
                );
                assert_eq!(
                    plain.fields(header::STRICT_TRANSPORT_SECURITY.as_str()),
                    Vec::<String>::new(),
                    "{path}"
                );
            }
        }
    }
}

/// Compression must not re-encode anything a byte range is calculated against.
///
/// Two rules, one reason. RFC 9110 section 14.1.2: when a content coding is
/// applied, *each byte range is calculated with respect to the encoded sequence
/// of bytes*.
///
/// The first rule is about a range already taken. A 206 whose `Content-Range`
/// names offsets into the identity octets and whose body is gzip is a response
/// whose field is wrong about its own content — and section 14.4 says the
/// recipient of an invalid `Content-Range` MUST NOT recombine it with a stored
/// representation, which is exactly the corruption that follows when a client
/// does.
///
/// The second is about a range still to come. A 200 that advertises
/// `Accept-Ranges` invites a later range request, and the offsets that request
/// is answered against are the identity ones — so encoding the 200 while
/// leaving one strong `ETag` over both forms is section 8.8.1's violation, and
/// section 15.3.7.3 then licenses the client to splice the two together.
#[cfg(feature = "compression")]
mod partial {
    use kynos::{
        Router,
        error::rejection::RangeRejection,
        extract::body::binary::Binary,
        http::etag::ETag,
        http::{StatusCode, header, media::OctetStream},
        middleware::compression::Compression,
        response::{
            headers::WithHeaders,
            range::{Range, Ranged},
        },
        router::service::Service,
    };

    use super::support::{App, get};

    /// Long enough and repetitive enough that gzip is worth applying, so the
    /// control below fails if compression is simply not running.
    fn octets() -> Vec<u8> {
        b"0123456789".repeat(64)
    }

    #[kynos::get("/recordings/current")]
    async fn recording(
        range: Range<Binary<OctetStream>>,
    ) -> Result<Ranged<Binary<OctetStream>>, RangeRejection> {
        range.apply(Binary::new(octets()))
    }

    /// The same octets with no range surface over them, which is the one
    /// property the control differs in.
    #[kynos::get("/recordings/transcript")]
    async fn transcript() -> Binary<OctetStream> {
        Binary::new(octets())
    }

    /// The same octets under a *strong* validator.
    #[kynos::get("/recordings/tagged")]
    async fn tagged() -> WithHeaders<Binary<OctetStream>, ETag> {
        WithHeaders::new(Binary::new(octets()), ETag::strong("rev-42"))
    }

    /// The same octets under a handler-stated `Content-Length`.
    ///
    /// The length is what makes the re-encode defect reachable: hyper derives
    /// one from the body when the field is absent, and honours the field when
    /// it is present.
    #[kynos::get("/recordings/measured")]
    async fn measured() -> WithHeaders<Binary<OctetStream>, StatedLength> {
        WithHeaders::new(Binary::new(octets()), StatedLength(octets().len()))
    }

    /// A `Content-Length` a handler attaches to its own response.
    #[derive(Clone, Copy, Debug)]
    struct StatedLength(usize);

    impl kynos::extract::params::header::HeaderParams for StatedLength {
        const NAMES: &'static [&'static str] = &["content-length"];
        const DESCRIBED: bool = false;
    }

    impl kynos::extract::params::header::EncodeHeaders for StatedLength {
        fn encode(
            &self,
        ) -> Result<
            Vec<(kynos::http::HeaderName, kynos::http::HeaderValue)>,
            kynos::extract::params::header::UnencodableHeader,
        > {
            Ok(vec![(
                header::CONTENT_LENGTH,
                kynos::http::HeaderValue::from_str(&self.0.to_string()).expect("a decimal length"),
            )])
        }
    }

    /// The same octets, already in a coding the handler applied itself.
    #[kynos::get("/recordings/precoded")]
    async fn precoded() -> WithHeaders<Binary<OctetStream>, StatedCoding> {
        WithHeaders::new(Binary::new(octets()), StatedCoding("gzip"))
    }

    /// A `Content-Encoding` a handler attaches to its own response.
    #[derive(Clone, Copy, Debug)]
    struct StatedCoding(&'static str);

    impl kynos::extract::params::header::HeaderParams for StatedCoding {
        const NAMES: &'static [&'static str] = &["content-encoding"];
        const DESCRIBED: bool = false;
    }

    impl kynos::extract::params::header::EncodeHeaders for StatedCoding {
        fn encode(
            &self,
        ) -> Result<
            Vec<(kynos::http::HeaderName, kynos::http::HeaderValue)>,
            kynos::extract::params::header::UnencodableHeader,
        > {
            Ok(vec![(
                header::CONTENT_ENCODING,
                kynos::http::HeaderValue::from_static(self.0),
            )])
        }
    }

    /// The same octets under a *weak* one, which is the control.
    #[kynos::get("/recordings/weakly-tagged")]
    async fn weakly_tagged() -> WithHeaders<Binary<OctetStream>, ETag> {
        WithHeaders::new(Binary::new(octets()), ETag::weak("rev-42"))
    }

    fn service() -> Service<App> {
        Router::<App>::new()
            .mount(kynos::routes![
                recording,
                transcript,
                tagged,
                weakly_tagged,
                measured,
                precoded
            ])
            // Every size encoded, because these cases are about which
            // representations may be encoded rather than which are worth it.
            .intercept(Compression::new().min_size(0))
            .build(App::new())
            .expect("a describable router")
    }

    /// The 206 reaches the wire as the octets its `Content-Range` names.
    #[tokio::test]
    async fn a_partial_representation_is_never_compressed() {
        let service = service();
        let reply = get(&service, "/recordings/current")
            .header("accept-encoding", "gzip")
            .header("range", "bytes=0-99")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            reply.field(header::CONTENT_RANGE.as_str()).as_deref(),
            Some("bytes 0-99/640")
        );
        assert_eq!(reply.field(header::CONTENT_ENCODING.as_str()), None);
        assert_eq!(reply.body.len(), 100);
        assert_eq!(reply.body, octets()[..100]);
    }

    /// The 416 is not compressed either: its `Content-Range` describes the
    /// representation, and a coding applied here would say the same untruth
    /// about a body that is a problem document rather than a part.
    #[tokio::test]
    async fn an_unsatisfiable_range_is_never_compressed() {
        let service = service();
        let reply = get(&service, "/recordings/current")
            .header("accept-encoding", "gzip")
            .header("range", "bytes=99999-")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(
            reply.field(header::CONTENT_RANGE.as_str()).as_deref(),
            Some("bytes */640")
        );
        assert_eq!(reply.field(header::CONTENT_ENCODING.as_str()), None);
    }

    /// A whole representation that says it ranges is left alone as well.
    ///
    /// The 206 the client asks for next is sliced from the identity octets, so
    /// a 200 encoded here is the other half of the same representation under
    /// the same validator.
    #[tokio::test]
    async fn a_representation_that_advertises_ranges_is_never_compressed() {
        let service = service();
        let reply = get(&service, "/recordings/current")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::ACCEPT_RANGES.as_str()).as_deref(),
            Some("bytes")
        );
        assert_eq!(reply.field(header::CONTENT_ENCODING.as_str()), None);
        assert_eq!(reply.body, octets());
    }

    /// The pass control. Without it the three above hold just as well against a
    /// compression interceptor that has stopped encoding anything at all.
    ///
    /// Same octets, same media type, same interceptor: the only difference is
    /// that nothing here advertises a range.
    #[tokio::test]
    async fn a_representation_that_advertises_no_range_is_still_compressed() {
        let service = service();
        let reply = get(&service, "/recordings/transcript")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.field(header::ACCEPT_RANGES.as_str()), None);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
        assert!(reply.body.len() < octets().len());
    }

    /// A strong validator stops the encoder.
    ///
    /// RFC 9110 section 8.8.1: "if the origin server sends the same validator
    /// for a representation with a gzip content coding applied as it does for a
    /// representation with no content coding, then that validator is weak."
    /// Encoding beneath a strong tag makes the tag name two representations,
    /// which is exactly what section 8.8.1 says it may not.
    #[tokio::test]
    async fn a_strongly_tagged_representation_is_never_compressed() {
        let service = service();
        let reply = get(&service, "/recordings/tagged")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()),
            None,
            "a strong tag was left naming both the identity and the encoded form"
        );
        assert_eq!(reply.body.len(), octets().len());
    }

    /// The length a re-encoded response states is the length it sends.
    ///
    /// RFC 9110 section 8.6: "a sender MUST NOT forward a message with a
    /// Content-Length header field value that is known to be incorrect", and
    /// section 8.4 defines the representation "in terms of the coded form" — so
    /// a length written before encoding names a body that no longer exists.
    ///
    /// The handler here states its own length, which is what makes the case
    /// reachable: without one, hyper derives it from the encoded body and the
    /// defect is invisible.
    #[tokio::test]
    async fn a_re_encoded_response_states_the_length_it_actually_sends() {
        let service = service();
        let reply = get(&service, "/recordings/measured")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );

        let stated = reply
            .field(header::CONTENT_LENGTH.as_str())
            .expect("a stated length")
            .parse::<usize>()
            .expect("a decimal length");

        assert_eq!(
            stated,
            reply.body.len(),
            "the stated length names the identity octets, not the ones sent"
        );
        assert!(stated < octets().len());
    }

    /// A response already in a coding is sent as the handler made it: one
    /// `Content-Encoding` naming that coding, and its octets unchanged. Nothing
    /// else here advertises a range or a validator, so the coding is the only
    /// reason it is left alone; `/recordings/transcript` is its control.
    #[tokio::test]
    async fn an_already_encoded_response_is_left_as_the_handler_coded_it() {
        let service = service();
        let reply = get(&service, "/recordings/precoded")
            .header("accept-encoding", "zstd, gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.fields(header::CONTENT_ENCODING.as_str()), ["gzip"]);
        assert_eq!(reply.body, octets());
    }

    /// A weak validator does not, which is the control.
    ///
    /// A weak validator is *defined* as one that may be shared by two
    /// representations, so a response that already says `W/` is telling the
    /// truth after encoding. The pair differs in exactly that prefix.
    #[tokio::test]
    async fn a_weakly_tagged_representation_is_still_compressed() {
        let service = service();
        let reply = get(&service, "/recordings/weakly-tagged")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
        assert!(reply.body.len() < octets().len());
    }

    /// A body of unknown length under a handler-stated `Content-Length`.
    ///
    /// The encoder cannot restate the length here, since it is not known until
    /// after the head has gone, so the only true length field is none.
    mod streamed {
        use std::convert::Infallible;

        use bytes::Bytes;
        use kynos::{
            Router,
            http::{StatusCode, header, media::OctetStream},
            middleware::compression::Compression,
            response::{headers::WithHeaders, stream::binary::BinaryStream},
        };

        use super::{
            super::support::{App, get},
            StatedLength,
        };

        /// Yields each chunk, then ends; no length is known in advance.
        struct Chunks(std::vec::IntoIter<Bytes>);

        impl futures_core::Stream for Chunks {
            type Item = Result<Bytes, Infallible>;

            fn poll_next(
                self: std::pin::Pin<&mut Self>,
                _: &mut std::task::Context<'_>,
            ) -> std::task::Poll<Option<Self::Item>> {
                std::task::Poll::Ready(self.get_mut().0.next().map(Ok))
            }
        }

        fn chunk() -> Bytes {
            Bytes::from(b"the quick brown fox jumps over the lazy dog. ".repeat(32))
        }

        #[kynos::get("/recordings/streamed")]
        async fn streamed() -> WithHeaders<BinaryStream<Chunks, OctetStream>, StatedLength> {
            WithHeaders::new(
                BinaryStream::new(Chunks(vec![chunk(), chunk()].into_iter())),
                StatedLength(chunk().len() * 2),
            )
        }

        /// A streamed encode states no length at all.
        ///
        /// RFC 9110 section 8.6: "a sender MUST NOT forward a message with a
        /// Content-Length header field value that is known to be incorrect".
        /// The handler's length counts the identity octets, so it is wrong the
        /// moment the body is encoded.
        #[tokio::test]
        async fn a_streamed_encode_states_no_length() {
            let service = Router::<App>::new()
                .mount(kynos::routes![streamed])
                .intercept(Compression::new())
                .build(App::new())
                .expect("a describable router");
            let reply = get(&service, "/recordings/streamed")
                .header("accept-encoding", "gzip")
                .call()
                .await;

            assert_eq!(reply.status, StatusCode::OK);
            assert_eq!(
                reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
                Some("gzip")
            );
            assert_eq!(
                reply.field(header::CONTENT_LENGTH.as_str()),
                None,
                "the encoded body kept the identity representation's Content-Length"
            );
            assert!(reply.body.len() < chunk().len() * 2);
        }
    }
}

/// A served asset is where the unsound splice was reachable end to end.
///
/// [`assets!`](kynos::assets) mints a strong entity tag from the file's
/// contents, and `If-Range` takes the strong comparison — so an encoded 200
/// carrying the identity file's tag is a validator the client is entitled to
/// resume against, and RFC 9110 section 15.3.7.3 then has it append identity
/// octets to an encoded prefix. Nothing reports an error; the file is simply
/// wrong.
///
/// The control for these lives in [`partial`], which drives the same
/// interceptor over a representation that advertises no range.
#[cfg(all(feature = "compression", feature = "assets"))]
mod ranged_assets {
    use kynos::{
        Router,
        http::{StatusCode, header},
        middleware::compression::Compression,
        router::{group::Group, service::Service},
    };

    use super::support::get;

    kynos::assets! {
        /// The same fixture set `tests/assets.rs` serves.
        struct Fixture;
        dir = "tests/assets",
        exclude = [".map"],
    }

    /// A file the set stores in one form only, so `Compression` is the only
    /// thing that could encode it.
    ///
    /// `css/app.css` used to be this fixture and no longer can be: it now ships
    /// with stored `.br` and `.gz` siblings, so a `gzip` request gets an encoded
    /// representation from the *set* and the assertion below would be testing
    /// the wrong mechanism. The composition of the two is asserted separately.
    const DOCS: &str = "<!doctype html>\n<title>Docs</title>\n";

    fn service() -> Service<()> {
        Router::<()>::new()
            .group(Group::new("/static").mount(Fixture::assets()))
            // Every size encoded: the file is 36 octets, under the default
            // threshold, and what is asserted is that the range guard, not the
            // threshold, leaves it alone.
            .intercept(Compression::new().min_size(0))
            .build(())
            .expect("a describable router")
    }

    /// The tag a client stores names the octets a later range is cut from.
    ///
    /// Asserted as one exchange pair rather than two tests, because the defect
    /// is the two disagreeing: either half alone is correct on its own terms.
    #[tokio::test]
    async fn a_resumed_asset_download_is_spliced_from_the_representation_its_tag_named() {
        let service = service();

        let whole = get(&service, "/static/docs/index.html")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(whole.status, StatusCode::OK);
        assert_eq!(whole.field(header::CONTENT_ENCODING.as_str()), None);
        assert_eq!(whole.text(), DOCS);

        let etag = whole
            .field(header::ETAG.as_str())
            .expect("an entity tag over the octets that were sent");

        // What a client that lost the connection after six bytes sends next.
        let resumed = get(&service, "/static/docs/index.html")
            .header("accept-encoding", "gzip")
            .header("if-range", &etag)
            .header("range", "bytes=6-")
            .call()
            .await;

        assert_eq!(resumed.status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            resumed.field(header::CONTENT_RANGE.as_str()).as_deref(),
            Some("bytes 6-35/36")
        );
        assert_eq!(resumed.field(header::CONTENT_ENCODING.as_str()), None);

        // The splice the client performs, which must reproduce the file.
        let mut spliced = whole.text()[..6].to_owned();
        spliced.push_str(&resumed.text());
        assert_eq!(spliced, DOCS);
    }

    /// A stored coding is served, ranged and resumed with `Compression` mounted.
    ///
    /// The composition the two halves have to have. `Compression` still refuses
    /// -- the response advertises `Accept-Ranges` and carries a strong tag --
    /// and the encoded octets come from the *set*, which minted a validator for
    /// them. That is the case the interceptor cannot reach and the asset server
    /// can: the coding and the tag are decided in the same place.
    #[tokio::test]
    async fn a_stored_coding_still_ranges_beneath_the_encoder() {
        let service = service();
        let stored = &include_bytes!("assets/css/app.css.gz")[..];

        let whole = get(&service, "/static/css/app.css")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(whole.status, StatusCode::OK);
        // From the set, not from the interceptor.
        assert_eq!(
            whole.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
        assert_eq!(&whole.body[..], stored);

        let etag = whole
            .field(header::ETAG.as_str())
            .expect("a tag over the octets that were sent");

        let resumed = get(&service, "/static/css/app.css")
            .header("accept-encoding", "gzip")
            .header("if-range", &etag)
            .header("range", "bytes=6-")
            .call()
            .await;

        assert_eq!(resumed.status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            resumed.field(header::CONTENT_RANGE.as_str()).as_deref(),
            Some(format!("bytes 6-{}/{}", stored.len() - 1, stored.len()).as_str())
        );

        let mut spliced = whole.body[..6].to_vec();
        spliced.extend_from_slice(&resumed.body);
        assert_eq!(spliced, stored);
    }
}

/// A configured compression level reaching the encoder.
///
/// The failure this rules out is silent and total: a builder that stores a
/// level and an encoder constructed without it compile perfectly, serve
/// perfectly, and differ from a correct implementation only in a number nobody
/// looks at. `Compression::min_size` had that shape once. So these compare two
/// services that differ in exactly the level, and assert the bytes differ.
#[cfg(feature = "compression")]
mod levels {
    use kynos::{
        Router,
        extract::body::binary::Binary,
        http::{StatusCode, header, media::OctetStream},
        middleware::compression::{
            Compression,
            levels::{BrotliLevel, GzipLevel, ZstdLevel},
        },
        router::service::Service,
    };

    use super::support::{App, get};

    /// Long enough that the level makes a measurable difference, and structured
    /// enough that a stronger search finds more than a weaker one.
    ///
    /// A constant repeat would compress to nearly nothing at every level and
    /// the sizes would coincide, which would make the assertions below pass for
    /// a level that was never applied.
    fn octets() -> Vec<u8> {
        (0..8_192_u32).fold(Vec::new(), |mut octets, index| {
            octets.extend_from_slice(
                format!("{index:x} the quick brown fox {}\n", index % 97).as_bytes(),
            );
            octets
        })
    }

    #[kynos::get("/report")]
    async fn report() -> Binary<OctetStream> {
        Binary::new(octets())
    }

    fn service(compression: Compression) -> Service<App> {
        Router::<App>::new()
            .mount(kynos::routes![report])
            .intercept(compression)
            .build(App::new())
            .expect("a describable router")
    }

    /// The encoded length under `compression`, for the coding `accept` asks for.
    async fn encoded_length(compression: Compression, accept: &str) -> usize {
        let service = service(compression);
        let reply = get(&service, "/report")
            .header("accept-encoding", accept)
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some(accept),
            "the fixture was not encoded, so nothing here says anything about levels"
        );

        reply.body.len()
    }

    #[tokio::test]
    async fn a_stronger_gzip_level_sends_fewer_bytes_than_a_weaker_one() {
        let fastest =
            encoded_length(Compression::new().gzip_level(GzipLevel::FASTEST), "gzip").await;
        let best = encoded_length(Compression::new().gzip_level(GzipLevel::BEST), "gzip").await;

        assert!(
            best < fastest,
            "gzip 9 produced {best} bytes and gzip 1 produced {fastest}"
        );
    }

    #[tokio::test]
    async fn a_stronger_brotli_quality_sends_fewer_bytes_than_a_weaker_one() {
        let fastest =
            encoded_length(Compression::new().brotli_level(BrotliLevel::FASTEST), "br").await;
        let best = encoded_length(Compression::new().brotli_level(BrotliLevel::BEST), "br").await;

        assert!(
            best < fastest,
            "brotli 11 produced {best} bytes and brotli 1 produced {fastest}"
        );
    }

    #[tokio::test]
    async fn a_stronger_zstd_level_sends_fewer_bytes_than_a_weaker_one() {
        let fastest =
            encoded_length(Compression::new().zstd_level(ZstdLevel::FASTEST), "zstd").await;
        let best = encoded_length(Compression::new().zstd_level(ZstdLevel::BEST), "zstd").await;

        assert!(
            best < fastest,
            "zstd 22 produced {best} bytes and zstd 1 produced {fastest}"
        );
    }

    /// The control the three above need: an unconfigured `Compression` still
    /// encodes, and encodes to something between the extremes. Without it they
    /// pass for a builder whose levels are the only thing that ever worked.
    #[tokio::test]
    async fn the_default_level_sits_between_the_two_extremes() {
        let fastest =
            encoded_length(Compression::new().gzip_level(GzipLevel::FASTEST), "gzip").await;
        let default = encoded_length(Compression::new(), "gzip").await;
        let best = encoded_length(Compression::new().gzip_level(GzipLevel::BEST), "gzip").await;

        assert!(
            best <= default && default < fastest,
            "gzip 1 produced {fastest}, the default {default}, and gzip 9 {best}"
        );
    }
}

/// A handler overruling negotiation for one response.
///
/// Negotiation decides *which* coding. This decides whether the question is
/// asked at all, and it is a property of the response rather than of the route
/// because both reasons for setting it are: a body that reflects a secret, and
/// a body too large to be worth sending as it is.
#[cfg(feature = "compression")]
mod encoding_policy {
    use kynos::{
        Router,
        error::rejection::RangeRejection,
        extract::body::binary::Binary,
        http::{StatusCode, etag::ETag, header, media::OctetStream},
        middleware::compression::{
            Compression,
            policy::{Encoding, WithEncoding},
        },
        response::{
            headers::WithHeaders,
            range::{Range, Ranged},
        },
        router::service::Service,
    };

    use super::support::{App, get};

    fn octets() -> Vec<u8> {
        b"0123456789".repeat(256)
    }

    /// Reflects attacker-chosen input beside something secret, which is the
    /// shape BREACH needs. Never encoded, whatever the client accepts.
    #[kynos::get("/confirm")]
    async fn confirm() -> WithEncoding<Binary<OctetStream>> {
        WithEncoding::new(Binary::new(octets()), Encoding::Disabled)
    }

    /// Too large to be worth sending as it is, so identity stops being an
    /// answer.
    #[kynos::get("/export")]
    async fn export() -> WithEncoding<Binary<OctetStream>> {
        WithEncoding::new(Binary::new(octets()), Encoding::Required)
    }

    /// Requires an encoding of a body with nothing in it.
    #[kynos::get("/empty-export")]
    async fn empty_export() -> WithEncoding<Binary<OctetStream>> {
        WithEncoding::new(Binary::new(Vec::new()), Encoding::Required)
    }

    /// The control: the same octets, saying nothing.
    #[kynos::get("/report")]
    async fn report() -> Binary<OctetStream> {
        Binary::new(octets())
    }

    /// Requires an encoding of a response under a strong validator, which
    /// `Compression` must leave alone.
    #[kynos::get("/tagged-export")]
    async fn tagged_export() -> WithEncoding<WithHeaders<Binary<OctetStream>, ETag>> {
        WithEncoding::new(
            WithHeaders::new(Binary::new(octets()), ETag::strong("rev-42")),
            Encoding::Required,
        )
    }

    /// Requires an encoding of a response that advertises ranges, which
    /// `Compression` must leave alone too.
    #[kynos::get("/ranged-export")]
    async fn ranged_export(
        range: Range<Binary<OctetStream>>,
    ) -> Result<WithEncoding<Ranged<Binary<OctetStream>>>, RangeRejection> {
        Ok(WithEncoding::new(
            range.apply(Binary::new(octets()))?,
            Encoding::Required,
        ))
    }

    fn service() -> Service<App> {
        Router::<App>::new()
            .mount(kynos::routes![
                confirm,
                export,
                empty_export,
                report,
                tagged_export,
                ranged_export
            ])
            .intercept(Compression::new())
            .build(App::new())
            .expect("a describable router")
    }

    #[tokio::test]
    async fn a_response_that_refuses_encoding_is_not_encoded() {
        let service = service();
        let reply = get(&service, "/confirm")
            .header("accept-encoding", "gzip, br, zstd")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.field(header::CONTENT_ENCODING.as_str()), None);
        assert_eq!(reply.body, octets());
    }

    /// The control for the case above, differing in exactly the policy: the
    /// same octets, the same request, no refusal. Without it that case passes
    /// for a service where compression is simply not running.
    #[tokio::test]
    async fn a_response_that_says_nothing_is_encoded_as_usual() {
        let service = service();
        let reply = get(&service, "/report")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
    }

    #[tokio::test]
    async fn a_response_that_requires_encoding_is_encoded() {
        let service = service();
        let reply = get(&service, "/export")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
    }

    /// `Required` outranks `min_size`: a body under the threshold, to a client
    /// that accepts a coding, is encoded rather than refused. The policy
    /// promises "encode it, or refuse the request with 406", and the 406 is
    /// for a client that takes only identity — this one did not.
    #[tokio::test]
    async fn a_required_encoding_under_min_size_is_still_encoded() {
        let service = Router::<App>::new()
            .mount(kynos::routes![export])
            .intercept(Compression::new().min_size(4_096))
            .build(App::new())
            .expect("a describable router");
        let reply = get(&service, "/export")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
    }

    /// An empty body has no encoded form to send, and identity is not an
    /// answer, so even a client that accepts gzip is refused.
    #[tokio::test]
    async fn an_empty_body_that_requires_encoding_is_refused() {
        let reply = get(&service(), "/empty-export")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::NOT_ACCEPTABLE);
    }

    /// A response that requires a coding and is one `Compression` must leave
    /// alone — strongly tagged, or advertising ranges, whole or partial — has
    /// two demands nothing can meet, and is refused 406 though the client
    /// accepts gzip. `/export` above is the control: the same requirement, and
    /// nothing that leaves it alone.
    #[tokio::test]
    async fn a_required_encoding_of_a_response_left_alone_is_refused() {
        let service = service();

        for (target, range) in [
            ("/tagged-export", None),
            ("/ranged-export", None),
            ("/ranged-export", Some("bytes=0-99")),
        ] {
            let mut request = get(&service, target).header("accept-encoding", "gzip");
            if let Some(range) = range {
                request = request.header("range", range);
            }
            let reply = request.call().await;

            assert_eq!(
                reply.status,
                StatusCode::NOT_ACCEPTABLE,
                "{target}, range {range:?}"
            );
            assert_eq!(reply.field(header::CONTENT_ENCODING.as_str()), None);
        }
    }

    /// RFC 9110 section 12.5.3 rule 1: with no `Accept-Encoding`, "any content
    /// coding is considered acceptable", so a response that excludes identity
    /// still has one to be sent in, and it is the server's first preference.
    #[tokio::test]
    async fn a_required_encoding_is_applied_when_no_coding_is_named() {
        let reply = get(&service(), "/export").call().await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("zstd")
        );
    }

    /// The control, and the other half of the decision: a response that does
    /// not require a coding goes out as it is, since identity is acceptable
    /// too and is what a client that named nothing is likeliest to read.
    #[tokio::test]
    async fn a_response_that_says_nothing_is_not_encoded_when_no_coding_is_named() {
        let reply = get(&service(), "/report").call().await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.field(header::CONTENT_ENCODING.as_str()), None);
        assert_eq!(reply.body, octets());
    }

    /// The point of `Required`. A client that will take only identity is told
    /// no, rather than handed the whole representation uncompressed.
    #[tokio::test]
    async fn a_client_that_will_take_only_identity_is_refused_what_requires_encoding() {
        let service = service();
        let reply = get(&service, "/export")
            .header("accept-encoding", "identity")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::NOT_ACCEPTABLE);
    }

    /// Repeated `Accept-Encoding` lines are one field (RFC 9110 section 5.3):
    /// `br;q=0` and `identity;q=0` together leave nothing acceptable, though
    /// each line alone leaves identity. Sent in both orders, so a reader of
    /// only the first line or only the last is caught either way.
    #[tokio::test]
    async fn every_accept_encoding_line_is_read() {
        let service = service();

        for (first, second) in [("br;q=0", "identity;q=0"), ("identity;q=0", "br;q=0")] {
            let reply = get(&service, "/report")
                .header("accept-encoding", first)
                .header("accept-encoding", second)
                .call()
                .await;

            assert_eq!(
                reply.status,
                StatusCode::NOT_ACCEPTABLE,
                "lines {first:?} then {second:?}"
            );
        }
    }

    /// The control for it, and the one that shows `Required` is a per-response
    /// decision rather than something the interceptor does to every route: the
    /// same client, the same service, a response that did not ask.
    #[tokio::test]
    async fn the_same_client_is_served_a_response_that_did_not_require_encoding() {
        let service = service();
        let reply = get(&service, "/report")
            .header("accept-encoding", "identity")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.field(header::CONTENT_ENCODING.as_str()), None);
        assert_eq!(reply.body, octets());
    }
}

/// A streamed response whose producer failed, told apart from one that ended.
///
/// `Compression` re-encodes a body of unknown length as it streams, so it
/// stands between `Watched` and the body that failed: whether the response was
/// delivered is a question it answers, and an `Observer` is the only place the
/// answer is visible.
#[cfg(feature = "compression")]
mod streamed_failure {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use kynos::{
        Router,
        http::{Request, body::Body, header, media::OctetStream},
        middleware::{Completion, Observer, compression::Compression},
        response::stream::binary::BinaryStream,
        router::{operation::Route, service::Service},
    };

    /// Counts the responses reported as not delivered, and records the octets
    /// of each one reported as delivered.
    struct Disconnects(Arc<AtomicUsize>, Arc<Mutex<Vec<u64>>>);

    impl Observer<()> for Disconnects {
        fn on_response(&self, _: &kynos::middleware::Exchange<'_>, (): &()) {}

        fn on_complete(&self, _: Option<Route<'_>>, completion: &Completion, (): &()) {
            self.1
                .lock()
                .expect("an unpoisoned record")
                .push(completion.body_bytes);
        }

        fn on_disconnect(&self, _: Option<Route<'_>>, _: std::time::Duration, (): &()) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A stream that yields one chunk, then fails if `fails`, else ends.
    struct OneChunk {
        polls: u8,
        fails: bool,
    }

    impl futures_core::Stream for OneChunk {
        type Item = Result<bytes::Bytes, std::io::Error>;

        fn poll_next(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Self::Item>> {
            let this = self.get_mut();
            this.polls += 1;

            std::task::Poll::Ready(match this.polls {
                1 => Some(Ok(bytes::Bytes::from_static(b"chunk"))),
                2 if this.fails => Some(Err(std::io::Error::other("the producer failed part-way"))),
                _ => None,
            })
        }
    }

    #[kynos::get("/failing")]
    async fn failing() -> BinaryStream<OneChunk, OctetStream> {
        BinaryStream::new(OneChunk {
            polls: 0,
            fails: true,
        })
    }

    #[kynos::get("/finishing")]
    async fn finishing() -> BinaryStream<OneChunk, OctetStream> {
        BinaryStream::new(OneChunk {
            polls: 0,
            fails: false,
        })
    }

    /// Serves `target` gzip-encoded under `Compression`, reads the body to its
    /// end or its first error, and hands back whether it finished with the
    /// disconnects observed.
    async fn ended(target: &str) -> Ended {
        let disconnects = Arc::new(AtomicUsize::new(0));
        let completions = Arc::new(Mutex::new(Vec::new()));
        let service: Service<()> = Router::<()>::new()
            .mount(kynos::routes![failing, finishing])
            .observe(Disconnects(
                Arc::clone(&disconnects),
                Arc::clone(&completions),
            ))
            .intercept(Compression::new())
            .build(())
            .expect("a describable router");

        let mut request = Request::new(Body::empty());
        *request.uri_mut() = target.parse().expect("a usable request target");
        request.headers_mut().insert(
            header::ACCEPT_ENCODING,
            header::HeaderValue::from_static("gzip"),
        );

        let response = service.call(request).await;

        // Otherwise the case is about the uncompressed path, where `Watched`
        // sees the producer's body directly.
        assert_eq!(
            response.headers().get(header::CONTENT_ENCODING),
            Some(&header::HeaderValue::from_static("gzip"))
        );

        let sent = http_body_util::BodyExt::collect(response.into_body())
            .await
            .ok()
            .map(|collected| collected.to_bytes().len() as u64);

        Ended {
            sent,
            disconnects: disconnects.load(Ordering::SeqCst),
            completions: completions.lock().expect("an unpoisoned record").clone(),
        }
    }

    /// How one response ended, as the reader and the observer each saw it.
    struct Ended {
        /// The octets read, when the body read to its end.
        sent: Option<u64>,
        disconnects: usize,
        /// The octets each `on_complete` reported.
        completions: Vec<u64>,
    }

    /// A compressed response whose producer failed part-way was not delivered.
    #[tokio::test]
    async fn a_failed_stream_is_reported_as_interrupted() {
        let ended = ended("/failing").await;

        assert_eq!(
            ended.sent, None,
            "a failing producer's body read to its end"
        );
        assert_eq!(
            ended.disconnects, 1,
            "a compressed response that failed part-way was reported as delivered"
        );
        assert_eq!(ended.completions, Vec::<u64>::new());
    }

    /// The pass control: the same stream, ending instead of failing, is
    /// reported as delivered, counting the encoded octets the peer received
    /// rather than the producer's.
    #[tokio::test]
    async fn a_finished_stream_is_reported_complete_with_its_encoded_length() {
        let ended = ended("/finishing").await;

        let sent = ended
            .sent
            .expect("a finishing producer's body did not read to its end");
        assert_ne!(sent, b"chunk".len() as u64, "the body was not encoded");
        assert_eq!(ended.disconnects, 0);
        assert_eq!(ended.completions, vec![sent]);
    }
}

/// The default `min_size`, at its boundary: a body one octet short of 2 KiB is
/// sent as it is and one of exactly 2 KiB is encoded. `middleware.md` records
/// the measurement the number is read from; this is what holds the number.
#[cfg(feature = "compression")]
mod default_threshold {
    use kynos::{
        Router,
        extract::body::binary::Binary,
        http::{StatusCode, header, media::OctetStream},
        middleware::compression::{
            Compression,
            policy::{Encoding, WithEncoding},
        },
        router::service::Service,
    };

    use super::support::{App, get};

    /// `length` octets that compress well, so an encoded reply is visibly one.
    fn octets(length: usize) -> Vec<u8> {
        b"0123456789".iter().copied().cycle().take(length).collect()
    }

    #[kynos::get("/just-under")]
    async fn just_under() -> Binary<OctetStream> {
        Binary::new(octets(2_047))
    }

    #[kynos::get("/at")]
    async fn at() -> Binary<OctetStream> {
        Binary::new(octets(2_048))
    }

    /// Under the threshold, but the handler says identity is not an answer.
    #[kynos::get("/required")]
    async fn required() -> WithEncoding<Binary<OctetStream>> {
        WithEncoding::new(Binary::new(octets(2_047)), Encoding::Required)
    }

    fn service() -> Service<App> {
        service_with(Compression::new())
    }

    fn service_with(compression: Compression) -> Service<App> {
        Router::<App>::new()
            .mount(kynos::routes![just_under, at, required])
            .intercept(compression)
            .build(App::new())
            .expect("a describable router")
    }

    #[tokio::test]
    async fn a_body_under_two_kibibytes_is_sent_as_it_is_by_default() {
        let reply = get(&service(), "/just-under")
            .header("accept-encoding", "gzip, br, zstd")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.field(header::CONTENT_ENCODING.as_str()), None);
        assert_eq!(reply.body, octets(2_047));
    }

    /// `Default` is a second constructor, and it states the same boundary.
    #[tokio::test]
    async fn the_default_value_has_the_same_boundary() {
        let service = service_with(Compression::default());
        let under = get(&service, "/just-under")
            .header("accept-encoding", "gzip")
            .call()
            .await;
        let at = get(&service, "/at")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(under.field(header::CONTENT_ENCODING.as_str()), None);
        assert_eq!(
            at.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
    }

    #[tokio::test]
    async fn a_body_of_two_kibibytes_is_encoded_by_default() {
        let reply = get(&service(), "/at")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
        assert!(reply.body.len() < 2_048);
    }

    /// The threshold is the service's opinion, and a response that requires an
    /// encoding outranks it: under the default, to a client accepting gzip, it
    /// is encoded.
    #[tokio::test]
    async fn a_required_encoding_outranks_the_default_threshold() {
        let reply = get(&service(), "/required")
            .header("accept-encoding", "gzip")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip")
        );
    }
}

/// Request-body decompression: the direction `Accept-Encoding` says nothing
/// about.
///
/// RFC 9110 section 8.4 governs what arrives (`Content-Encoding`, listed in the
/// order applied) and section 15.5.16 what a refusal looks like. The
/// interesting assertions are not that gzip round-trips — that is
/// `async-compression`'s property, not this crate's — but that the *request*
/// the handler receives has been made honest: the coding gone, the length
/// restated, and the metadata that described the coded form removed rather than
/// left to mislead.
#[cfg(feature = "compression")]
mod decompression {
    use kynos::{
        Router,
        error::problem::ProblemType,
        extract::{
            body::text::Text,
            params::header::{
                DecodeHeaders, EncodeHeaders, HeaderParams, Headers, UnencodableHeader,
            },
        },
        http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
        middleware::{compression::Compression, decompression::Decompression},
        router::service::Service,
    };

    use super::inlined;
    use super::support::{App, post};

    /// Repetitive enough that its ratio is far past anything a real payload
    /// reaches, which is what the bomb cases need.
    fn payload() -> String {
        "kynos ".repeat(4_096)
    }

    /// Echoes what it was given.
    ///
    /// The echo is what proves the handler saw decoded octets: `Text` handed
    /// the coded form would return the gzip stream, and the comparison below
    /// would fail on it.
    #[kynos::post("/echo")]
    async fn echo(Text(body): Text) -> Text {
        Text(body)
    }

    /// The three fields that described the coded form, reported as the handler
    /// received them.
    ///
    /// Hand-written rather than derived: what is under test is which of them
    /// survived, so the group has to be able to say "absent" rather than fail
    /// to decode.
    #[derive(Debug)]
    struct CodedForm {
        encoding: Option<String>,
        length: Option<String>,
        digest: Option<String>,
    }

    impl HeaderParams for CodedForm {
        const NAMES: &'static [&'static str] =
            &["content-encoding", "content-length", "content-digest"];
    }

    impl DecodeHeaders for CodedForm {
        fn decode(headers: &HeaderMap) -> Result<Self, kynos::error::rejection::HeaderRejection> {
            let read = |name: &str| {
                headers
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(ToOwned::to_owned)
            };

            Ok(Self {
                encoding: read("content-encoding"),
                length: read("content-length"),
                digest: read("content-digest"),
            })
        }
    }

    impl EncodeHeaders for CodedForm {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            Ok(Vec::new())
        }
    }

    ///
    /// It reads the body too, which it then ignores: `Decompression` runs only
    /// where a body is read, so a head-only handler would see the coded form's
    /// fields untouched.
    #[kynos::post("/fields")]
    async fn fields(Headers(coded): Headers<CodedForm>, Text(_body): Text) -> Text {
        let shown = |field: Option<String>| field.unwrap_or_else(|| "<absent>".to_owned());

        Text(format!(
            "encoding={} length={} digest={}",
            shown(coded.encoding),
            shown(coded.length),
            shown(coded.digest),
        ))
    }

    fn service(decompression: Decompression) -> Service<App> {
        Router::<App>::new()
            .mount(kynos::routes![echo, fields])
            .intercept(decompression)
            .build(App::new())
            .expect("a describable router")
    }

    /// Gzips `bytes` by asking Kynos's own encoder for them.
    ///
    /// No new dev-dependency: `sse.rs` records why one is expensive here — the
    /// UI snapshots embed rustc's "the following other types implement" lists.
    /// The codec is `async-compression`'s in both directions anyway, and what
    /// these cases are about is the interceptor's plumbing rather than gzip.
    async fn gzipped(bytes: &str) -> bytes::Bytes {
        let encoder = Router::<App>::new()
            .mount(kynos::routes![echo])
            // Payloads as short as five octets are encoded all the same.
            .intercept(Compression::new().min_size(0))
            .build(App::new())
            .expect("a describable router");

        let reply = post(&encoder, "/echo")
            .header("accept-encoding", "gzip")
            .header("content-type", "text/plain")
            .body(bytes.to_owned())
            .call()
            .await;

        assert_eq!(
            reply.field(header::CONTENT_ENCODING.as_str()).as_deref(),
            Some("gzip"),
            "the fixture was not encoded, so nothing below tests decoding"
        );

        reply.body
    }

    #[tokio::test]
    async fn a_gzipped_body_reaches_the_handler_decoded() {
        let encoded = gzipped(&payload()).await;
        let service = service(Decompression::new(1024 * 1024));

        let reply = post(&service, "/echo")
            .header("content-encoding", "gzip")
            .header("content-type", "text/plain")
            .body(encoded)
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.text(), payload());
    }

    /// The pass control, differing in one property: no coding was applied. A
    /// body that was never encoded must arrive untouched, or mounting this
    /// would break every plain request on the route.
    #[tokio::test]
    async fn a_plain_body_reaches_the_handler_unchanged() {
        let service = service(Decompression::new(1024 * 1024));
        let reply = post(&service, "/echo")
            .header("content-type", "text/plain")
            .body(payload())
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.text(), payload());
    }

    /// The limit here is the route's body limit, so it replaces the default
    /// every buffering extractor applies: a body past 2 MiB and within it
    /// reaches the handler rather than the extractor's 413.
    #[tokio::test]
    async fn its_limit_replaces_the_extractor_default() {
        let body = "n".repeat(2 * 1024 * 1024 + 1);
        let service = service(Decompression::new(4 * 1024 * 1024));

        let reply = post(&service, "/echo")
            .header("content-type", "text/plain")
            .body(body.clone())
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body.len(), body.len());
    }

    /// RFC 9110 section 8.4: the representation *is* the coded form, and "all
    /// other metadata about the representation is about the coded form". Once
    /// the coded form is gone that metadata describes nothing — a
    /// `Content-Length` left at the compressed size, or a digest computed over
    /// compressed octets, is a statement about a body that no longer exists.
    #[tokio::test]
    async fn the_metadata_of_the_coded_form_does_not_survive_it() {
        let encoded = gzipped(&payload()).await;
        let service = service(Decompression::new(1024 * 1024));

        let reply = post(&service, "/fields")
            .header("content-encoding", "gzip")
            .header("content-length", &encoded.len().to_string())
            .header("content-digest", "sha-256=:deadbeef:")
            .header("content-type", "text/plain")
            .body(encoded)
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.text(),
            format!(
                "encoding=<absent> length={} digest=<absent>",
                payload().len()
            )
        );
    }

    /// The control for the case above: the same route with nothing to strip.
    /// Without it that case passes for an interceptor that removes those fields
    /// from every request, encoded or not.
    #[tokio::test]
    async fn a_plain_body_keeps_the_metadata_that_still_describes_it() {
        let service = service(Decompression::new(1024 * 1024));
        let body = payload();

        let reply = post(&service, "/fields")
            .header("content-length", &body.len().to_string())
            .header("content-digest", "sha-256=:deadbeef:")
            .header("content-type", "text/plain")
            .body(body.clone())
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.text(),
            format!(
                "encoding=<absent> length={} digest=sha-256=:deadbeef:",
                body.len()
            )
        );
    }

    /// Section 8.4 permits a 415 for a coding the server will not accept, and
    /// section 15.5.16 says `Accept-Encoding` ought to ride on it — otherwise
    /// the client is told no without being told what would work.
    #[tokio::test]
    async fn an_unsupported_coding_is_refused_with_what_would_have_worked() {
        let service = service(Decompression::new(1024 * 1024));
        let reply = post(&service, "/echo")
            .header("content-encoding", "deflate")
            .header("content-type", "text/plain")
            .body(payload())
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(
            reply.field(header::ACCEPT_ENCODING.as_str()).as_deref(),
            Some("zstd, br, gzip")
        );
    }

    /// A body that claims a coding it is not is a malformed request, not an
    /// unsupported one: the server understands `gzip` perfectly well.
    #[tokio::test]
    async fn a_body_that_is_not_what_it_claims_is_a_bad_request() {
        let service = service(Decompression::new(1024 * 1024));
        let reply = post(&service, "/echo")
            .header("content-encoding", "gzip")
            .header("content-type", "text/plain")
            .body("this is not a gzip stream")
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(
            reply.field(header::ACCEPT_ENCODING.as_str()),
            None,
            "a body that failed to decode is not a complaint about the coding"
        );
    }

    /// The attack the caps exist for. A few kilobytes on the wire become
    /// megabytes in memory, and a limit measured before decoding waves it
    /// through — which is why `BodySize` is not the guard for this route.
    #[tokio::test]
    async fn a_body_that_expands_past_the_absolute_limit_is_refused() {
        let encoded = gzipped(&payload()).await;

        assert!(
            encoded.len() < 1_024,
            "the fixture must pass a limit on the encoded bytes to say anything: {}",
            encoded.len()
        );

        let service = service(Decompression::new(1_024));
        let reply = post(&service, "/echo")
            .header("content-encoding", "gzip")
            .header("content-type", "text/plain")
            .body(encoded)
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// The cheaper check, and the one that binds first: this payload is well
    /// inside the absolute limit and still expands past a plausible multiple of
    /// what arrived.
    #[tokio::test]
    async fn a_body_that_expands_past_the_ratio_is_refused() {
        let encoded = gzipped(&payload()).await;
        let service = service(Decompression::new(10 * 1024 * 1024).max_ratio(4));

        let reply = post(&service, "/echo")
            .header("content-encoding", "gzip")
            .header("content-type", "text/plain")
            .body(encoded)
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// The control for both bomb cases: the same interceptor, the same route, a
    /// payload inside both bounds. Without it they pass for an interceptor that
    /// refuses everything.
    #[tokio::test]
    async fn a_body_inside_both_bounds_is_handed_on() {
        let encoded = gzipped("kynos").await;
        let service = service(Decompression::new(10 * 1024 * 1024).max_ratio(100));

        let reply = post(&service, "/echo")
            .header("content-encoding", "gzip")
            .header("content-type", "text/plain")
            .body(encoded)
            .call()
            .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.text(), "kynos");
    }

    // --- The three problem types the three refusals name ------------------

    /// One marker per refusal, which is the whole of why `Undecodable` takes
    /// three parameters and not one.
    struct UnknownCoding;
    struct NotWhatItClaimed;
    struct Bomb;

    impl ProblemType for UnknownCoding {
        const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/coding");
    }

    impl ProblemType for NotWhatItClaimed {
        const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/malformed");
    }

    impl ProblemType for Bomb {
        const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/bomb");
    }

    /// The three statuses publish three different URIs, on the wire and in the
    /// declaration.
    ///
    /// The case one shared marker would pass and must not: it would put one URI
    /// on all three, declaring a malformed body and an unsupported coding the
    /// same problem type — and, now that the declaration is a `const` a
    /// validator reads, declaring it to the conformance harness.
    #[tokio::test]
    async fn three_refusals_publish_three_types_on_both_halves() {
        let service = Router::<App>::new()
            .mount(kynos::routes![echo, fields])
            .intercept(
                Decompression::new(64)
                    .unsupported_coding_problem_type::<UnknownCoding>()
                    .malformed_problem_type::<NotWhatItClaimed>()
                    .too_large_problem_type::<Bomb>(),
            )
            .build(App::new())
            .expect("a describable router");

        let refused = |coding: &'static str, body: String| {
            let service = &service;
            async move {
                post(service, "/echo")
                    .header("content-encoding", coding)
                    .header("content-type", "text/plain")
                    .body(body)
                    .call()
                    .await
            }
        };

        let unsupported = refused("deflate", "anything".to_owned()).await;
        assert_eq!(unsupported.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(
            unsupported.json()["type"],
            "https://errors.example.com/coding"
        );

        let malformed = refused("gzip", "this is not a gzip stream".to_owned()).await;
        assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
        assert_eq!(
            malformed.json()["type"],
            "https://errors.example.com/malformed"
        );

        let too_large = refused("identity", payload()).await;
        assert_eq!(too_large.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(too_large.json()["type"], "https://errors.example.com/bomb");

        // And the declaration says the same three, keyed by the status each
        // answers with. `contains` rather than equality: `/echo` takes a body,
        // so its 400 and 415 are the union of this interceptor's branch with
        // the extractor's `about:blank` one — which is the union rule working,
        // and would be invisible if each status published one branch.
        let declared = serde_json::to_value(inlined(service.openapi().clone()))
            .expect("a serializable document");
        let responses = &declared["paths"]["/echo"]["post"]["responses"];

        for (status, uri) in [
            (400, "https://errors.example.com/malformed"),
            (413, "https://errors.example.com/bomb"),
            (415, "https://errors.example.com/coding"),
        ] {
            let published = published_types(
                &responses[status.to_string()]["content"]["application/problem+json"]["schema"],
            );

            assert!(
                published.iter().any(|declared| declared == uri),
                "the declared {status} publishes {published:?}, not the {uri} the wire sent"
            );
        }
    }

    /// Every type URI one declared problem response narrows to.
    ///
    /// One branch is a bare `allOf`; several are a `oneOf` of them, which is
    /// what a status an extractor also claims produces.
    fn published_types(schema: &serde_json::Value) -> Vec<String> {
        let narrowed = |branch: &serde_json::Value| {
            branch["allOf"][1]["properties"]["type"]["const"]
                .as_str()
                .map(ToOwned::to_owned)
        };

        match schema["oneOf"].as_array() {
            Some(branches) => branches.iter().filter_map(narrowed).collect(),
            None => narrowed(schema).into_iter().collect(),
        }
    }
}
