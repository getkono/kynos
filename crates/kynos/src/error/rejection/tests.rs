use super::{
    AuthRejection, BodyRejection, ConnectInfoRejection, HeaderRejection, NegotiationRejection,
    PathRejection, QueryRejection, RangeRejection,
};
use serde_json::Value;

use crate::{error::problem::IntoProblem, http::StatusCode};

/// Every status a rejection can return at run time has to appear in the set it
/// declares, or the description advertises one thing and the service does
/// another. `statuses()` is written by hand, so this is the assertion that
/// keeps the two halves aligned.
fn declares(observed: &[StatusCode], declared: &[StatusCode]) {
    for status in observed {
        assert!(
            declared.contains(status),
            "{status} is produced but not declared"
        );
    }
}

#[test]
fn a_path_rejection_is_a_bad_request() {
    let rejection = PathRejection::Invalid {
        name: "id".into(),
        detail: "not a number".into(),
    };

    assert_eq!(rejection.status(), StatusCode::BAD_REQUEST);
    declares(&[rejection.status()], PathRejection::statuses());
}

#[test]
fn a_query_rejection_is_a_bad_request() {
    let rejection = QueryRejection::Invalid {
        name: "page".into(),
        detail: "not a number".into(),
    };

    assert_eq!(rejection.status(), StatusCode::BAD_REQUEST);
    declares(&[rejection.status()], QueryRejection::statuses());
}

#[test]
fn a_header_rejection_is_a_bad_request() {
    let rejection = HeaderRejection::Invalid {
        name: "X-Request-Id".into(),
        detail: "not a uuid".into(),
    };

    assert_eq!(rejection.status(), StatusCode::BAD_REQUEST);
    declares(&[rejection.status()], HeaderRejection::statuses());
}

/// The four body failures are four statuses. Syntax and schema are kept apart
/// because only one of them tells a client its serializer is wrong.
#[test]
fn each_body_failure_has_its_own_status() {
    let observed = [
        BodyRejection::Syntax {
            detail: "unexpected end of input".into(),
        },
        BodyRejection::Schema {
            failures: [("/id".to_owned(), "expected integer".to_owned())]
                .into_iter()
                .collect(),
            problem: None,
        },
        BodyRejection::UnsupportedMediaType {
            received: Some("text/csv".into()),
        },
        BodyRejection::TooLarge { limit: 1_024 },
    ];

    let statuses: Vec<_> = observed.iter().map(BodyRejection::status).collect();

    assert_eq!(
        statuses,
        [
            StatusCode::BAD_REQUEST,
            StatusCode::UNPROCESSABLE_ENTITY,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            StatusCode::PAYLOAD_TOO_LARGE,
        ]
    );
    declares(&statuses, BodyRejection::statuses());
}

/// A read that failed with a stall is the 408 naming the limit it passed,
/// however deep a reader wrapped it -- `multer` keeps the body's error as its
/// own `source` -- and any other failed read is the 400 saying what failed.
#[cfg(feature = "server")]
#[test]
fn a_stalled_read_is_the_408_and_any_other_failed_read_the_400() {
    use std::time::Duration;

    use crate::http::body::BodyStalled;

    /// A reader's own error, keeping the body's as its source.
    #[derive(Debug, thiserror::Error)]
    #[error("failed to read stream")]
    struct Wrapping(#[source] Box<dyn std::error::Error + Send + Sync>);

    let after = Duration::from_secs(30);
    for failure in [
        Box::new(BodyStalled::new(after)) as Box<dyn std::error::Error + Send + Sync>,
        Box::new(Wrapping(Box::new(BodyStalled::new(after)))),
    ] {
        let rejection = BodyRejection::read_failed(&*failure);
        assert!(
            matches!(rejection, BodyRejection::Stalled { after: passed } if passed == after),
            "{failure}: {rejection:?}"
        );
        let problem = rejection.into_problem();
        assert_eq!(problem.status, StatusCode::REQUEST_TIMEOUT);
        assert_eq!(
            problem.detail.as_deref(),
            Some("the request body sent nothing for 30s")
        );
    }

    let reset = Wrapping(Box::new(std::io::Error::from(
        std::io::ErrorKind::ConnectionReset,
    )));
    let rejection = BodyRejection::read_failed(&reset);
    assert!(
        matches!(&rejection, BodyRejection::Syntax { detail } if detail == "failed to read stream"),
        "{rejection:?}"
    );
}

/// A schema failure is a set, so it travels as RFC 9457's `errors` extension:
/// one `{pointer, detail}` entry per failing pointer, in pointer order, with
/// the variant's sentence alone as `detail`.
///
/// The failures are inserted out of order, so the array's order is the map's
/// rather than the caller's.
#[test]
fn a_schema_failure_travels_as_one_errors_entry_per_pointer() {
    let problem = BodyRejection::Schema {
        failures: [
            ("/name".to_owned(), "expected a string".to_owned()),
            ("/age".to_owned(), "expected an integer".to_owned()),
        ]
        .into_iter()
        .collect(),
        problem: None,
    }
    .into_problem();

    assert_eq!(
        serde_json::to_value(problem).expect("a problem serializes"),
        serde_json::json!({
            "type": "about:blank",
            "title": "Unprocessable Entity",
            "status": 422,
            "detail": "the request body does not satisfy its schema",
            "errors": [
                { "pointer": "/age", "detail": "expected an integer" },
                { "pointer": "/name", "detail": "expected a string" },
            ],
        })
    );
}

/// A query string that breaks a bound travels as a body's schema failure does,
/// at the parameter's own 400, its sentence naming the parameter the pointers
/// read into.
#[test]
fn a_query_schema_failure_travels_as_one_errors_entry_per_pointer() {
    let problem = QueryRejection::Schema {
        name: "querystring".into(),
        failures: [
            ("/limit".to_owned(), "must be at most 100".to_owned()),
            ("/from".to_owned(), "must be at least 1".to_owned()),
        ]
        .into_iter()
        .collect(),
        problem: None,
    }
    .into_problem();

    assert_eq!(
        serde_json::to_value(problem).expect("a problem serializes"),
        serde_json::json!({
            "type": "about:blank",
            "title": "Bad Request",
            "status": 400,
            "detail": "query parameter `querystring` does not satisfy its schema",
            "errors": [
                { "pointer": "/from", "detail": "must be at least 1" },
                { "pointer": "/limit", "detail": "must be at most 100" },
            ],
        })
    );
}

/// A path parameter, header or cookie that breaks a bound travels as a query
/// parameter does: its 400, its sentence naming it, and one `errors` entry at
/// the pointer into its value.
#[test]
fn a_path_header_or_cookie_schema_failure_travels_as_an_errors_entry() {
    let failures = || [(String::new(), "must be at least 1".to_owned())].into();
    let problems = [
        (
            PathRejection::Schema {
                name: "id".into(),
                failures: failures(),
                problem: None,
            }
            .into_problem(),
            "path parameter `id` does not satisfy its schema",
        ),
        (
            HeaderRejection::Schema {
                name: "X-Page".into(),
                failures: failures(),
                problem: None,
            }
            .into_problem(),
            "header `X-Page` does not satisfy its schema",
        ),
        #[cfg(feature = "cookie")]
        (
            super::CookieRejection::Schema {
                name: "page".into(),
                failures: failures(),
                problem: None,
            }
            .into_problem(),
            "cookie `page` does not satisfy its schema",
        ),
    ];

    for (problem, detail) in problems {
        assert_eq!(
            serde_json::to_value(problem).expect("a problem serializes"),
            serde_json::json!({
                "type": "about:blank",
                "title": "Bad Request",
                "status": 400,
                "detail": detail,
                "errors": [{ "pointer": "", "detail": "must be at least 1" }],
            })
        );
    }
}

/// The problem type the schema failures below name.
const NAMED: &str = "https://errors.example.com/validation-failed";

/// A schema failure naming a problem carries what it names and defaults the
/// rest, as a body's and as a parameter's: the status's reason phrase as its
/// title, the input's own status, and the rejection's sentence as its detail.
/// The `errors` member is unchanged by it.
#[test]
fn a_schema_failure_carries_the_problem_its_schema_names() {
    use crate::schema::constraints::{ConstraintDetail, ConstraintProblem};

    let failures = || {
        [
            ("/limit".to_owned(), "must be at most 100".to_owned()),
            ("/from".to_owned(), "must be at least 1".to_owned()),
        ]
        .into()
    };
    let plain = ConstraintProblem::of_type(NAMED);
    let whole = plain
        .titled("The request is invalid")
        .unprocessable()
        .with_detail(ConstraintDetail::FirstFailure);
    let body = |problem| BodyRejection::Schema {
        failures: failures(),
        problem: Some(problem),
    };
    let query = |problem| QueryRejection::Schema {
        name: "querystring".into(),
        failures: failures(),
        problem: Some(problem),
    };

    let cases = [
        (
            body(plain).into_problem(),
            "Unprocessable Entity",
            422,
            "the request body does not satisfy its schema",
        ),
        (
            query(plain).into_problem(),
            "Bad Request",
            400,
            "query parameter `querystring` does not satisfy its schema",
        ),
        (
            body(whole).into_problem(),
            "The request is invalid",
            422,
            "the request body at `/from` must be at least 1 (and 1 more failure)",
        ),
        (
            query(whole).into_problem(),
            "The request is invalid",
            422,
            "query parameter `querystring` at `/from` must be at least 1 (and 1 more failure)",
        ),
    ];

    for (problem, title, status, detail) in cases {
        assert_eq!(
            serde_json::to_value(problem).expect("a problem serializes"),
            serde_json::json!({
                "type": NAMED,
                "title": title,
                "status": status,
                "detail": detail,
                "errors": [
                    { "pointer": "/from", "detail": "must be at least 1" },
                    { "pointer": "/limit", "detail": "must be at most 100" },
                ],
            })
        );
    }

    // `status()` agrees with the problem, and `statuses()` names it.
    let rejection = query(whole);
    assert_eq!(rejection.status(), StatusCode::UNPROCESSABLE_ENTITY);
    declares(&[rejection.status()], QueryRejection::statuses());
}

/// A first-failure detail names the parameter alone where the failure is at
/// its value's root, and counts every other location that broke a bound.
#[test]
fn a_first_failure_detail_locates_the_first_and_counts_the_rest() {
    use crate::schema::constraints::{ConstraintDetail, ConstraintProblem};

    let problem =
        Some(ConstraintProblem::of_type(NAMED).with_detail(ConstraintDetail::FirstFailure));
    let detail = |rejection: PathRejection| rejection.into_problem().detail;

    assert_eq!(
        detail(PathRejection::Schema {
            name: "id".into(),
            failures: [(String::new(), "must be at least 1".to_owned())].into(),
            problem,
        })
        .as_deref(),
        Some("path parameter `id` must be at least 1")
    );
    assert_eq!(
        detail(PathRejection::Schema {
            name: "ids".into(),
            failures: ["/0", "/1", "/2"]
                .map(|at| (at.to_owned(), "must be at least 1".to_owned()))
                .into(),
            problem,
        })
        .as_deref(),
        Some("path parameter `ids` at `/0` must be at least 1 (and 2 more failures)")
    );
}

/// What an extractor adds for the problems its schemas name: nothing where
/// none is named, and otherwise one branch per distinct type at the status
/// each answers with from that input, under its title, each requiring the
/// `errors` member every such failure sends.
#[test]
fn a_named_constraint_problem_declares_a_branch_of_its_own() {
    use super::Input;
    use crate::schema::{constraints::ConstraintProblem, registry::Registry};

    let registry = &mut Registry::new();
    assert!(
        super::constraint_responses(registry, Input::Parameter, &[], true)
            .responses
            .is_empty()
    );

    let first = ConstraintProblem::of_type("https://errors.example.com/out-of-range");
    let second = ConstraintProblem::of_type(NAMED)
        .titled("The request is invalid")
        .unprocessable();
    let named = [first, second, first];
    let mut declared = |input| {
        serde_json::to_value(super::constraint_responses(registry, input, &named, true))
            .expect("responses serialize")
    };
    let published = |schema: &Value| -> Vec<(Value, Value, Value)> {
        let branches = schema["oneOf"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![schema.clone()]);
        branches
            .iter()
            .map(|branch| {
                (
                    branch["allOf"][1]["properties"]["type"]["const"].clone(),
                    branch["title"].clone(),
                    branch["allOf"][1]["required"].clone(),
                )
            })
            .collect()
    };
    let errors = serde_json::json!(["errors"]);
    let schema = |responses: &Value, status: &str| {
        responses[status]["content"]["application/problem+json"]["schema"].clone()
    };

    // Content: both at 422, the first once.
    let content = declared(Input::Content);
    assert!(content.get("400").is_none(), "{content}");
    assert_eq!(
        published(&schema(&content, "422")),
        [
            (first.type_uri.into(), Value::Null, errors.clone()),
            (
                NAMED.into(),
                "The request is invalid".into(),
                errors.clone()
            ),
        ]
    );

    // A parameter: each at the status it asks for, a lone branch untitled
    // since the description already carries its title.
    let parameter = declared(Input::Parameter);
    assert_eq!(
        published(&schema(&parameter, "400")),
        [(first.type_uri.into(), Value::Null, errors.clone())]
    );
    assert_eq!(
        published(&schema(&parameter, "422")),
        [(NAMED.into(), Value::Null, errors)]
    );
    assert_eq!(
        parameter["422"]["description"], "The request is invalid",
        "{parameter}"
    );
}

/// The `errors` member a schema failure sends is declared under the status it
/// arrives with: required on the body's 422, which only a schema failure
/// answers, and optional on a parameter's 400, which an undecodable value
/// answers without it. The body's 400, a syntax error, declares none.
#[test]
fn a_schema_failures_errors_member_is_declared_where_it_is_sent() {
    use crate::{response::Responses, schema::registry::Registry};

    let errors = serde_json::json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "pointer": { "type": "string", "format": "json-pointer" },
                "detail": { "type": "string" },
            },
            "required": ["pointer", "detail"],
        },
    });
    let declared = |responses: kynos_openapi::Responses, status: &str| {
        let responses = serde_json::to_value(responses).expect("responses serialize");
        responses[status]["content"]["application/problem+json"]["schema"]["allOf"][1].clone()
    };
    let registry = &mut Registry::new();

    let sent = [
        (declared(BodyRejection::responses(registry), "422"), true),
        (declared(QueryRejection::responses(registry), "400"), false),
        (declared(PathRejection::responses(registry), "400"), false),
        (declared(HeaderRejection::responses(registry), "400"), false),
        #[cfg(feature = "cookie")]
        (
            declared(super::CookieRejection::responses(registry), "400"),
            false,
        ),
    ];

    for (branch, required) in sent {
        assert_eq!(branch["properties"]["errors"], errors, "{branch}");
        let listed = branch["required"]
            .as_array()
            .is_some_and(|names| names.contains(&serde_json::json!("errors")));
        assert_eq!(listed, required, "{branch}");
    }

    let syntax = declared(BodyRejection::responses(registry), "400");
    assert_eq!(syntax["properties"].get("errors"), None, "{syntax}");
}

/// A 415 names the media type the client sent, or says it sent none, so a
/// client can tell a wrong `Content-Type` from a missing one.
#[test]
fn an_unsupported_media_type_names_what_was_received_or_its_absence() {
    let document = |received: Option<&str>| {
        serde_json::to_value(
            BodyRejection::UnsupportedMediaType {
                received: received.map(ToOwned::to_owned),
            }
            .into_problem(),
        )
        .expect("a problem serializes")
    };

    assert_eq!(
        document(Some("text/csv")),
        serde_json::json!({
            "type": "about:blank",
            "title": "Unsupported Media Type",
            "status": 415,
            "detail": "unsupported media type: `text/csv`",
        })
    );
    assert_eq!(
        document(None),
        serde_json::json!({
            "type": "about:blank",
            "title": "Unsupported Media Type",
            "status": 415,
            "detail": "unsupported media type: the request declared no `Content-Type`",
        })
    );
}

/// A coding 415 names the coding rather than the media type, so a client can
/// tell the two refusals apart.
#[test]
fn an_undecoded_coding_names_the_coding_received() {
    let document = serde_json::to_value(
        BodyRejection::UnsupportedCoding {
            received: "gzip".to_owned(),
        }
        .into_problem(),
    )
    .expect("a problem serializes");

    assert_eq!(
        document,
        serde_json::json!({
            "type": "about:blank",
            "title": "Unsupported Media Type",
            "status": 415,
            "detail": "the request body's content coding was not decoded: `gzip`; \
                       send the body without a content coding",
        })
    );
}

#[test]
fn negotiation_separates_a_bad_header_from_an_unmatchable_one() {
    let observed = [
        NegotiationRejection::MalformedAccept {
            detail: "expected a media range".into(),
        },
        NegotiationRejection::NotAcceptable,
    ];

    let statuses: Vec<_> = observed.iter().map(NegotiationRejection::status).collect();

    assert_eq!(
        statuses,
        [StatusCode::BAD_REQUEST, StatusCode::NOT_ACCEPTABLE]
    );
    declares(&statuses, NegotiationRejection::statuses());
}

/// The one rejection a range can raise, and the length it names.
///
/// RFC 9110 section 15.5.17 asks a 416 to state the current length of the
/// selected representation, and `Problem::into_response` sets no header — so
/// this is the sibling of `only_authentication_declares_a_challenge`: the
/// second rejection whose response is more than a problem document.
#[test]
fn an_unsatisfiable_range_is_the_only_status_a_range_can_raise() {
    let rejection = RangeRejection::NotSatisfiable {
        complete_length: 47_022,
    };

    assert_eq!(rejection.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    declares(&[rejection.status()], RangeRejection::statuses());
    assert_eq!(
        RangeRejection::statuses(),
        [StatusCode::RANGE_NOT_SATISFIABLE]
    );
}

/// The 416 names the representation's length in `Content-Range`.
#[test]
fn only_an_unsatisfiable_range_declares_a_complete_length() {
    use crate::{http::header, response::IntoResponse};

    let response = RangeRejection::NotSatisfiable {
        complete_length: 47_022,
    }
    .into_response();

    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_RANGE)
            .expect("a 416 states the complete length")
            .to_str()
            .expect("a printable field"),
        // Section 15.5.17's own worked example.
        "bytes */47022"
    );

    // No other rejection sets it: a `Content-Range` has no meaning on a status
    // that does not describe its semantics, which is every other one here.
    for other in [
        PathRejection::Invalid {
            name: "id".into(),
            detail: "not a number".into(),
        }
        .into_response(),
        NegotiationRejection::NotAcceptable.into_response(),
        AuthRejection::forbidden().into_response(),
    ] {
        assert!(!other.headers().contains_key(header::CONTENT_RANGE));
    }
}

/// The 416 it declares carries the field it sends.
///
/// The rejection describes its own header where `AuthRejection` does not,
/// because the shape is fixed: there is one `unsatisfied-range` grammar and no
/// per-operation string for a `Describe` to fill in. That is what lets the 416
/// travel with the return type and be declared only where one can arise.
#[test]
fn the_declared_416_carries_the_field_it_sends() {
    use crate::{response::Responses, schema::registry::Registry};

    let declared = RangeRejection::responses(&mut Registry::default());
    let kynos_openapi::RefOr::Item(response) =
        declared.responses.get("416").expect("the only status")
    else {
        panic!("described as a `$ref`");
    };

    assert_eq!(
        declared.responses.keys().collect::<Vec<_>>(),
        ["416"],
        "a range declares one status and no more"
    );

    let kynos_openapi::RefOr::Item(header) = response
        .headers
        .get("Content-Range")
        .expect("RFC 9110 section 15.5.17 asks a 416 to state the complete length")
    else {
        panic!("the header is described as a `$ref`");
    };
    assert_eq!(header.required, Some(true));

    // The 401 is the contrast: only the scheme knows the challenge, so `Auth`
    // declares that header and the rejection cannot.
    let challenged = AuthRejection::responses(&mut Registry::default());
    let kynos_openapi::RefOr::Item(unauthorized) =
        challenged.responses.get("401").expect("the 401")
    else {
        panic!("described as a `$ref`");
    };
    assert!(unauthorized.headers.is_empty());
}

#[test]
fn authentication_and_authorization_are_different_statuses() {
    let observed = [AuthRejection::unauthenticated(), AuthRejection::forbidden()];
    let statuses: Vec<_> = observed.iter().map(AuthRejection::status).collect();

    assert_eq!(statuses, [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN]);
    declares(&statuses, AuthRejection::statuses());
}

/// The whole point of the split: no parameter extractor may reach a status that
/// belongs to authentication or to the body's framing. Its 422 is a broken
/// bound's alone, where the problem asks for it, so its own `Responses`
/// declares the 400 alone and the extractor naming the problem the 422.
#[test]
fn a_parameter_rejection_declares_nothing_but_a_bad_request() {
    use crate::{response::Responses, schema::registry::Registry};

    for (statuses, responses) in [
        (
            PathRejection::statuses(),
            PathRejection::responses as fn(&mut Registry) -> kynos_openapi::Responses,
        ),
        (QueryRejection::statuses(), QueryRejection::responses),
        (HeaderRejection::statuses(), HeaderRejection::responses),
    ] {
        assert_eq!(
            statuses,
            [StatusCode::BAD_REQUEST, StatusCode::UNPROCESSABLE_ENTITY]
        );
        let declared = responses(&mut Registry::new());
        assert_eq!(declared.responses.keys().collect::<Vec<_>>(), ["400"]);
    }
}

/// What a hand-written extractor failing with an `AuthRejection` declares on a
/// routed operation: both statuses, and on the 401 the members the router's
/// policy sends.
#[test]
fn a_served_authentication_refusal_declares_the_members_the_router_installs() {
    use crate::{response::Responses, schema::registry::Registry};

    let registry = &mut Registry::new();
    let code = serde_json::from_value(serde_json::json!({ "type": "string" })).expect("a schema");
    registry.declare_problem_policy(vec![("code".to_owned(), code, true)], |_, _| None);

    let served = AuthRejection::__served_responses(registry);
    assert_eq!(served.responses.keys().collect::<Vec<_>>(), ["401", "403"]);

    let served = serde_json::to_value(served).expect("responses serialize");
    let unauthorized = &served["401"]["content"]["application/problem+json"]["schema"];
    assert_eq!(
        unauthorized["allOf"][1]["properties"]["code"],
        serde_json::json!({ "type": "string" }),
        "{unauthorized}"
    );
}

/// 401 and 403 exist in exactly one rejection, so an operation acquires them
/// only through an argument that can raise them.
#[test]
fn only_authentication_declares_a_challenge() {
    for declared in [
        PathRejection::statuses(),
        QueryRejection::statuses(),
        HeaderRejection::statuses(),
        BodyRejection::statuses(),
        NegotiationRejection::statuses(),
        RangeRejection::statuses(),
    ] {
        assert!(!declared.contains(&StatusCode::UNAUTHORIZED));
        assert!(!declared.contains(&StatusCode::FORBIDDEN));
    }
}

#[cfg(feature = "cookie")]
#[test]
fn a_cookie_rejection_is_a_bad_request() {
    use super::CookieRejection;

    let rejection = CookieRejection::Invalid {
        name: "session".into(),
        detail: "not base64".into(),
    };

    assert_eq!(rejection.status(), StatusCode::BAD_REQUEST);
    declares(&[rejection.status()], CookieRejection::statuses());
}

/// A 403 an authorizer named carries that type on the wire; an unnamed one is
/// still `about:blank`.
///
/// Which authorization rule refused is the application's to say, and only the
/// application knows it — so the URI is a value the rejection carries rather
/// than something Kynos could name for it.
///
/// The rejection is built in a `const` item on purpose. `forbidden_as` takes a
/// `&'static str` and is a `const fn`, which is what makes a named refusal a
/// constant an application declares once rather than a string it formats per
/// request — the compiler, not prose, is what keeps a caller's identifier out
/// of a URI that names a *class* of refusal. This item stops compiling the day
/// either property is dropped.
#[test]
fn an_authorizer_names_the_problem_type_of_its_own_403() {
    const BANNED: &str = "https://example.test/problems/account-banned";
    const REFUSED: AuthRejection = AuthRejection::forbidden_as(BANNED);

    let named = REFUSED.into_problem();

    assert_eq!(named.type_uri, BANNED);
    // The title stays the canonical reason: RFC 9457 section 3.1.3 makes it a
    // property of the type, and an application wanting its own has `ApiError`.
    assert_eq!(named.title, "Forbidden");
    assert_eq!(named.status, StatusCode::FORBIDDEN);
    assert_eq!(named.detail.as_deref(), Some("access is not permitted"));

    // An unnamed 403 is what a 403 has always been, to the byte.
    let unnamed = AuthRejection::forbidden().into_problem();

    assert_eq!(unnamed.type_uri, "about:blank");
    assert_eq!(unnamed.title, named.title);
    assert_eq!(unnamed.status, named.status);
    assert_eq!(unnamed.detail, named.detail);
}

/// Naming a 403 neither survives into a challenge nor is lost to one.
///
/// `with_challenge` rebuilds the rejection, which is the one place a field
/// added to `Forbidden` would be dropped without a word. The 401 is the
/// contrast: it has no field to carry a type, deliberately — saying which
/// credential check refused tells an attacker something a client cannot act
/// on.
#[test]
fn a_named_403_survives_the_challenge_pass_and_still_sends_none() {
    use crate::{http::header, response::IntoResponse};

    const BANNED: &str = "https://example.test/problems/account-banned";
    const CHALLENGE: &str = "Bearer realm=\"api\"";

    let challenged = AuthRejection::forbidden_as(BANNED).with_challenge(Some(CHALLENGE));

    assert_eq!(challenged.challenge(), None);
    assert_eq!(challenged.into_problem().type_uri, BANNED);

    let response = AuthRejection::forbidden_as(BANNED)
        .with_challenge(Some(CHALLENGE))
        .into_response();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(!response.headers().contains_key(header::WWW_AUTHENTICATE));

    let unauthenticated = AuthRejection::unauthenticated()
        .with_challenge(Some(CHALLENGE))
        .into_problem();

    assert_eq!(unauthenticated.type_uri, "about:blank");
}

/// A guard's challenges are written by status: the 401's on a 401, the scope
/// refusal's on a 403 with the named type kept, and neither anywhere else.
/// Each replaces whatever the error sent, so a 403 owing none sends none.
#[test]
fn a_guard_writes_the_challenge_its_status_owes() {
    use std::time::Duration;

    use crate::{
        error::rejection::GuardRejection,
        http::{HeaderValue, Response, body::Body, header},
        response::IntoResponse,
    };

    const BANNED: &str = "https://example.test/problems/account-banned";
    const INSUFFICIENT: &str = "Bearer error=\"insufficient_scope\"";

    /// An error that appends two challenges to its 401.
    struct TwoChallenges;

    impl IntoResponse for TwoChallenges {
        fn into_response(self) -> Response {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::UNAUTHORIZED;
            let headers = response.headers_mut();
            headers.append(header::WWW_AUTHENTICATE, HeaderValue::from_static("Basic"));
            headers.append(header::WWW_AUTHENTICATE, HeaderValue::from_static("Digest"));
            response
        }
    }

    let sent = |rejection: GuardRejection| {
        let response = rejection.into_response();
        let challenge = response
            .headers()
            .get(header::WWW_AUTHENTICATE)
            .map(|value| value.to_str().expect("a visible challenge").to_owned());
        (response.status(), challenge)
    };
    let owing = |error: AuthRejection| {
        GuardRejection::new(error)
            .with_challenge(Some("Bearer"))
            .with_scope_challenge(Some(INSUFFICIENT))
    };

    assert_eq!(
        sent(owing(AuthRejection::unauthenticated())),
        (StatusCode::UNAUTHORIZED, Some("Bearer".to_owned()))
    );
    assert_eq!(
        sent(owing(AuthRejection::forbidden_as(BANNED))),
        (StatusCode::FORBIDDEN, Some(INSUFFICIENT.to_owned()))
    );
    assert_eq!(
        owing(AuthRejection::forbidden_as(BANNED))
            .into_inner()
            .into_problem()
            .type_uri,
        BANNED
    );

    // An outage asks nothing of the credential, and keeps its `Retry-After`.
    let down = owing(
        AuthRejection::Unavailable { retry_after: None }.with_retry_after(Duration::from_secs(5)),
    )
    .into_response();
    assert_eq!(down.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(!down.headers().contains_key(header::WWW_AUTHENTICATE));
    assert_eq!(down.headers()[header::RETRY_AFTER], "5");

    // Replaced, not kept: a 403 a credential was declined with sends none,
    // even where the error set one, and a 401 sends the guard's.
    let declined = GuardRejection::new(AuthRejection::Forbidden {
        type_uri: None,
        challenge: Some(INSUFFICIENT),
    });
    assert_eq!(sent(declined), (StatusCode::FORBIDDEN, None));
    let replaced =
        GuardRejection::new(AuthRejection::unauthenticated().with_challenge(Some("Basic")))
            .with_challenge(Some("Bearer"));
    assert_eq!(
        sent(replaced),
        (StatusCode::UNAUTHORIZED, Some("Bearer".to_owned()))
    );

    // Every value the error appended is replaced, not only the first.
    let response = GuardRejection::new(TwoChallenges)
        .with_challenge(Some("Bearer"))
        .into_response();
    let challenges: Vec<_> = response
        .headers()
        .get_all(header::WWW_AUTHENTICATE)
        .iter()
        .collect();
    assert_eq!(challenges, [HeaderValue::from_static("Bearer")]);
}

/// The challenge a rejection carries is readable before it is sent: a 401's as
/// it was set, and a 403's as the scope refusal set it.
#[test]
fn a_rejection_says_which_challenge_it_carries() {
    const CHALLENGE: &str = "Bearer error=\"insufficient_scope\"";

    let unauthenticated = AuthRejection::unauthenticated();
    assert_eq!(unauthenticated.challenge(), None);
    assert_eq!(
        unauthenticated.with_challenge(Some("Basic")).challenge(),
        Some("Basic")
    );

    let refused = AuthRejection::Forbidden {
        type_uri: None,
        challenge: Some(CHALLENGE),
    };
    assert_eq!(refused.challenge(), Some(CHALLENGE));
}

/// A guard's refusal reads as the error it refused with, and declares what that
/// error does: described alone, and served with the members the router installs.
#[test]
fn a_guards_refusal_speaks_and_declares_as_its_error() {
    use crate::{
        error::rejection::GuardRejection, response::Responses, schema::registry::Registry,
    };

    assert_eq!(
        GuardRejection::new(AuthRejection::unauthenticated()).to_string(),
        "authentication is required"
    );

    let registry = &mut Registry::new();
    let code = serde_json::from_value(serde_json::json!({ "type": "string" })).expect("a schema");
    registry.declare_problem_policy(vec![("code".to_owned(), code, true)], |_, _| None);

    let described = <GuardRejection>::responses(registry);
    assert_eq!(described, AuthRejection::responses(registry));
    let served = <GuardRejection>::__served_responses(registry);
    assert_eq!(served, AuthRejection::__served_responses(registry));
    // The policy's member is on the served form alone.
    assert_ne!(described, served);
}

/// An unreachable store's 503 is the `about:blank` problem with the reason
/// phrase as its title, and no challenge reaches it: an outage asks nothing of
/// the credential.
#[test]
fn an_unavailable_store_is_a_503_no_challenge_reaches() {
    use crate::{http::header, response::IntoResponse};

    let down = AuthRejection::Unavailable { retry_after: None }.with_challenge(Some("Bearer"));
    assert_eq!(down.challenge(), None);
    assert_eq!(down.retry_after(), None);

    let problem = AuthRejection::Unavailable { retry_after: None }.into_problem();
    assert_eq!(problem.type_uri, "about:blank");
    assert_eq!(problem.title, "Service Unavailable");

    let response = down.into_response();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(!response.headers().contains_key(header::WWW_AUTHENTICATE));
    assert!(!response.headers().contains_key(header::RETRY_AFTER));
}

/// `Retry-After` is set on a 503 alone, in whole seconds rounded up (RFC 9110
/// section 10.2.3's delay-seconds), so a sub-second wait is never sent as `0`.
#[test]
fn a_retry_after_reaches_a_503_alone_rounded_up() {
    use std::time::Duration;

    use crate::{http::header, response::IntoResponse};

    let response = AuthRejection::Unavailable { retry_after: None }
        .with_retry_after(Duration::from_millis(200))
        .into_response();
    assert_eq!(response.headers()[header::RETRY_AFTER], "1");

    let exact =
        AuthRejection::Unavailable { retry_after: None }.with_retry_after(Duration::from_secs(30));
    assert_eq!(exact.retry_after(), Some(Duration::from_secs(30)));
    assert_eq!(exact.into_response().headers()[header::RETRY_AFTER], "30");

    for other in [AuthRejection::unauthenticated(), AuthRejection::forbidden()] {
        let other = other.with_retry_after(Duration::from_secs(30));
        assert_eq!(other.retry_after(), None);
        assert!(
            !other
                .into_response()
                .headers()
                .contains_key(header::RETRY_AFTER)
        );
    }
}

/// The 503 is declared only where a guard says its scheme may send one, with
/// the `Retry-After` it may carry, and never by the rejection type alone: the
/// type cannot know its scheme, and declaring it there would put a 503 on
/// every guarded operation.
#[test]
fn the_503_is_declared_only_where_asked_for() {
    use crate::{response::Responses, schema::registry::Registry};

    let mut registry = Registry::default();
    let asked = serde_json::to_value(super::auth_responses(&mut registry, None, true, true, true))
        .expect("a set of responses serializes");
    let declared = &asked["503"];
    assert_eq!(
        declared["content"]["application/problem+json"]["schema"]["allOf"][1]["properties"]["type"]
            ["const"],
        serde_json::json!("about:blank"),
        "{asked}"
    );
    assert!(declared["headers"]["Retry-After"].is_object(), "{asked}");
    assert_ne!(
        declared["headers"]["Retry-After"]["required"],
        serde_json::json!(true),
        "a 503 need not say when to retry"
    );

    let unasked = super::auth_responses(&mut registry, None, true, false, true);
    assert!(!unasked.responses.contains_key("503"));
    assert!(
        !AuthRejection::responses(&mut registry)
            .responses
            .contains_key("503")
    );
}

/// The 403 is left out only where a guard says none of its schemes forbids,
/// whatever type a scope set names, and the rejection type alone keeps it: it
/// knows no scheme, and a hand-written extractor erroring with it may forbid.
#[test]
fn the_403_is_left_out_only_where_no_scheme_forbids() {
    use crate::{response::Responses, schema::registry::Registry};

    let mut registry = Registry::default();
    let unforbidding = super::auth_responses(
        &mut registry,
        Some("https://errors.example.com/no-scope"),
        false,
        false,
        true,
    );
    assert!(!unforbidding.responses.contains_key("403"));
    assert!(unforbidding.responses.contains_key("401"));

    assert!(
        super::auth_responses(&mut registry, None, true, false, true)
            .responses
            .contains_key("403")
    );
    assert!(
        AuthRejection::responses(&mut registry)
            .responses
            .contains_key("403")
    );
}

// --- The closed set --------------------------------------------------------

/// Every rejection type, counted against the ones this file exercises.
///
/// The cases above witness a set someone chose, and nothing tied that set to
/// the rejections the module declares. A rejection added without a case is one
/// whose status nothing checks against what it declares — which is the failure
/// `declares` exists to catch, silently unrun.
///
/// Under `cookie`, because `CookieRejection` is gated there and the full set
/// only exists in that build.
///
/// It counts the `pub enum`s, which is what a *failure* is here: a variant, a
/// status and a sentence. `GuardRejection<E>` is a struct wrapping one of
/// them and declares no variant, no status and no sentence of its own, so it
/// has nothing this sweep or the ledger below could hold it to — what it adds
/// is a challenge, and `a_guard_writes_the_challenge_its_status_owes` is where
/// that is held.
#[cfg(feature = "cookie")]
#[test]
fn every_rejection_a_caller_can_receive_has_a_case() {
    const SOURCE: &str = include_str!("../rejection.rs");

    /// Every rejection witnessed above, transcribed in declaration order.
    const WITNESSED: [&str; 9] = [
        "PathRejection",
        "QueryRejection",
        "HeaderRejection",
        "CookieRejection",
        "BodyRejection",
        "NegotiationRejection",
        "RangeRejection",
        "ConnectInfoRejection",
        "AuthRejection",
    ];

    // Indented too, since `parameter_rejection!` declares its four inside an
    // invocation; its own `$name` placeholder is not a rejection.
    let declared: Vec<&str> = SOURCE
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("pub enum "))
        .filter_map(|rest| rest.strip_suffix(" {"))
        .filter(|name| !name.starts_with('$'))
        .collect();

    assert_eq!(
        declared, WITNESSED,
        "a rejection was added or renamed without a case here"
    );
}

/// One variant of one rejection: its name, the status the ledger expects of
/// it, the status it produces, the set its own type declares, and the sentence
/// it renders.
struct Row {
    name: &'static str,
    expected: StatusCode,
    produced: StatusCode,
    declared: &'static [StatusCode],
    sentence: String,
}

impl Row {
    fn new(
        name: &'static str,
        expected: StatusCode,
        (produced, declared): (StatusCode, &'static [StatusCode]),
        rejection: &impl std::fmt::Display,
    ) -> Self {
        Self {
            name,
            expected,
            produced,
            declared,
            sentence: rejection.to_string(),
        }
    }
}

// One witness per rejection type, each naming its variants in an exhaustive
// match, so a variant added to any of the eight stops this file compiling until
// it is given a row — the idiom `error/tests.rs` uses for `Error`, applied to
// the types a *caller* meets rather than the one a builder does.
// `CookieRejection`'s is under `cookie`, because the type exists only there.

fn path(expected: StatusCode, rejection: &PathRejection) -> Row {
    let name = match rejection {
        PathRejection::Invalid { .. } => "PathRejection::Invalid",
        PathRejection::Schema { .. } => "PathRejection::Schema",
    };
    let statuses = (rejection.status(), PathRejection::statuses());
    Row::new(name, expected, statuses, rejection)
}

fn query(expected: StatusCode, rejection: &QueryRejection) -> Row {
    let name = match rejection {
        QueryRejection::Invalid { .. } => "QueryRejection::Invalid",
        QueryRejection::Schema { .. } => "QueryRejection::Schema",
    };
    let statuses = (rejection.status(), QueryRejection::statuses());
    Row::new(name, expected, statuses, rejection)
}

fn header(expected: StatusCode, rejection: &HeaderRejection) -> Row {
    let name = match rejection {
        HeaderRejection::Invalid { .. } => "HeaderRejection::Invalid",
        HeaderRejection::Schema { .. } => "HeaderRejection::Schema",
    };
    let statuses = (rejection.status(), HeaderRejection::statuses());
    Row::new(name, expected, statuses, rejection)
}

#[cfg(feature = "cookie")]
fn cookie(expected: StatusCode, rejection: &super::CookieRejection) -> Row {
    use super::CookieRejection;

    let name = match rejection {
        CookieRejection::Invalid { .. } => "CookieRejection::Invalid",
        CookieRejection::Schema { .. } => "CookieRejection::Schema",
    };
    let statuses = (rejection.status(), CookieRejection::statuses());
    Row::new(name, expected, statuses, rejection)
}

fn body(expected: StatusCode, rejection: &BodyRejection) -> Row {
    let name = match rejection {
        BodyRejection::Syntax { .. } => "BodyRejection::Syntax",
        BodyRejection::Schema { .. } => "BodyRejection::Schema",
        BodyRejection::UnsupportedMediaType { .. } => "BodyRejection::UnsupportedMediaType",
        BodyRejection::UnsupportedCoding { .. } => "BodyRejection::UnsupportedCoding",
        BodyRejection::TooLarge { .. } => "BodyRejection::TooLarge",
        #[cfg(feature = "server")]
        BodyRejection::Stalled { .. } => "BodyRejection::Stalled",
    };
    let statuses = (rejection.status(), BodyRejection::statuses());
    Row::new(name, expected, statuses, rejection)
}

fn negotiation(expected: StatusCode, rejection: &NegotiationRejection) -> Row {
    let name = match rejection {
        NegotiationRejection::MalformedAccept { .. } => "NegotiationRejection::MalformedAccept",
        NegotiationRejection::NotAcceptable => "NegotiationRejection::NotAcceptable",
    };
    let statuses = (rejection.status(), NegotiationRejection::statuses());
    Row::new(name, expected, statuses, rejection)
}

fn range(expected: StatusCode, rejection: RangeRejection) -> Row {
    let name = match rejection {
        RangeRejection::NotSatisfiable { .. } => "RangeRejection::NotSatisfiable",
    };
    let statuses = (rejection.status(), RangeRejection::statuses());
    Row::new(name, expected, statuses, &rejection)
}

fn connect_info(expected: StatusCode, rejection: ConnectInfoRejection) -> Row {
    let name = match rejection {
        ConnectInfoRejection::NotIp => "ConnectInfoRejection::NotIp",
    };
    let statuses = (rejection.status(), ConnectInfoRejection::statuses());
    Row::new(name, expected, statuses, &rejection)
}

fn auth(expected: StatusCode, rejection: &AuthRejection) -> Row {
    let name = match rejection {
        AuthRejection::Unauthenticated { .. } => "AuthRejection::Unauthenticated",
        AuthRejection::Forbidden { .. } => "AuthRejection::Forbidden",
        AuthRejection::Unavailable { .. } => "AuthRejection::Unavailable",
    };
    let statuses = (rejection.status(), AuthRejection::statuses());
    Row::new(name, expected, statuses, rejection)
}

/// Every variant of every rejection, each with the exact status it must
/// produce.
fn ledger() -> Vec<Row> {
    let mut rows = parameter_ledger();
    rows.extend(unprocessable_ledger());
    rows.extend(content_ledger());
    rows
}

/// Each parameter location's `Schema` again, under a problem asking for 422.
fn unprocessable_ledger() -> Vec<Row> {
    let problem =
        Some(crate::schema::constraints::ConstraintProblem::of_type(NAMED).unprocessable());
    let failures = || [(String::new(), "must be at least 1".to_owned())].into();

    [
        path(
            StatusCode::UNPROCESSABLE_ENTITY,
            &PathRejection::Schema {
                name: "id".to_owned(),
                failures: failures(),
                problem,
            },
        ),
        query(
            StatusCode::UNPROCESSABLE_ENTITY,
            &QueryRejection::Schema {
                name: "limit".to_owned(),
                failures: failures(),
                problem,
            },
        ),
        header(
            StatusCode::UNPROCESSABLE_ENTITY,
            &HeaderRejection::Schema {
                name: "x-page".to_owned(),
                failures: failures(),
                problem,
            },
        ),
        #[cfg(feature = "cookie")]
        cookie(
            StatusCode::UNPROCESSABLE_ENTITY,
            &super::CookieRejection::Schema {
                name: "page".to_owned(),
                failures: failures(),
                problem,
            },
        ),
    ]
    .into()
}

/// The rows of the four parameter locations' rejections.
fn parameter_ledger() -> Vec<Row> {
    let text = |detail: &str| detail.to_owned();

    [
        path(
            StatusCode::BAD_REQUEST,
            &PathRejection::Invalid {
                name: text("id"),
                detail: text("not a number"),
            },
        ),
        path(
            StatusCode::BAD_REQUEST,
            &PathRejection::Schema {
                name: text("id"),
                failures: [(String::new(), text("must be at least 1"))]
                    .into_iter()
                    .collect(),
                problem: None,
            },
        ),
        query(
            StatusCode::BAD_REQUEST,
            &QueryRejection::Invalid {
                name: text("limit"),
                detail: text("not a number"),
            },
        ),
        query(
            StatusCode::BAD_REQUEST,
            &QueryRejection::Schema {
                name: text("querystring"),
                failures: [(text("/limit"), text("must be at most 100"))]
                    .into_iter()
                    .collect(),
                problem: None,
            },
        ),
        header(
            StatusCode::BAD_REQUEST,
            &HeaderRejection::Invalid {
                name: text("if-none-match"),
                detail: text("not an entity tag"),
            },
        ),
        header(
            StatusCode::BAD_REQUEST,
            &HeaderRejection::Schema {
                name: text("x-request-id"),
                failures: [(String::new(), text("must be at most 64 characters long"))]
                    .into_iter()
                    .collect(),
                problem: None,
            },
        ),
        #[cfg(feature = "cookie")]
        cookie(
            StatusCode::BAD_REQUEST,
            &super::CookieRejection::Invalid {
                name: text("session"),
                detail: text("not base64"),
            },
        ),
        #[cfg(feature = "cookie")]
        cookie(
            StatusCode::BAD_REQUEST,
            &super::CookieRejection::Schema {
                name: text("session"),
                failures: [(String::new(), text("must be at least 16 characters long"))]
                    .into_iter()
                    .collect(),
                problem: None,
            },
        ),
    ]
    .into()
}

/// The rows of every other rejection.
fn content_ledger() -> Vec<Row> {
    let text = |detail: &str| detail.to_owned();

    [
        body(
            StatusCode::BAD_REQUEST,
            &BodyRejection::Syntax {
                detail: text("unexpected end of input"),
            },
        ),
        body(
            StatusCode::UNPROCESSABLE_ENTITY,
            &BodyRejection::Schema {
                failures: [(text("/name"), text("expected a string"))]
                    .into_iter()
                    .collect(),
                problem: None,
            },
        ),
        body(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            &BodyRejection::UnsupportedMediaType {
                received: Some(text("text/plain")),
            },
        ),
        body(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            &BodyRejection::UnsupportedCoding {
                received: text("gzip"),
            },
        ),
        body(
            StatusCode::PAYLOAD_TOO_LARGE,
            &BodyRejection::TooLarge { limit: 1_024 },
        ),
        #[cfg(feature = "server")]
        body(
            StatusCode::REQUEST_TIMEOUT,
            &BodyRejection::Stalled {
                after: std::time::Duration::from_secs(30),
            },
        ),
        negotiation(
            StatusCode::BAD_REQUEST,
            &NegotiationRejection::MalformedAccept {
                detail: text("a bare comma"),
            },
        ),
        negotiation(
            StatusCode::NOT_ACCEPTABLE,
            &NegotiationRejection::NotAcceptable,
        ),
        range(
            StatusCode::RANGE_NOT_SATISFIABLE,
            RangeRejection::NotSatisfiable {
                complete_length: 1234,
            },
        ),
        connect_info(
            StatusCode::INTERNAL_SERVER_ERROR,
            ConnectInfoRejection::NotIp,
        ),
        auth(StatusCode::UNAUTHORIZED, &AuthRejection::unauthenticated()),
        auth(StatusCode::FORBIDDEN, &AuthRejection::forbidden()),
        auth(
            StatusCode::SERVICE_UNAVAILABLE,
            &AuthRejection::Unavailable { retry_after: None },
        ),
    ]
    .into()
}

/// Every variant produces exactly the status the ledger expects of it, and its
/// own type declares that status.
///
/// The exhaustive matches above catch a variant added without a *name*; they
/// cannot catch one added without a constructed value, because a match arm
/// nothing reaches still compiles. So the list is transcribed and counted, and
/// each row is checked against its expected status and the set its type
/// advertises.
#[test]
fn every_variant_produces_a_status_its_type_declares() {
    let witnessed = [
        "PathRejection::Invalid",
        "PathRejection::Schema",
        "QueryRejection::Invalid",
        "QueryRejection::Schema",
        "HeaderRejection::Invalid",
        "HeaderRejection::Schema",
        #[cfg(feature = "cookie")]
        "CookieRejection::Invalid",
        #[cfg(feature = "cookie")]
        "CookieRejection::Schema",
        // Again, under a problem asking for 422.
        "PathRejection::Schema",
        "QueryRejection::Schema",
        "HeaderRejection::Schema",
        #[cfg(feature = "cookie")]
        "CookieRejection::Schema",
        "BodyRejection::Syntax",
        "BodyRejection::Schema",
        "BodyRejection::UnsupportedMediaType",
        "BodyRejection::UnsupportedCoding",
        "BodyRejection::TooLarge",
        #[cfg(feature = "server")]
        "BodyRejection::Stalled",
        "NegotiationRejection::MalformedAccept",
        "NegotiationRejection::NotAcceptable",
        "RangeRejection::NotSatisfiable",
        "ConnectInfoRejection::NotIp",
        "AuthRejection::Unauthenticated",
        "AuthRejection::Forbidden",
        "AuthRejection::Unavailable",
    ];

    let rows = ledger();
    let named: Vec<&str> = rows.iter().map(|row| row.name).collect();

    assert_eq!(named, witnessed, "a variant was added or renamed");

    // Declared ⊆ produced as well: a status a type declares and no variant
    // produces is a response every operation using it promises and never
    // sends, which the per-row containment below cannot see.
    let mut by_type = std::collections::BTreeMap::<&str, (Vec<StatusCode>, &[StatusCode])>::new();
    for row in &rows {
        let type_name = row.name.split("::").next().expect("a qualified name");
        by_type
            .entry(type_name)
            .or_insert((Vec::new(), row.declared))
            .0
            .push(row.produced);
    }
    for (type_name, (mut produced, declared)) in by_type {
        produced.sort();
        produced.dedup();
        let mut declared = declared.to_vec();
        declared.sort();
        assert_eq!(
            produced, declared,
            "{type_name}'s variants produce one set and its type declares another"
        );
    }

    for Row {
        name,
        expected,
        produced,
        declared,
        ..
    } in rows
    {
        assert_eq!(produced, expected, "{name} produces the wrong status");
        assert!(
            declared.contains(&produced),
            "{name} produces {produced} and its type declares {declared:?}"
        );
    }
}

/// Every variant renders a sentence rather than a debug dump, which is what a
/// caller reporting one prints: no struct syntax, and lowercase with no
/// trailing period, as a Rust error message is written.
#[test]
fn every_variant_renders_a_sentence() {
    for Row { name, sentence, .. } in ledger() {
        assert!(!sentence.is_empty(), "{name} renders nothing");
        assert!(
            !sentence.contains('{'),
            "{name}'s `{sentence}` reads like a debug dump rather than a sentence"
        );
        assert!(
            !sentence.starts_with(char::is_uppercase) && !sentence.ends_with('.'),
            "{name}'s `{sentence}` is not a lowercase, unpunctuated error message"
        );
    }
}

/// The type URI each status a rejection declares narrows `type` to, or `None`
/// where it narrows nothing and refers to the shared component alone.
///
/// Keyed by status and driven from `statuses()`, so a status added to a
/// rejection is described here rather than silently skipped. `elsewhere` are
/// the statuses only the extractor naming a problem declares, and asserts
/// absent.
fn declared_types<T>(elsewhere: &[StatusCode]) -> std::collections::BTreeMap<u16, Option<String>>
where
    T: IntoProblem + crate::response::Responses,
{
    let mut registry = crate::schema::registry::Registry::new();
    let responses =
        serde_json::to_value(T::responses(&mut registry)).expect("a set of responses serializes");

    for status in elsewhere {
        assert!(
            responses.get(status.as_u16().to_string()).is_none(),
            "{status} is the extractor's to declare: {responses}"
        );
    }

    T::statuses()
        .iter()
        .filter(|status| !elsewhere.contains(status))
        .map(|status| {
            let schema = &responses[status.as_u16().to_string()]["content"]
                ["application/problem+json"]["schema"];

            (
                status.as_u16(),
                schema["allOf"][1]["properties"]["type"]["const"]
                    .as_str()
                    .map(ToOwned::to_owned),
            )
        })
        .collect()
}

/// Every rejection publishes `about:blank`, so every status it declares says
/// so.
///
/// A response referring to the shared `Problem` component alone would be
/// weaker prose and worse than that on a status a handler's error type also
/// names: a bare `$ref` inside a `oneOf` matches every problem document, so it
/// cannot be one branch of a choice and wins the whole entry instead. Asserted
/// over every rejection rather than one, because the property is
/// `Problem::new`'s and each type reaches it separately.
#[test]
fn every_rejection_declares_the_type_its_problems_carry() {
    // A parameter's 422 is sent only under a problem its type names, which
    // `constraint_responses` declares for the extractor.
    let named = &[StatusCode::UNPROCESSABLE_ENTITY];
    let declared = [
        ("PathRejection", declared_types::<PathRejection>(named)),
        ("QueryRejection", declared_types::<QueryRejection>(named)),
        ("HeaderRejection", declared_types::<HeaderRejection>(named)),
        // The stall's 408 is the router's to declare, checked below.
        (
            "BodyRejection",
            declared_types::<BodyRejection>(&[
                #[cfg(feature = "server")]
                StatusCode::REQUEST_TIMEOUT,
            ]),
        ),
        (
            "NegotiationRejection",
            declared_types::<NegotiationRejection>(&[]),
        ),
        ("RangeRejection", declared_types::<RangeRejection>(&[])),
        (
            "ConnectInfoRejection",
            declared_types::<ConnectInfoRejection>(&[]),
        ),
        #[cfg(feature = "cookie")]
        (
            "CookieRejection",
            declared_types::<super::CookieRejection>(named),
        ),
    ];

    for (rejection, statuses) in declared {
        assert!(!statuses.is_empty(), "{rejection} declares no status");

        for (status, published) in statuses {
            assert_eq!(
                published.as_deref(),
                Some("about:blank"),
                "{rejection}'s {status} does not declare the type it sends"
            );
        }
    }

    #[cfg(feature = "server")]
    {
        let mut registry = crate::schema::registry::Registry::new();
        let stalled = serde_json::to_value(BodyRejection::stalled_responses(&mut registry))
            .expect("a set of responses serializes");
        assert_eq!(
            stalled["408"]["content"]["application/problem+json"]["schema"]["allOf"][1]["properties"]
                ["type"]["const"],
            "about:blank",
            "the stall's 408 does not declare the type it sends: {stalled}"
        );
    }
}

/// The exception, and the reason it is one.
///
/// `AuthRejection::forbidden_as` lets an authorizer put its own URI on a 403,
/// and that value arrives at run time while a description is built from types.
/// A 403 narrowed to `about:blank` would be a claim a named refusal breaks, so
/// it stays the shared component, which admits both. The 401 beside it has no
/// such field and narrows like the rest.
///
/// This is the rejection *type* speaking for itself, which is all it can do: it
/// carries no scope set, so it has no URI to name. A guard demanding a scope
/// set is the one that does, and it narrows, below.
#[test]
fn the_403_an_authorizer_may_name_is_the_one_status_left_wide() {
    let declared = declared_types::<AuthRejection>(&[]);

    assert_eq!(
        declared[&StatusCode::UNAUTHORIZED.as_u16()].as_deref(),
        Some("about:blank")
    );
    assert_eq!(declared[&StatusCode::FORBIDDEN.as_u16()], None);

    // Wide rather than absent, which the assertion above cannot tell apart: the
    // 403 is declared, and what it declares is the component every problem
    // document satisfies.
    let mut registry = crate::schema::registry::Registry::new();
    let responses = serde_json::to_value(<AuthRejection as crate::response::Responses>::responses(
        &mut registry,
    ))
    .expect("a set of responses serializes");

    assert_eq!(
        responses["403"]["content"]["application/problem+json"]["schema"]["$ref"],
        serde_json::json!("#/components/schemas/Problem")
    );
}

/// And the scope set that closes it, at the one seam a type can reach.
///
/// A guard demanding scope set `R` declares the same two failures read against
/// `R`, so the 403 a scope set named narrows to a choice between that URI and
/// `about:blank` while the 401 beside it is untouched. Asserted here rather
/// than only over an emitted document because this is the contributor that
/// *decides* the status: one returning the wide entry wins the union outright,
/// so a regression here would silently un-narrow every scoped operation while
/// every document still validated.
#[test]
fn a_scope_set_that_names_its_refusal_narrows_the_403_to_a_choice() {
    /// Names one.
    struct Named;

    // The scopes themselves are not what a rejection describes.
    impl crate::security::auth::Scopes for Named {
        type Scope = crate::security::Unscoped;
        const REQUIRED: &'static [Self::Scope] = &[];
        const FORBIDDEN_TYPE: Option<&'static str> = Some("https://errors.example.com/no-scope");
    }

    /// Names none, which is every scope set written before the const existed.
    struct Unnamed;

    impl crate::security::auth::Scopes for Unnamed {
        type Scope = crate::security::Unscoped;
        const REQUIRED: &'static [Self::Scope] = &[];
    }

    use crate::security::auth::Scopes;

    let mut registry = crate::schema::registry::Registry::new();
    let named = serde_json::to_value(super::auth_responses(
        &mut registry,
        Named::FORBIDDEN_TYPE,
        true,
        false,
        false,
    ))
    .expect("a set of responses serializes");

    let published: Vec<&str> =
        named["403"]["content"]["application/problem+json"]["schema"]["oneOf"]
            .as_array()
            .expect("a choice of two")
            .iter()
            .map(|branch| {
                branch["allOf"][1]["properties"]["type"]["const"]
                    .as_str()
                    .expect("a branch constrains `type` to a const")
            })
            .collect();

    assert_eq!(
        published,
        ["about:blank", "https://errors.example.com/no-scope"],
        "{named}"
    );

    // The 401 is not touched by any of this: `unauthenticated` has no URI field
    // and is not getting one.
    assert_eq!(
        named["401"]["content"]["application/problem+json"]["schema"]["allOf"][1]["properties"]["type"]
            ["const"],
        serde_json::json!("about:blank")
    );

    // Naming none declares what `AuthRejection` declares, which is what every
    // guard declared before a scope set could name anything.
    let unnamed = serde_json::to_value(super::auth_responses(
        &mut registry,
        Unnamed::FORBIDDEN_TYPE,
        true,
        false,
        false,
    ))
    .expect("a set of responses serializes");

    assert_eq!(
        unnamed["403"]["content"]["application/problem+json"]["schema"]["$ref"],
        serde_json::json!("#/components/schemas/Problem")
    );
}
