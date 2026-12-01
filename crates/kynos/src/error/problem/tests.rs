//! What one status declares.
//!
//! The shapes a declared status takes -- the `allOf` and the `oneOf` -- are
//! asserted through the derive in `crates/kynos/tests/derives.rs`, which is
//! where a reader meets them. What is left here is what no declaration reaches
//! as readably: two failures publishing one type, the constants they union
//! and the unions that stay an `anyOf`, two sharing one summary, a status
//! whose failures gave no summary at all, which titles a status whose
//! description the declaration wrote keeps, which untitled lone branch is
//! titled before a written description replaces its own, the title failures
//! sharing one URI give their lone branch either way, and a status with no
//! failure answering it -- which no caller can emit and this refuses.
//!
//! One case is about the wire rather than a declaration: an extension keyed
//! like a registered member, which the hand-written `Serialize` drops. Another
//! sets a refusal's declaration beside what it sends: a `ProblemType` naming
//! `about:blank` under a policy that names the refusal's identity.

use serde_json::Value;

use crate::error::problem::{
    Branch, Member, constant, narrowed_response, title_lone_branch, written_response,
};

/// The `Problem` component, as `Registry::resolve` hands it over.
fn component() -> kynos_openapi::Schema {
    kynos_openapi::Schema::component("Problem")
}

/// The schema one status declares, as JSON, for failures sending no members.
fn declared(status: u16, branches: &[(Option<&'static str>, Option<&'static str>)]) -> Value {
    let branches: Vec<Branch<'_>> = branches
        .iter()
        .map(|(uri, summary)| (*uri, *summary, &[][..]))
        .collect();
    declared_with(status, &branches)
}

/// The schema one status declares, as JSON.
fn declared_with(status: u16, branches: &[Branch<'_>]) -> Value {
    let response = narrowed_response(&component(), status, branches);
    serde_json::to_value(response).expect("a response serializes")
}

/// The schema a status declares under the description `described`, as JSON.
fn written(described: &str, branches: &[Branch<'_>]) -> Value {
    let response = written_response(&component(), 403, Some(described), branches);
    serde_json::to_value(response).expect("a response serializes")
}

/// A schema of one JSON type.
fn typed(ty: &str) -> kynos_openapi::Schema {
    serde_json::from_value(serde_json::json!({ "type": ty })).expect("a schema")
}

/// Two failures publishing one URI describe, on their one branch, every member
/// either sends: one they type differently by either type, one they type alike
/// once, and one only some of them send as optional. A member named like a registered one is never
/// sent, so it is not declared either.
#[test]
fn one_branch_declares_every_member_its_failures_send() {
    let invalid: [Member<'_>; 3] = [
        ("code", typed("string"), true),
        ("errors", typed("array"), true),
        ("detail", typed("integer"), true),
    ];
    let empty: [Member<'_>; 3] = [
        ("code", typed("integer"), true),
        ("errors", typed("array"), false),
        ("hint", typed("string"), true),
    ];
    let response = declared_with(
        422,
        &[
            (Some("https://errors.example.com/invalid"), None, &invalid),
            (Some("https://errors.example.com/invalid"), None, &empty),
        ],
    );
    let narrowing = &response["content"]["application/problem+json"]["schema"]["allOf"][1];

    assert_eq!(
        narrowing["properties"],
        serde_json::json!({
            "type": { "type": "string", "const": "https://errors.example.com/invalid" },
            "code": { "anyOf": [{ "type": "string" }, { "type": "integer" }] },
            "errors": { "type": "array" },
            "hint": { "type": "string" },
        }),
        "{narrowing}"
    );
    assert_eq!(
        narrowing["required"],
        serde_json::json!(["code"]),
        "{narrowing}"
    );
}

/// The members of one URI's branch, from failures each sending `members`.
fn members_of(members: &[&[Member<'_>]]) -> Value {
    let branches: Vec<Branch<'_>> = members
        .iter()
        .map(|members| (Some("https://errors.example.com/upload"), None, *members))
        .collect();
    declared_with(404, &branches)["content"]["application/problem+json"]["schema"]["allOf"][1]
        ["properties"]
        .clone()
}

/// Failures publishing one URI, each sending its own constant under one name,
/// declare the set of those values as one `enum`, written in declaration order
/// and once each, the type they share kept: what a client switches on. One
/// value all of them send stays a `const`.
#[test]
fn constants_one_type_publishes_are_unioned_into_an_enum() {
    let missing = [("code", constant(serde_json::json!("upload.missing")), true)];
    let expired = [("code", constant(serde_json::json!("upload.expired")), true)];
    let both = members_of(&[&missing, &expired, &missing]);
    assert_eq!(
        both["code"],
        serde_json::json!({ "type": "string", "enum": ["upload.missing", "upload.expired"] }),
        "{both}"
    );

    let numbered = [("code", constant(serde_json::json!(7)), true)];
    let alike = members_of(&[&numbered, &numbered]);
    assert_eq!(
        alike["code"],
        serde_json::json!({ "type": "integer", "const": 7 }),
        "{alike}"
    );
}

/// A union is an `enum` only where every side is a bare value set of one
/// type: a constant beside an open type, or beside a constant of another type,
/// stays the `anyOf` it was, since an `enum` dropping `type` would admit what
/// neither side's `type` did.
#[test]
fn a_constant_beside_anything_else_stays_an_any_of() {
    let constant_code = [("code", constant(serde_json::json!("upload.missing")), true)];
    let open = [("code", typed("string"), true)];
    let numbered = [("code", constant(serde_json::json!(7)), true)];

    assert_eq!(
        members_of(&[&constant_code, &open])["code"],
        serde_json::json!({ "anyOf": [
            { "type": "string", "const": "upload.missing" },
            { "type": "string" },
        ] })
    );
    assert_eq!(
        members_of(&[&constant_code, &numbered])["code"],
        serde_json::json!({ "anyOf": [
            { "type": "string", "const": "upload.missing" },
            { "type": "integer", "const": 7 },
        ] })
    );
}

/// A constant is declared by its value and the JSON type that value has; a
/// number with a fraction is a `number`, and a structured value carries no
/// `type`, since its `const` already says everything.
#[test]
fn a_constant_names_the_type_of_its_value() {
    let declared = |value: Value| serde_json::to_value(constant(value)).expect("a schema");

    assert_eq!(
        declared(serde_json::json!(false)),
        serde_json::json!({ "type": "boolean", "const": false })
    );
    assert_eq!(
        declared(serde_json::json!(1.5)),
        serde_json::json!({ "type": "number", "const": 1.5 })
    );
    assert_eq!(
        declared(serde_json::json!(-3)),
        serde_json::json!({ "type": "integer", "const": -3 })
    );
    assert_eq!(
        declared(serde_json::json!(["a"])),
        serde_json::json!({ "const": ["a"] })
    );
}

/// A set of values is unioned with a constant as another constant is: one value
/// between them is that value's `const`, several are one `enum`, and the type
/// they share is kept either way.
#[test]
fn a_set_of_values_is_unioned_with_a_constant() {
    let set = |values: &[&str]| -> kynos_openapi::Schema {
        serde_json::from_value(serde_json::json!({ "type": "string", "enum": values }))
            .expect("a schema")
    };
    let first = [("code", constant(serde_json::json!("a")), true)];
    let same = [("code", set(&["a"]), true)];
    let others = [("code", set(&["b", "a", "c"]), true)];

    assert_eq!(
        members_of(&[&first, &same])["code"],
        serde_json::json!({ "type": "string", "const": "a" })
    );
    assert_eq!(
        members_of(&[&first, &others])["code"],
        serde_json::json!({ "type": "string", "enum": ["a", "b", "c"] })
    );
}

/// A `oneOf` whose branches repeat a `const` is satisfied by two of them at
/// once, which is exactly what `oneOf` forbids. Two failures publishing one
/// type therefore declare one branch — while the description, which is prose
/// under no such rule, still names both.
#[test]
fn two_failures_publishing_one_type_declare_one_branch() {
    let response = declared(
        404,
        &[
            (Some("https://errors.example.com/unknown"), Some("Unknown")),
            (
                Some("https://errors.example.com/unknown"),
                Some("Also unknown"),
            ),
        ],
    );
    let schema = &response["content"]["application/problem+json"]["schema"];

    assert_eq!(schema.get("oneOf"), None, "{schema}");
    assert_eq!(
        schema["allOf"][1]["properties"]["type"]["const"],
        serde_json::json!("https://errors.example.com/unknown"),
        "{schema}"
    );
    assert_eq!(
        response["description"],
        serde_json::json!("Unknown; Also unknown")
    );
}

/// With no summary anywhere the description falls back to the status code's own
/// reason phrase, and to a sentence where the code has none.
#[test]
fn a_status_no_failure_summarized_describes_itself() {
    assert_eq!(
        declared(409, &[(Some("https://errors.example.com/taken"), None)])["description"],
        serde_json::json!("Conflict")
    );
    assert_eq!(
        declared(599, &[(None, None)])["description"],
        serde_json::json!("the request failed")
    );
}

/// Two failures may be summarized identically -- one sentence covering a 404
/// raised for two different resources. The schema keeps a branch per type,
/// because the types differ; the description writes the sentence once, because
/// repeating it word for word tells a reader nothing.
#[test]
fn one_summary_two_failures_share_is_written_once() {
    let response = declared(
        404,
        &[
            (
                Some("https://errors.example.com/user-unknown"),
                Some("Not found"),
            ),
            (
                Some("https://errors.example.com/tenant-unknown"),
                Some("Not found"),
            ),
        ],
    );
    let schema = &response["content"]["application/problem+json"]["schema"];

    assert_eq!(
        schema["oneOf"].as_array().map(Vec::len),
        Some(2),
        "{schema}"
    );
    assert_eq!(response["description"], serde_json::json!("Not found"));
}

/// A description the declaration wrote replaces the joined summaries, and a
/// lone branch then keeps its summary as its title, since the description no
/// longer says it; with several, each branch keeps its own as before.
#[test]
fn a_written_description_replaces_the_summaries_and_frees_a_lone_title() {
    let rejected = (
        Some("https://errors.example.com/cross-origin"),
        Some("Cross-origin request rejected"),
        &[][..],
    );
    let malformed = (
        Some("https://errors.example.com/malformed-origin"),
        Some("Malformed Origin header"),
        &[][..],
    );

    let lone = written("The request's origin is not allowed", &[rejected]);
    assert_eq!(
        lone["description"],
        serde_json::json!("The request's origin is not allowed")
    );
    assert_eq!(
        lone["content"]["application/problem+json"]["schema"]["title"],
        serde_json::json!("Cross-origin request rejected"),
        "{lone}"
    );

    let several = written(
        "The request's origin is not allowed",
        &[rejected, malformed],
    );
    assert_eq!(
        several["description"],
        serde_json::json!("The request's origin is not allowed")
    );
    let titles: Vec<&Value> = several["content"]["application/problem+json"]["schema"]["oneOf"]
        .as_array()
        .expect("two types are a `oneOf`")
        .iter()
        .map(|branch| &branch["title"])
        .collect();
    assert_eq!(
        titles,
        [
            &serde_json::json!("Cross-origin request rejected"),
            &serde_json::json!("Malformed Origin header"),
        ]
    );

    // Without one, the lone title stays off: the description already says it.
    let composed = declared_with(403, &[rejected]);
    assert_eq!(
        composed["content"]["application/problem+json"]["schema"]["title"],
        Value::Null
    );
}

/// Before an enum's written description replaces a held error's, a lone
/// branch that error left untitled takes the description that said its title;
/// a lone branch already titled, the branches of a `oneOf`, and a schema that
/// narrows nothing keep what they declare.
#[test]
fn a_lone_branch_is_titled_by_the_description_about_to_be_replaced() {
    let unknown = (
        Some("https://errors.example.com/unknown"),
        Some("Unknown origin"),
        &[][..],
    );
    let malformed = (
        Some("https://errors.example.com/malformed-origin"),
        Some("Malformed Origin header"),
        &[][..],
    );
    let titled = |mut response: kynos_openapi::Response| {
        title_lone_branch(&mut response);
        serde_json::to_value(response).expect("a response serializes")
    };

    let lone = titled(narrowed_response(&component(), 404, &[unknown]));
    assert_eq!(
        lone["content"]["application/problem+json"]["schema"]["title"],
        serde_json::json!("Unknown origin"),
        "{lone}"
    );

    let written = titled(written_response(
        &component(),
        404,
        Some("No such origin is registered"),
        &[unknown],
    ));
    assert_eq!(
        written["content"]["application/problem+json"]["schema"]["title"],
        serde_json::json!("Unknown origin"),
        "{written}"
    );

    let several = narrowed_response(&component(), 404, &[unknown, malformed]);
    assert_eq!(
        titled(several.clone()),
        serde_json::to_value(several).expect("a response serializes")
    );

    let unnarrowed = kynos_openapi::Response::with_content(
        "Not Found",
        "application/problem+json",
        kynos_openapi::MediaType::new(component()),
    );
    assert_eq!(
        titled(unnarrowed.clone()),
        serde_json::to_value(unnarrowed).expect("a response serializes")
    );
}

/// Two failures publishing one URI are one lone branch, titled by the first
/// summary either gave whether or not a description is written over the one
/// their summaries compose, and whether or not a written one is still to come:
/// a description joining two summaries says neither as the branch's title.
#[test]
fn a_shared_uri_lone_branch_is_titled_by_its_first_summary() {
    const URI: Option<&str> = Some("https://errors.example.com/unknown");
    let title = |response: &kynos_openapi::Response| {
        let response = serde_json::to_value(response).expect("a response serializes");
        response["content"]["application/problem+json"]["schema"]["title"].clone()
    };
    let titled = |mut response: kynos_openapi::Response| {
        title_lone_branch(&mut response);
        response
    };
    let described = Some("No such origin is registered");

    let differing: [Branch<'_>; 2] = [
        (URI, Some("Unknown origin"), &[]),
        (URI, Some("Unregistered origin"), &[]),
    ];
    let composed = narrowed_response(&component(), 404, &differing);
    assert_eq!(
        composed.description.as_deref(),
        Some("Unknown origin; Unregistered origin")
    );
    for response in [
        composed.clone(),
        titled(composed),
        written_response(&component(), 404, described, &differing),
        titled(written_response(&component(), 404, described, &differing)),
    ] {
        assert_eq!(title(&response), serde_json::json!("Unknown origin"));
    }

    // The first failure gave none, so the first summary is the second's,
    // which the composed description already says.
    let unsummarized_first: [Branch<'_>; 2] =
        [(URI, None, &[]), (URI, Some("Unregistered origin"), &[])];
    let composed = narrowed_response(&component(), 404, &unsummarized_first);
    assert_eq!(title(&composed), Value::Null);
    for response in [
        titled(composed),
        written_response(&component(), 404, described, &unsummarized_first),
        titled(written_response(
            &component(),
            404,
            described,
            &unsummarized_first,
        )),
    ] {
        assert_eq!(title(&response), serde_json::json!("Unregistered origin"));
    }
}

/// A status with no failure answering it is not a narrowing of anything, and
/// neither caller can produce one. A caller that does is told, rather than
/// handed the unnarrowed component and left to read it as a narrowed one.
#[test]
#[should_panic(expected = "no caller passes an empty branch list")]
fn a_status_no_failure_answers_is_refused() {
    let _ = declared(404, &[]);
}

/// An extension keyed like one of RFC 9457's five registered members is dropped
/// on the wire, whether or not the member it shadows is present: one name
/// cannot hold two values, and an absent `instance` must not be filled in by
/// one. An extension with a name of its own still travels.
#[test]
fn an_extension_named_like_a_registered_member_never_reaches_the_wire() {
    use crate::{error::problem::Problem, http::StatusCode};

    let problem = Problem::new(StatusCode::CONFLICT)
        .with_detail("that email is already registered")
        .with_extension("type", "https://errors.example.com/shadowed")
        .with_extension("title", "Shadowed")
        .with_extension("status", 500)
        .with_extension("detail", "shadowed")
        .with_extension("instance", "/shadowed")
        .with_extension("retry", false);

    assert_eq!(
        serde_json::to_value(problem).expect("a problem serializes"),
        serde_json::json!({
            "type": "about:blank",
            "title": "Conflict",
            "status": 409,
            "detail": "that email is already registered",
            "retry": false,
        })
    );
}

/// `instance` is written where one was given, in its registered place after
/// `detail`; an empty `title` is omitted rather than written as `""`, which
/// would state a summary of nothing; and an absent `detail` and `instance` are
/// omitted rather than written as `null`.
#[test]
fn instance_is_written_when_given_and_an_empty_title_is_not() {
    use crate::{error::problem::Problem, http::StatusCode};

    assert_eq!(
        serde_json::to_string(
            &Problem::of_type(StatusCode::CONFLICT, "https://errors.example.com/taken", "")
                .with_detail("that email is already registered")
                .with_instance("/users/42")
        )
        .expect("a problem serializes"),
        r#"{"type":"https://errors.example.com/taken","status":409,"detail":"that email is already registered","instance":"/users/42"}"#
    );
    assert_eq!(
        serde_json::to_string(&Problem::of_type(
            StatusCode::CONFLICT,
            "https://errors.example.com/taken",
            "Taken"
        ))
        .expect("a problem serializes"),
        r#"{"type":"https://errors.example.com/taken","title":"Taken","status":409}"#
    );
}

/// A serializer answering a map with the length it was told to expect, as its
/// error, and refusing everything else.
struct StatedLength;

/// What [`StatedLength`] answers.
#[derive(Debug, PartialEq, Eq)]
struct Stated(Option<usize>);

impl std::fmt::Display for Stated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a map of length {:?}", self.0)
    }
}

impl std::error::Error for Stated {}

impl serde::ser::Error for Stated {
    fn custom<T: std::fmt::Display>(message: T) -> Self {
        panic!("{message}")
    }
}

/// The methods of a `Serializer` a problem, being a map, never calls.
macro_rules! never_called {
    ($($method:ident $(<$generic:ident>)? ($($argument:ty),*) -> $answer:ident;)*) => {
        $(fn $method $(<$generic: ?Sized + serde::Serialize>)? (
            self,
            $(_: $argument),*
        ) -> Result<Self::$answer, Stated> {
            panic!("a problem is a map")
        })*
    };
}

impl serde::Serializer for StatedLength {
    type Ok = std::convert::Infallible;
    type Error = Stated;
    type SerializeSeq = serde::ser::Impossible<Self::Ok, Stated>;
    type SerializeTuple = serde::ser::Impossible<Self::Ok, Stated>;
    type SerializeTupleStruct = serde::ser::Impossible<Self::Ok, Stated>;
    type SerializeTupleVariant = serde::ser::Impossible<Self::Ok, Stated>;
    type SerializeMap = serde::ser::Impossible<Self::Ok, Stated>;
    type SerializeStruct = serde::ser::Impossible<Self::Ok, Stated>;
    type SerializeStructVariant = serde::ser::Impossible<Self::Ok, Stated>;

    fn serialize_map(self, length: Option<usize>) -> Result<Self::SerializeMap, Stated> {
        Err(Stated(length))
    }

    never_called! {
        serialize_bool(bool) -> Ok;
        serialize_i8(i8) -> Ok;
        serialize_i16(i16) -> Ok;
        serialize_i32(i32) -> Ok;
        serialize_i64(i64) -> Ok;
        serialize_u8(u8) -> Ok;
        serialize_u16(u16) -> Ok;
        serialize_u32(u32) -> Ok;
        serialize_u64(u64) -> Ok;
        serialize_f32(f32) -> Ok;
        serialize_f64(f64) -> Ok;
        serialize_char(char) -> Ok;
        serialize_str(&str) -> Ok;
        serialize_bytes(&[u8]) -> Ok;
        serialize_none() -> Ok;
        serialize_some<T>(&T) -> Ok;
        serialize_unit() -> Ok;
        serialize_unit_struct(&'static str) -> Ok;
        serialize_unit_variant(&'static str, u32, &'static str) -> Ok;
        serialize_newtype_struct<T>(&'static str, &T) -> Ok;
        serialize_newtype_variant<T>(&'static str, u32, &'static str, &T) -> Ok;
        serialize_seq(Option<usize>) -> SerializeSeq;
        serialize_tuple(usize) -> SerializeTuple;
        serialize_tuple_struct(&'static str, usize) -> SerializeTupleStruct;
        serialize_tuple_variant(&'static str, u32, &'static str, usize) -> SerializeTupleVariant;
        serialize_struct(&'static str, usize) -> SerializeStruct;
        serialize_struct_variant(&'static str, u32, &'static str, usize) -> SerializeStructVariant;
    }
}

/// The length a problem states is how many members it writes, whichever of the
/// optional ones it carries. JSON reads the same either way; a length-prefixed
/// format an application serializes one in does not.
#[test]
fn a_problem_states_how_many_members_it_writes() {
    use crate::{error::problem::Problem, http::StatusCode};

    let bare = || Problem::of_type(StatusCode::CONFLICT, "https://errors.example.com/taken", "");
    let titled = || Problem::new(StatusCode::CONFLICT);

    for (problem, members) in [
        (bare(), 2),
        (titled(), 3),
        (bare().with_detail("taken"), 3),
        (bare().with_instance("/users/42"), 3),
        (bare().with_extension("retry", false), 3),
        // Dropped, so not counted.
        (bare().with_extension("status", 500), 2),
        (
            titled()
                .with_detail("taken")
                .with_instance("/users/42")
                .with_extension("retry", false)
                .with_extension("code", "taken"),
            7,
        ),
    ] {
        let written = serde_json::to_value(&problem).expect("a problem serializes");
        assert_eq!(written.as_object().map(serde_json::Map::len), Some(members));

        let stated = serde::Serialize::serialize(&problem, StatedLength);
        assert_eq!(stated, Err(Stated(Some(members))), "{written}");
    }
}

/// The `oneOf` is sound only because `Problem` requires `type`.
///
/// Each branch is `allOf: [$ref Problem, {properties: {type: {const: …}}}]`,
/// and `properties` says nothing about a member being *present*. A body
/// omitting `type` would therefore satisfy the `properties` half of every
/// branch at once, and `oneOf` would refuse a document `Problem` itself calls
/// valid. What stops that is the `$ref` half: `type` is in `Problem`'s
/// `required`, so an absent one fails every branch instead of matching them
/// all.
///
/// That coupling is between two files and is what the narrowing rests on, so
/// it is asserted rather than left to be rediscovered by whoever removes the
/// entry.
#[test]
fn the_one_of_rests_on_problem_requiring_its_type() {
    use crate::{error::problem::Problem, schema::Schema};

    let mut registry = crate::schema::registry::Registry::new();
    let schema = <Problem as Schema>::schema(&mut registry);
    let json = serde_json::to_value(&schema).expect("a schema serializes");

    let required = json
        .get("required")
        .and_then(Value::as_array)
        .expect("Problem declares required members");

    assert!(
        required.iter().any(|member| member == "type"),
        "`type` left `Problem`'s required members, so a body omitting it now \
         matches every `oneOf` branch at once and the narrowing refuses a \
         document Problem calls valid"
    );
}

/// A marker naming `about:blank`, the type RFC 9457 section 4.2.1 says names
/// no type.
struct Blank;

impl crate::error::problem::ProblemType for Blank {
    const TYPE_URI: Option<&'static str> = Some(crate::error::problem::ABOUT_BLANK);
}

/// A policy naming the identity of an interceptor's 413.
struct Oversized;

impl crate::error::members::ProblemPolicy for Oversized {
    type Members = ();

    fn identity(
        origin: crate::error::members::ProblemOrigin,
        status: crate::http::StatusCode,
    ) -> Option<crate::error::members::ProblemIdentity> {
        (origin == crate::error::members::ProblemOrigin::Refusal
            && status == crate::http::StatusCode::PAYLOAD_TOO_LARGE)
            .then(|| crate::error::members::ProblemIdentity::new("urn:test:oversized", "Send less"))
    }

    fn members(_: &crate::error::members::ProblemCx<'_>) {}
}

/// A refusal declares the type it names, or `about:blank` where it names none,
/// under the sentence it gives.
#[test]
fn a_refusal_declares_the_type_it_names_and_its_sentence() {
    use crate::{
        error::problem::{ProblemType, refusal_response},
        schema::registry::Registry,
    };

    struct Oversize;

    impl ProblemType for Oversize {
        const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/oversize");
    }

    let mut registry = Registry::new();
    let untyped = refusal_response::<()>(&mut registry, "too large");
    let typed = refusal_response::<Oversize>(&mut registry, "too large");

    for (response, uri) in [
        (untyped, "about:blank"),
        (typed, "https://errors.example.com/oversize"),
    ] {
        let response = serde_json::to_value(response).expect("a response serializes");
        assert_eq!(response["description"], "too large");
        assert_eq!(
            response["content"]["application/problem+json"]["schema"]["allOf"][1]["properties"]["type"]
                ["const"],
            uri,
            "{response}"
        );
    }
}

/// A refusal naming `about:blank` is sent under the policy's identity, as one
/// naming no type is, so it declares that identity too: a body whose `type`
/// the declared `const` refuses is the drift RFC 9457 section 3.2 rules out.
#[tokio::test]
async fn an_about_blank_refusal_declares_the_identity_it_is_sent_with() {
    use http_body_util::BodyExt;

    use crate::{
        error::{
            members::{Hook, refused},
            problem::{refusal_problem, served_refusal_response},
        },
        http::StatusCode,
        schema::registry::Registry,
    };

    let mut registry = Registry::new();
    Hook::declare(Some(Hook::of::<Oversized>()), &mut registry);
    let status = StatusCode::PAYLOAD_TOO_LARGE;
    let blank = served_refusal_response::<Blank>(&mut registry, status, "too large", true);
    let blank = serde_json::to_value(blank).expect("a response serializes");
    let untyped = served_refusal_response::<()>(&mut registry, status, "too large", true);
    let untyped = serde_json::to_value(untyped).expect("a response serializes");

    let sent = refused(
        refusal_problem::<Blank>(status),
        Some(Hook::of::<Oversized>().policy),
        |_| {},
    );
    let bytes = sent
        .into_body()
        .collect()
        .await
        .expect("a readable body")
        .to_bytes();
    let sent: Value = serde_json::from_slice(&bytes).expect("a JSON body");

    let schema = "/content/application~1problem+json/schema";
    assert_eq!(sent["type"], "urn:test:oversized");
    assert_eq!(
        blank.pointer(&format!("{schema}/allOf/1/properties/type/const")),
        Some(&sent["type"]),
        "declared {blank:#}"
    );
    assert_eq!(
        blank.pointer(&format!("{schema}/title")),
        Some(&sent["title"])
    );
    assert_eq!(blank, untyped);
}
