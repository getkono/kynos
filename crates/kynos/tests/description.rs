//! Scope in the router is scope in the document.
//!
//! One reason: `docs/middleware.md` states it as a rule — *"an interceptor
//! mounted on a subtree covers the operations in that subtree and nothing
//! else"* — and nothing in the type system enforces it. A `describe` pass that
//! visited every operation instead of the covered ones would still produce a
//! document that validates, and every other test in the suite would still pass.
//!
//! What is asserted is the declaration rather than the behaviour: the two are
//! the same associated types by construction, and the *behaviour* is already
//! covered by `limits.rs` and `interceptors.rs`. This is about which operations
//! the declaration reaches.
//!
//! The second section is the same question one level down: which *statuses*
//! within an operation a declaration reaches. A response field declared on a
//! status that gives it no meaning is the same silent error as an interceptor
//! declared on an operation it does not cover.
//!
//! The third is the question on its remaining axis: which of the four tag
//! scopes reaches the document at all, and whether each one that puts a name on
//! an operation also puts that tag's metadata in the document's own `tags`. A
//! scope that pays one half and not the other produces a document that still
//! validates against everything else here.
//!
//! The fourth is what a status publishes when two contributors reach it. An
//! extractor's rejection and the handler's error type can both name 400, and
//! only one entry can be filed under that key -- so what the document says
//! there is a choice, and a document that made the wrong one would still
//! validate against everything else here.
//!
//! The fifth is what `deny_unchecked_schemas` reaches. A derived body is
//! registered as a component, so an `Unchecked` field sits two levels below
//! the media type that names it -- and a setting that only read the media
//! type's own schema would pass a router it promises to refuse.
//!
//! The sixth is which version the document claims. It follows from what the
//! API uses and never from the `openapi32` feature, so a router that bumped it
//! on the feature would still produce a document that validates.
//!
//! The seventh is what a router declares about itself rather than its
//! operations: its servers, which router's `info` and `externalDocs` a nest
//! publishes, and which policies a nested router may not set.
//!
//! The eighth is what an interceptor's `Reads` answers with when it cannot be
//! decoded. The 400 is sent before the interceptor runs, so nothing in its
//! `Short` names it, and a document that left it out would still validate.
//!
//! The ninth is what a broken bound publishes when the type holding it names
//! a problem type: the extractor's rejection declares `about:blank` alone, so
//! a document that never consulted the type would still validate.
//!
//! The tenth is which components a named instantiation reaches. A name declared
//! on a nested router applies to the whole document, and a document still
//! carrying the mangled name would validate against everything else here.
//!
//! The eleventh is what the HEAD a `GET` describes says. It is that `GET`
//! without content, and a document that copied the content, dropped a field,
//! or let it stand beside a declared `head` would still validate.
//!
//! The twelfth is which `operationId`s a case policy recases. A document that
//! recased a written one, or left a derived one alone, would still validate.
//!
//! The thirteenth is which responses the document shares. The problems the
//! framework writes, `catch_panics`'s 500 and a derived `ApiError`'s, are the
//! ones every operation repeats, and a document writing each out in full at
//! every operation would still validate.

#![cfg(all(feature = "macros", feature = "json"))]

#[path = "support/inline.rs"]
mod inline;

use std::{collections::BTreeSet, num::NonZeroUsize};

use inline::inlined;

use kynos::{
    ApiError, PathParams, Router, Schema,
    error::rejection::RangeRejection,
    extract::{body::binary::Binary, params::path::Path},
    http::media::OctetStream,
    middleware::limits::{concurrency::Concurrency, timeout::Timeout},
    openapi::Document,
    response::{
        range::{
            Range, Ranged,
            served::{Conditions, Delivery, Served},
            source::InMemory,
        },
        status::NoContent,
    },
    router::{endpoint::builder::EndpointBuilder, error::RouterError, group::Group},
};

#[kynos::get("/alpha")]
async fn alpha() -> NoContent {
    NoContent
}

#[kynos::get("/beta")]
async fn beta() -> NoContent {
    NoContent
}

#[kynos::get("/gamma")]
async fn gamma() -> NoContent {
    NoContent
}

/// Every `paths` key whose operation declares `status`.
fn declaring(document: &Document, status: &str) -> BTreeSet<String> {
    document
        .paths
        .items
        .iter()
        .filter(|(_, item)| {
            item.operations()
                .any(|(_, operation)| operation.responses.responses.contains_key(status))
        })
        .map(|(path, _)| path.clone())
        .collect()
}

fn paths(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// The probe the scope cases below mount: it covers every operation, whatever
/// its handler reads, and declares a 503 nothing else here does.
fn cap() -> Concurrency {
    Concurrency::new(NonZeroUsize::MIN)
}

/// Router scope reaches every operation, including ones mounted afterwards.
///
/// The order matters: an implementation collecting interceptors at `mount`
/// time rather than at `describe` time would cover `alpha` and miss `beta`.
#[test]
fn a_router_scoped_interceptor_declares_on_every_operation_either_side_of_it() {
    let document = Router::<()>::new()
        .mount(kynos::routes![alpha])
        .intercept(cap())
        .mount(kynos::routes![beta])
        .openapi()
        .expect("a describable router");

    assert_eq!(declaring(&document, "503"), paths(&["/alpha", "/beta"]));
}

/// Group scope reaches the group and stops there.
#[test]
fn a_group_scoped_interceptor_declares_on_its_group_alone() {
    let document = Router::<()>::new()
        .mount(kynos::routes![alpha])
        .group(
            Group::<()>::new("/inner")
                .intercept(cap())
                .mount(kynos::routes![beta]),
        )
        .openapi()
        .expect("a describable router");

    assert_eq!(declaring(&document, "503"), paths(&["/inner/beta"]));
}

/// Endpoint scope reaches one operation.
///
/// The innermost of the three, and the one where an over-broad `describe` pass
/// would be least visible: a document declaring 413 on two operations instead
/// of one still validates.
#[test]
fn an_endpoint_scoped_interceptor_declares_on_its_endpoint_alone() {
    let document = Router::<()>::new()
        .mount(kynos::routes![alpha, beta.intercept(cap())])
        .openapi()
        .expect("a describable router");

    assert_eq!(declaring(&document, "503"), paths(&["/beta"]));
}

/// Two scopes compose: an operation under both declares both.
#[test]
fn an_operation_under_two_scopes_declares_what_each_contributes() {
    let document = Router::<()>::new()
        .intercept(cap())
        .mount(kynos::routes![alpha])
        .group(
            Group::<()>::new("/inner")
                .intercept(Timeout::new(std::time::Duration::from_secs(1)))
                .mount(kynos::routes![beta]),
        )
        .mount(kynos::routes![gamma])
        .openapi()
        .expect("a describable router");

    // The router's limit reaches all three.
    assert_eq!(
        declaring(&document, "503"),
        paths(&["/alpha", "/inner/beta", "/gamma"])
    );
    // The group's reaches one, and the one it reaches has both.
    assert_eq!(declaring(&document, "408"), paths(&["/inner/beta"]));
}

/// A nested router carries its own interceptors to exactly what it held.
///
/// `nest` and `merge` are the two ways one router absorbs another, and an
/// absorbed router's interceptors have to become part of what each of *its*
/// operations carries rather than of what the absorbing router applies to all
/// of them.
#[test]
fn a_nested_routers_interceptor_stays_with_what_that_router_held() {
    let inner = Router::<()>::new()
        .intercept(cap())
        .mount(kynos::routes![beta]);

    let document = Router::<()>::new()
        .mount(kynos::routes![alpha])
        .nest("/v1", inner)
        .openapi()
        .expect("a describable router");

    assert_eq!(declaring(&document, "503"), paths(&["/v1/beta"]));
}

/// The same, through `merge`, which absorbs without a prefix.
#[test]
fn a_merged_routers_interceptor_stays_with_what_that_router_held() {
    let other = Router::<()>::new()
        .intercept(cap())
        .mount(kynos::routes![beta]);

    let document = Router::<()>::new()
        .mount(kynos::routes![alpha])
        .merge(other)
        .openapi()
        .expect("a describable router");

    assert_eq!(declaring(&document, "503"), paths(&["/beta"]));
}

/// The control for all of the above: with no interceptor anywhere, no operation
/// declares the status. Without it every assertion here would pass against a
/// `describe` pass that declared nothing at all.
#[test]
fn nothing_declares_a_limits_status_when_no_limit_is_mounted() {
    let document = Router::<()>::new()
        .mount(kynos::routes![alpha, beta, gamma])
        .openapi()
        .expect("a describable router");

    assert!(declaring(&document, "503").is_empty());
    assert!(declaring(&document, "408").is_empty());
}

// --- Scope in a status ------------------------------------------------------
//
// The same failure on a different axis. An interceptor's declaration can reach
// operations it does not cover; a response field's can reach statuses it has no
// meaning on. RFC 9110 section 14.4 says `Content-Range` "has no meaning for
// status codes that do not explicitly describe its semantic", and only 206 and
// 416 do — so a `WithHeaders` group, which joins every response the body
// declares, is the wrong tool and these assertions are what say so.

/// Serves a fixed recording, resumably.
#[kynos::get("/recordings/current")]
async fn recording(
    range: Range<Binary<OctetStream>>,
) -> Result<Ranged<Binary<OctetStream>>, RangeRejection> {
    range.apply(Binary::new(&b"0123456789"[..]))
}

/// The control: the same body, without the range.
#[kynos::get("/recordings/whole")]
async fn whole_recording() -> Binary<OctetStream> {
    Binary::new(&b"0123456789"[..])
}

/// Reads the field and answers whole anyway, which RFC 9110 section 14.2 allows
/// outright: *a server MAY ignore the Range header field*.
///
/// The return type cannot fail, so no request to this operation can produce a
/// 416 — and the description must not claim one.
#[kynos::get("/recordings/preview")]
async fn preview_recording(range: Range<Binary<OctetStream>>) -> Binary<OctetStream> {
    let _ = range;
    Binary::new(&b"0123456789"[..])
}

/// The one operation under `path`, every response it shares written out.
fn operation(document: &Document, path: &str) -> kynos::openapi::Operation {
    let document = inlined(document.clone());
    let item = document.paths.items.get(path).expect("a described path");
    let (_, operation) = item.operations().next().expect("one operation");
    operation.clone()
}

/// The header names declared on `status`, or `None` when it is not declared.
fn declared_headers(operation: &kynos::openapi::Operation, status: &str) -> Option<Vec<String>> {
    let kynos::openapi::RefOr::Item(response) = operation.responses.responses.get(status)? else {
        panic!("{status} is described as a `$ref`");
    };
    Some(response.headers.keys().cloned().collect())
}

/// The `Range` field is a parameter, which is the whole reason it is not
/// `Accept`: a consumer that cannot see it does not know the operation resumes.
#[test]
fn a_ranged_operation_declares_the_field_it_reads() {
    let document = Router::<()>::new()
        .mount(kynos::routes![
            recording,
            whole_recording,
            preview_recording
        ])
        .openapi()
        .expect("a describable router");

    let ranged = operation(&document, "/recordings/current");
    let declared = ranged.parameters.iter().find(
        |parameter| matches!(parameter, kynos::openapi::RefOr::Item(item) if item.name == "Range"),
    );
    let Some(kynos::openapi::RefOr::Item(parameter)) = declared else {
        panic!("the `Range` field is declared, and inline rather than as a `$ref`");
    };

    assert_eq!(parameter.location, kynos::openapi::ParameterIn::Header);
    assert_ne!(parameter.required, Some(true));

    let kynos::openapi::Schema::Object(schema) = parameter.schema().expect("a schema") else {
        panic!("described by a boolean schema");
    };
    let pattern = schema.pattern.clone().expect("a pattern");
    assert!(pattern.starts_with("^[Bb][Yy][Tt][Ee][Ss]="), "{pattern}");

    // The control declares no such parameter.
    let whole = operation(&document, "/recordings/whole");
    assert_eq!(
        whole.parameters,
        [] as [kynos::openapi::RefOr<kynos::openapi::Parameter>; 0]
    );
}

/// The three statuses, and each field on exactly the statuses that give it a
/// meaning.
#[test]
fn a_ranged_operation_declares_each_field_on_the_statuses_that_carry_it() {
    let document = Router::<()>::new()
        .mount(kynos::routes![
            recording,
            whole_recording,
            preview_recording
        ])
        .openapi()
        .expect("a describable router");

    let ranged = operation(&document, "/recordings/current");

    // A set: which statuses are declared is the contract, and the order the map
    // holds them in is the order they were contributed.
    let statuses: BTreeSet<&str> = ranged
        .responses
        .responses
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(statuses, BTreeSet::from(["200", "206", "416"]));

    assert_eq!(
        declared_headers(&ranged, "200"),
        Some(vec!["Accept-Ranges".to_owned()])
    );
    assert_eq!(
        declared_headers(&ranged, "206"),
        Some(vec!["Accept-Ranges".to_owned(), "Content-Range".to_owned()])
    );
    assert_eq!(
        declared_headers(&ranged, "416"),
        Some(vec!["Content-Range".to_owned()])
    );
}

/// The control: an operation that does not range advertises nothing.
///
/// Without it every assertion above would pass against a `describe` pass that
/// put `Accept-Ranges` on every response in the service.
#[test]
fn an_operation_that_does_not_range_advertises_no_unit() {
    let document = Router::<()>::new()
        .mount(kynos::routes![
            recording,
            whole_recording,
            preview_recording
        ])
        .openapi()
        .expect("a describable router");

    let whole = operation(&document, "/recordings/whole");

    assert_eq!(
        whole
            .responses
            .responses
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["200"])
    );
    assert_eq!(declared_headers(&whole, "200"), Some(Vec::new()));
}

/// A handler that reads a `Range` but cannot fail declares no 416.
///
/// The 416 belongs to `RangeRejection`, which `Range::apply` raises — not to
/// reading the field, which RFC 9110 section 14.2 makes infallible. An
/// operation that declared it from the *argument* would advertise a status no
/// request to it can reach, which is the shape `docs/testing.md` records the
/// conformance harness finding on its first run: a 413 declared by every
/// body-reading operation and produced by none.
///
/// The `Range` parameter is still declared, and `Accept-Ranges` still is not:
/// this operation reads the field and answers whole, so it advertises no unit.
#[test]
fn an_operation_that_reads_a_range_but_cannot_fail_declares_no_416() {
    let document = Router::<()>::new()
        .mount(kynos::routes![
            recording,
            whole_recording,
            preview_recording
        ])
        .openapi()
        .expect("a describable router");

    let preview = operation(&document, "/recordings/preview");

    assert!(
        preview
            .parameters
            .iter()
            .any(|parameter| matches!(parameter, kynos::openapi::RefOr::Item(item) if item.name == "Range")),
        "the field it reads is still declared"
    );

    assert_eq!(
        preview
            .responses
            .responses
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["200"])
    );
    assert_eq!(declared_headers(&preview, "200"), Some(Vec::new()));

    // And the operation that *can* fail still declares it, so this is not a
    // pass against a description that stopped declaring the 416 anywhere.
    let ranged = operation(&document, "/recordings/current");
    assert!(ranged.responses.responses.contains_key("416"));
}

/// Serves a fixed object as a named download with a stated lifetime: every
/// field `Served`'s builder can add.
#[kynos::get("/objects/current")]
async fn object(conditions: Conditions) -> Delivery<OctetStream> {
    Served::<_, OctetStream>::new(InMemory::new(bytes::Bytes::from_static(b"0123456789")))
        .etag(kynos::http::etag::ETag::strong("o1"))
        .cache_control("max-age=60")
        .attachment("object.bin")
        .deliver(&conditions)
        .await
        .expect("an in-memory source cannot fail")
}

/// A delivery declares every field it can send on the statuses that carry it.
///
/// `Cache-Control` rides the 304 as well, which RFC 9110 section 15.4.5 makes
/// a MUST wherever the 200 would carry it; `Content-Disposition` does not,
/// since the same section asks a 304 to carry no other metadata. Both are sent
/// only when the builder asks for them, so neither is required.
#[test]
fn a_delivery_declares_the_fields_its_builder_adds() {
    let document = Router::<()>::new()
        .mount(kynos::routes![object])
        .openapi()
        .expect("a describable router");

    let delivery = operation(&document, "/objects/current");
    let declared = |status: &str| -> BTreeSet<String> {
        declared_headers(&delivery, status)
            .expect("a described status")
            .into_iter()
            .collect()
    };
    let names = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    };

    let representation = [
        "Accept-Ranges",
        "Cache-Control",
        "Content-Disposition",
        "ETag",
        "Last-Modified",
    ];
    assert_eq!(declared("200"), names(&representation));
    assert_eq!(
        declared("206"),
        names(&[&representation[..], &["Content-Range"]].concat())
    );
    assert_eq!(
        declared("304"),
        names(&["Cache-Control", "ETag", "Last-Modified"])
    );

    for status in ["200", "206", "304"] {
        let Some(kynos::openapi::RefOr::Item(response)) = delivery.responses.responses.get(status)
        else {
            panic!("an inline {status}");
        };
        for name in ["Cache-Control", "Content-Disposition"] {
            if let Some(header) = response.headers.get(name) {
                let kynos::openapi::RefOr::Item(header) = header else {
                    panic!("{name} on {status} is described as a `$ref`");
                };
                assert_ne!(header.required, Some(true), "{name} on {status}");
            }
        }
    }
}

// --- `#[deprecated]` on a handler -------------------------------------------

/// Superseded by `beta`.
#[deprecated(since = "1.0.0", note = "use `beta`")]
#[kynos::get("/retired")]
async fn retired() -> NoContent {
    NoContent
}

/// One rule reaches every place a description says `deprecated`.
///
/// The handler attribute and the `Schema` derive both read Rust's own
/// `#[deprecated]` through the same helper, so an operation and a field cannot
/// answer the question differently. Nothing covered the operation half before,
/// which is how it survived the helper moving.
#[test]
fn a_deprecated_handler_marks_its_operation() {
    #[allow(deprecated)]
    let document = Router::<()>::new()
        .mount(kynos::routes![retired, alpha])
        .openapi()
        .expect("the fixture describes itself");

    assert_eq!(
        operation(&document, "/retired").deprecated,
        Some(true),
        "a deprecated handler reached the document unmarked"
    );

    // The control: an operation nobody deprecated says nothing, rather than
    // saying `false` in every description Kynos emits.
    assert_eq!(operation(&document, "/alpha").deprecated, None);
}

// --- A handler's doc comment ------------------------------------------------

/// Summarizes the operation.
///
/// Describes it at length.
#[kynos::get("/summarized-and-described")]
async fn summarized_and_described() -> NoContent {
    NoContent
}

/// Summarizes the operation alone.
#[kynos::get("/summarized")]
async fn summarized() -> NoContent {
    NoContent
}

/// A handler's doc comment is its operation's `summary`, then its
/// `description`, each absent where the comment says nothing for it.
#[test]
fn a_handlers_doc_comment_is_its_operations_summary_and_description() {
    let document = Router::<()>::new()
        .mount(kynos::routes![summarized_and_described, summarized, alpha])
        .openapi()
        .expect("the fixture describes itself");

    for (path, summary, description) in [
        (
            "/summarized-and-described",
            Some("Summarizes the operation."),
            Some("Describes it at length."),
        ),
        ("/summarized", Some("Summarizes the operation alone."), None),
        ("/alpha", None, None),
    ] {
        let operation = operation(&document, path);
        assert_eq!(operation.summary.as_deref(), summary, "{path}");
        assert_eq!(operation.description.as_deref(), description, "{path}");
    }
}

// -- language negotiation, and the statuses it reaches ------------------------

/// Three languages, which is enough for an enumeration to be worth reading.
struct Supported;

impl kynos::response::language::offer::Languages for Supported {
    const TAGS: &'static [&'static str] = &["en", "fr", "de"];
}

/// A failure with a status of its own, so the success and the error arm can be
/// told apart in the emitted responses.
#[derive(Debug, thiserror::Error, kynos::ApiError)]
#[problem(status = 404, title = "No greeting")]
#[error("no greeting for that language")]
struct NoGreeting;

#[kynos::get("/greeting")]
async fn greeting(
    preferred: kynos::response::language::AcceptLanguage<Supported>,
) -> Result<
    kynos::response::language::Localized<kynos::extract::body::text::Text, Supported>,
    NoGreeting,
> {
    Ok(preferred.respond_with(|language| {
        kynos::extract::body::text::Text(
            match language {
                "fr" => "Bonjour",
                "de" => "Guten Tag",
                _ => "Hello",
            }
            .to_owned(),
        )
    }))
}

/// The control: the same handler without the negotiation.
#[kynos::get("/plain")]
async fn plain() -> kynos::extract::body::text::Text {
    kynos::extract::body::text::Text("Hello".to_owned())
}

fn negotiating_document() -> Document {
    Router::<()>::new()
        .mount(kynos::routes![greeting, plain])
        .openapi()
        .expect("a describable router")
}

/// `Accept-Language` is a parameter where `Accept` is not, because OpenAPI
/// ignores a definition for exactly three fields and this is not one of them.
#[test]
fn a_localized_operation_declares_the_field_it_reads() {
    let document = negotiating_document();
    let localized = operation(&document, "/greeting");

    let declared = localized.parameters.iter().find(|parameter| {
        matches!(parameter, kynos::openapi::RefOr::Item(item) if item.name == "Accept-Language")
    });
    let Some(kynos::openapi::RefOr::Item(parameter)) = declared else {
        panic!("the `Accept-Language` field is declared, and inline rather than as a `$ref`");
    };

    assert_eq!(parameter.location, kynos::openapi::ParameterIn::Header);
    assert_ne!(parameter.required, Some(true));

    let kynos::openapi::Schema::Object(schema) = parameter.schema().expect("a schema") else {
        panic!("described by a boolean schema");
    };

    // No enumeration: the value is a priority list, not a tag, so a set of
    // offered tags would be a claim no client could satisfy.
    assert!(
        schema.enumeration.is_none(),
        "the offer is enumerated on `Content-Language`, not here"
    );
    // And no pattern: an unreadable range is dropped rather than refused, so a
    // pattern would document a rejection the service never makes.
    assert!(schema.pattern.is_none(), "{:?}", schema.pattern);

    // The control declares no such parameter.
    assert_eq!(
        operation(&document, "/plain").parameters,
        [] as [kynos::openapi::RefOr<kynos::openapi::Parameter>; 0]
    );
}

/// The offer is stated where it is true, on the field that carries one tag.
#[test]
fn a_localized_operation_enumerates_its_offer_on_the_language_it_answers_in() {
    let document = negotiating_document();
    let localized = operation(&document, "/greeting");

    let kynos::openapi::RefOr::Item(response) = localized
        .responses
        .responses
        .get("200")
        .expect("a described success")
    else {
        panic!("the 200 is described as a `$ref`");
    };
    let kynos::openapi::RefOr::Item(field) = response
        .headers
        .get("Content-Language")
        .expect("the language is declared on the success")
    else {
        panic!("the field is described as a `$ref`");
    };

    // Required, which is what makes serving a default instead of a 406 honest:
    // a client that cannot use the fallback can always see what it got.
    assert_eq!(field.required, Some(true));

    let (_, media) = field.content().expect("a content-described header");
    let media = media.as_item().expect("an inline media type");
    let kynos::openapi::Schema::Object(schema) = media.schema.clone().expect("a schema") else {
        panic!("described by a boolean schema");
    };
    let enumerated: Vec<String> = schema
        .enumeration
        .expect("the offer is enumerated")
        .into_iter()
        .map(|value| value.as_str().expect("a string tag").to_owned())
        .collect();

    assert_eq!(enumerated, ["en", "fr", "de"]);
}

/// The field reaches the statuses the body declares and no others.
#[test]
fn a_localized_operation_states_its_language_on_the_statuses_that_carry_it() {
    let document = negotiating_document();
    let localized = operation(&document, "/greeting");

    // No wildcard entry was minted. A `2XX` beside a declared `200` is a key no
    // reader of the 200 resolves, and a response the service cannot produce.
    let statuses: BTreeSet<&str> = localized
        .responses
        .responses
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(statuses, BTreeSet::from(["200", "404"]));

    assert_eq!(
        declared_headers(&localized, "200"),
        Some(vec!["Content-Language".to_owned()])
    );

    // The error arm carries none: a problem document is not localized by
    // `Localized`, and claiming otherwise would be a promise nothing keeps.
    assert_eq!(declared_headers(&localized, "404"), Some(Vec::new()));
}

/// Negotiating a language adds no status to an operation.
#[test]
fn a_localized_operation_declares_no_status_it_would_not_otherwise_send() {
    let document = negotiating_document();

    let greeting = operation(&document, "/greeting");
    let plain = operation(&document, "/plain");

    let negotiated: BTreeSet<&str> = greeting
        .responses
        .responses
        .keys()
        .map(String::as_str)
        .collect();
    let control: BTreeSet<&str> = plain
        .responses
        .responses
        .keys()
        .map(String::as_str)
        .collect();

    // The only difference is the error type the handler names, which is the
    // control's whole job here: no 406 and no 400 came from the negotiation.
    assert_eq!(
        negotiated.difference(&control).copied().collect::<Vec<_>>(),
        ["404"]
    );
}

/// `Vary` is merged onto the wire and never described.
#[test]
fn a_localized_operation_never_declares_the_field_it_varies_on() {
    let document = negotiating_document();
    let localized = operation(&document, "/greeting");

    for (status, response) in &localized.responses.responses {
        let kynos::openapi::RefOr::Item(response) = response else {
            panic!("{status} is described as a `$ref`");
        };
        assert!(
            !response
                .headers
                .keys()
                .any(|name| name.eq_ignore_ascii_case("vary")),
            "{status} describes `Vary`, which a client generator has no use for"
        );
    }
}

/// What a catalogue nothing wrote down can still describe.
///
/// A record of today's behaviour rather than an endorsement of it, paired with
/// the gap [`nfr.md`](../../../docs/nfr.md) documents: `Languages::TAGS` is a
/// `const`, so a catalogue discovered at startup cannot enumerate its offer.
/// The escape is `WithHeaders<T, ContentLanguage>`, which still states the
/// field and still varies on the request — it simply describes the value as an
/// unconstrained string. Closing the gap would turn this assertion red, which
/// is the point of writing it down.
#[test]
fn a_catalogue_no_const_can_name_still_declares_the_field_without_its_offer() {
    let document = Router::<()>::new()
        .mount(kynos::routes![resolved])
        .openapi()
        .expect("a describable router");

    let resolved = operation(&document, "/resolved");
    let kynos::openapi::RefOr::Item(response) = resolved
        .responses
        .responses
        .get("200")
        .expect("a described success")
    else {
        panic!("the 200 is described as a `$ref`");
    };
    let kynos::openapi::RefOr::Item(field) = response
        .headers
        .get("Content-Language")
        .expect("the field is declared")
    else {
        panic!("the field is described as a `$ref`");
    };

    let (_, media) = field.content().expect("a content-described header");
    let media = media.as_item().expect("an inline media type");
    let kynos::openapi::Schema::Object(schema) = media.schema.clone().expect("a schema") else {
        panic!("described by a boolean schema");
    };

    // The offer is absent, which is exactly the gap: nothing wrote it down.
    assert!(
        schema.enumeration.is_none(),
        "a runtime catalogue cannot state its offer, and this records that"
    );
}

/// A handler whose language came from somewhere no `const` can see.
#[kynos::get("/resolved")]
async fn resolved() -> kynos::response::headers::WithHeaders<
    kynos::extract::body::text::Text,
    kynos::response::language::headers::ContentLanguage,
> {
    let tag = kynos::response::language::tag::LanguageTag::parse("fr").expect("well-formed");

    kynos::response::headers::WithHeaders::new(
        kynos::extract::body::text::Text("Bonjour".to_owned()),
        kynos::response::language::headers::ContentLanguage::new(&tag),
    )
}

/// A header group naming the same field as the negotiation contributes one
/// parameter, not two spellings of one.
///
/// RFC 9110 section 5.1: field names are case-insensitive. OpenAPI requires a
/// parameter to be unique by name and location, so emitting both
/// `Accept-Language` and `accept-language` is a document no consumer can read
/// as one field -- and `is_ignored_header_parameter` already folds case for
/// exactly this reason.
#[test]
fn a_header_named_twice_in_different_cases_is_one_parameter() {
    let document = Router::<()>::new()
        .mount(kynos::routes![doubly_declared])
        .openapi()
        .expect("a describable router");

    let declared = operation(&document, "/doubly-declared");
    let named: Vec<String> = declared
        .parameters
        .iter()
        .filter_map(|parameter| match parameter {
            kynos::openapi::RefOr::Item(item) => Some(item.name.clone()),
            kynos::openapi::RefOr::Ref(_) => None,
        })
        .collect();

    assert_eq!(named.len(), 1, "{named:?}");
}

/// A group spelling the field the way a Rust identifier forces.
#[derive(kynos::HeaderParams)]
struct LowercaseNegotiation {
    /// The natural languages preferred in the response.
    #[header(rename = "accept-language")]
    accept_language: Option<String>,
}

#[kynos::get("/doubly-declared")]
async fn doubly_declared(
    _preferred: kynos::response::language::AcceptLanguage<Supported>,
    _declared: kynos::extract::params::header::Headers<LowercaseNegotiation>,
) -> kynos::extract::body::text::Text {
    kynos::extract::body::text::Text("Hello".to_owned())
}

// --- Scope in a status, for a field the handler never writes ----------------
//
// The same question from the other side. A response header contributed by a
// header *group* or by an *interceptor* has to reach the status a consumer
// resolves an observed response to. OpenAPI resolves an exact key before a
// wildcard, so a header filed under `2XX` beside a declared `200` is a header
// no reader of that 200 ever sees — and the `2XX` entry is then a response no
// service can produce.
//
// `tests/matrix.rs` is where that was found: its
// `assert_declared_responses_covered` reported nine unreachable `2XX` keys, one
// per operation, on the first run over the whole owned-layer matrix. It remains
// the guard, because only a live exchange can notice a declared response that
// never happened; these state the rule where a failure names it, over a fixture
// small enough to read.

/// A declared response header group, so a `WithHeaders` return has something
/// the description promises.
#[derive(kynos::HeaderParams)]
struct Paging {
    /// How many records the collection holds.
    #[header(rename = "X-Total-Count")]
    total: u64,
}

/// One operation answering 200, with a group on its response.
#[kynos::get("/listing")]
async fn listing() -> kynos::response::headers::WithHeaders<kynos::extract::body::text::Text, Paging>
{
    kynos::response::headers::WithHeaders::new(
        kynos::extract::body::text::Text("[]".to_owned()),
        Paging { total: 0 },
    )
}

/// A response header a group declares is one the conformance check requires, so
/// this pins that the group is described rather than merely sent.
#[test]
fn a_declared_response_header_reaches_the_description() {
    let document = Router::<()>::new()
        .mount(kynos::routes![listing, alpha])
        .openapi()
        .expect("a describable router");

    assert_eq!(
        declared_headers(&operation(&document, "/listing"), "200"),
        Some(vec!["X-Total-Count".to_owned()]),
        "a header group with `DESCRIBED = true` was sent and not declared"
    );

    // The control: an operation carrying no group declares the name on none of
    // its statuses, so the case above is about the group rather than about a
    // `describe` pass that names `X-Total-Count` everywhere.
    let control = operation(&document, "/alpha");
    for status in control.responses.responses.keys() {
        assert_eq!(
            declared_headers(&control, status),
            Some(Vec::new()),
            "{status}"
        );
    }
}

/// An interceptor's response header is declared where a consumer will look for
/// it.
///
/// `ErasedInterceptor::describe` files the header under `StatusPattern::Success`
/// — the `2XX` pattern. Spreading it over the statuses already declared is what
/// makes it reachable: a consumer resolving an observed 200 takes the exact key
/// first, per the precedence the specification gives, so a header left on a
/// `2XX` entry is one it never sees.
#[test]
fn an_interceptors_response_header_is_declared_where_a_consumer_resolves_it() {
    let document = Router::<()>::new()
        .intercept(kynos::middleware::request_id::RequestId::new())
        .mount(kynos::routes![listing])
        .openapi()
        .expect("a describable router");

    let listing = operation(&document, "/listing");
    let declared = declared_headers(&listing, "200").expect("a described 200");

    assert!(
        declared.contains(&"X-Request-Id".to_owned()),
        "the 200 a consumer resolves declares {declared:?}, and the header an \
         interceptor sets is filed under a key nothing resolves to"
    );

    // And the wildcard it was filed under is not left behind as a response
    // nothing can produce.
    assert!(
        !listing.responses.responses.contains_key("2XX"),
        "{:?}",
        listing.responses.responses.keys().collect::<Vec<_>>()
    );
}

/// Setting a cookie means declaring it, on the status that carries it.
#[cfg(feature = "cookie")]
#[test]
fn a_cookie_an_interceptor_sets_is_declared_where_a_consumer_resolves_it() {
    let document = Router::<()>::new()
        .mount(kynos::routes![listing])
        .intercept(kynos::middleware::cookies::SetCookies::new(vec![
            kynos::response::cookie::Cookie::new("locale", "en"),
        ]))
        .openapi()
        .expect("a describable router");

    let declared =
        declared_headers(&operation(&document, "/listing"), "200").expect("a described 200");

    assert!(declared.contains(&"Set-Cookie".to_owned()), "{declared:?}");
}

// --- Which responses an interceptor's header is declared on -----------------
//
// `Interceptor::ADDS_ON` names them. `Success`, the default, is pinned above by
// `RequestId`. `Every` and `Problems` read the finished operation, so the
// fixture puts a contributor after each of them in describe order: a group's
// `Timeout` (408), described after the router's own interceptors, and the
// router's panic recovery (500), described last of all. A placement filed when
// its interceptor was described would miss both.

/// A field written onto every response.
#[derive(kynos::HeaderParams)]
struct Stamp {
    /// Which deployment answered.
    #[header(rename = "X-Stamp")]
    deployment: String,
}

/// A field written onto failures alone.
#[derive(kynos::HeaderParams)]
struct Backoff {
    /// How long to wait before retrying.
    #[header(rename = "X-Backoff")]
    seconds: u64,
}

/// Declares `Stamp` on every response.
struct Stamping;

impl<C: Sync + 'static> kynos::middleware::Interceptor<C> for Stamping {
    type Reads = ();
    type Adds = Stamp;
    type Short = std::convert::Infallible;

    const ADDS_ON: kynos::middleware::Placement = kynos::middleware::Placement::Every;

    async fn intercept(
        &self,
        request: kynos::http::Request,
        (): (),
        _: &C,
        next: kynos::middleware::Next<'_, C>,
    ) -> Result<kynos::middleware::Continued<Stamp>, std::convert::Infallible> {
        Ok(next.run(request).await.with_headers(Stamp {
            deployment: "eu-1".to_owned(),
        }))
    }
}

/// Declares `Backoff` on problem responses.
struct BackingOff;

impl<C: Sync + 'static> kynos::middleware::Interceptor<C> for BackingOff {
    type Reads = ();
    type Adds = Backoff;
    type Short = std::convert::Infallible;

    const ADDS_ON: kynos::middleware::Placement = kynos::middleware::Placement::Problems;

    async fn intercept(
        &self,
        request: kynos::http::Request,
        (): (),
        _: &C,
        next: kynos::middleware::Next<'_, C>,
    ) -> Result<kynos::middleware::Continued<Backoff>, std::convert::Infallible> {
        Ok(next.run(request).await.with_headers(Backoff { seconds: 1 }))
    }
}

/// `/placed/reviews/{id}` under `interceptor`, with a 408 and a 500 described
/// after it.
fn placed<I: kynos::middleware::Interceptor<()>>(interceptor: I) -> kynos::openapi::Operation {
    let document = Router::<()>::new()
        .catch_panics()
        .intercept(interceptor)
        .group(
            Group::<()>::new("/placed")
                .intercept(Timeout::new(std::time::Duration::from_secs(1)))
                .mount(kynos::routes![review]),
        )
        .openapi()
        .expect("a describable router");

    let operation = operation(&document, "/placed/reviews/{id}");
    let statuses: BTreeSet<&str> = operation
        .responses
        .responses
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        statuses,
        BTreeSet::from(["204", "400", "408", "500"]),
        "the fixture declares a success, a rejection, a later interceptor's \
         short circuit and recovery"
    );
    operation
}

/// Every response but the router's recovered 500, which
/// `a_placement_leaves_the_500_a_recovery_around_it_answers` holds.
#[test]
fn an_interceptor_adding_on_every_response_is_declared_on_each_one() {
    let operation = placed(Stamping);

    let declaring: BTreeSet<&str> = operation
        .responses
        .responses
        .keys()
        .filter(|status| {
            declared_headers(&operation, status)
                .expect("a declared status")
                .contains(&"X-Stamp".to_owned())
        })
        .map(String::as_str)
        .collect();

    assert_eq!(declaring, BTreeSet::from(["204", "400", "408"]));
}

#[test]
fn an_interceptor_adding_on_problems_is_declared_on_problem_responses_alone() {
    let operation = placed(BackingOff);

    let declaring: BTreeSet<&str> = operation
        .responses
        .responses
        .keys()
        .filter(|status| {
            declared_headers(&operation, status)
                .expect("a declared status")
                .contains(&"X-Backoff".to_owned())
        })
        .map(String::as_str)
        .collect();

    // 204 carries no body, so no problem document either; the recovered 500
    // is answered around the interceptor.
    assert_eq!(declaring, BTreeSet::from(["400", "408"]));
}

/// A panic the router or a group recovers is answered around every
/// interceptor of both scopes, so the 500 that recovery declares goes out
/// without any header one of them adds, and a deferred placement leaves it
/// alone rather than describing a header the wire never carries.
#[test]
fn a_placement_leaves_the_500_a_recovery_around_it_answers() {
    for operation in [placed(Stamping), placed(BackingOff)] {
        assert_eq!(declared_headers(&operation, "500"), Some(Vec::new()));
    }
}

async fn gives_up() -> NoContent {
    panic!("the handler gave up")
}

/// An endpoint's own recovery sits inside the router's and groups'
/// interceptors and around its own, so its 500 carries the first and not the
/// second, and is described so.
#[test]
fn a_placement_reaches_the_500_an_endpoint_inside_it_recovers() {
    let document = Router::<()>::new()
        .intercept(Stamping)
        .mount(
            EndpointBuilder::new(
                kynos::openapi::Method::Get,
                kynos::openapi::PathTemplate::parse("/recovering").expect("a valid path"),
                gives_up,
            )
            .intercept(BackingOff)
            .catch_panics(),
        )
        .openapi()
        .expect("a describable router");
    let operation = operation(&document, "/recovering");

    assert_eq!(
        declared_headers(&operation, "500"),
        Some(vec!["X-Stamp".to_owned()])
    );
}

/// Under both an endpoint's recovery and the router's, the router's header
/// rides the 500 of a panic in the handler and not one in an interceptor, so
/// it is declared without being required; the endpoint's own rides neither.
#[test]
fn a_placement_declares_a_500_two_recoveries_answer_by_what_each_carries() {
    let document = Router::<()>::new()
        .catch_panics()
        .intercept(Stamping)
        .mount(
            EndpointBuilder::new(
                kynos::openapi::Method::Get,
                kynos::openapi::PathTemplate::parse("/recovering").expect("a valid path"),
                gives_up,
            )
            .intercept(BackingOff)
            .catch_panics(),
        )
        .openapi()
        .expect("a describable router");
    let operation = operation(&document, "/recovering");

    let Some(kynos::openapi::RefOr::Item(response)) = operation.responses.responses.get("500")
    else {
        panic!("the 500 is declared in place");
    };
    let declared: Vec<_> = response.headers.keys().collect();
    assert_eq!(declared, ["X-Stamp"]);
    let Some(kynos::openapi::RefOr::Item(header)) = response.headers.get("X-Stamp") else {
        panic!("`X-Stamp` is declared in place");
    };
    assert_ne!(header.required, Some(true));
}

/// Under a group's `guard_first`, an endpoint's recovery also answers a panic
/// in its guard, at the guard's point: outside every interceptor mounted after
/// `guard_first()`. So a header the router adds rides each 500 and stays
/// required, and one the group adds after that point rides the handler's 500
/// and not the guard's, so it is declared without being required.
#[test]
fn a_placement_declares_the_500_a_guard_run_first_recovers_by_its_point() {
    let document = Router::<Guarded>::new()
        .intercept(Stamping)
        .group(
            Group::new("/api")
                .guard_first()
                .intercept(BackingOff)
                .mount(
                    EndpointBuilder::new(
                        kynos::openapi::Method::Get,
                        kynos::openapi::PathTemplate::parse("/me").expect("a valid path"),
                        me,
                    )
                    .catch_panics(),
                ),
        )
        .openapi()
        .expect("a describable router");
    let operation = operation(&document, "/api/me");

    let Some(kynos::openapi::RefOr::Item(response)) = operation.responses.responses.get("500")
    else {
        panic!("the 500 is declared in place");
    };
    let required = |name: &str| {
        let Some(kynos::openapi::RefOr::Item(header)) = response.headers.get(name) else {
            panic!("the 500 declares `{name}` in place");
        };
        header.required == Some(true)
    };
    assert!(required("X-Stamp"), "the router's header rides every 500");
    assert!(
        !required("X-Backoff"),
        "the group's header misses the guard's 500"
    );
}

/// An extractor declaring a 500 of its own, which passes through every
/// interceptor.
struct Failing;

impl kynos::extract::describe::Describe for Failing {
    fn describe(operation: &mut kynos::router::operation::OperationCx<'_>) {
        operation.add_responses(
            &kynos::openapi::Responses::new()
                .with(500, kynos::openapi::Response::new("the store failed")),
        );
    }
}

impl<C: Sync> kynos::extract::FromRequestParts<C> for Failing {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut kynos::http::Parts,
        context: &C,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        let _ = (parts, context);
        std::future::ready(Ok(Self))
    }
}

#[kynos::get("/failing")]
async fn failing(checked: Failing) -> NoContent {
    let _ = checked;
    NoContent
}

/// A 500 the operation declares itself and a recovery around the interceptor
/// also answers carries the header on some responses and not others, so it
/// is declared there but not required.
#[test]
fn a_placement_declares_a_500_a_recovery_shares_as_optional() {
    let document = Router::<()>::new()
        .catch_panics()
        .intercept(Stamping)
        .mount(kynos::routes![failing])
        .openapi()
        .expect("a describable router");
    let operation = operation(&document, "/failing");

    let header = |status: &str| {
        let Some(kynos::openapi::RefOr::Item(response)) = operation.responses.responses.get(status)
        else {
            panic!("{status} is declared in place");
        };
        let Some(kynos::openapi::RefOr::Item(header)) = response.headers.get("X-Stamp") else {
            panic!("{status} declares `X-Stamp` in place");
        };
        header.clone()
    };
    assert_eq!(header("204").required, Some(true));
    let mut shared = header("500");
    assert_ne!(shared.required, Some(true));
    shared.required = Some(true);
    assert_eq!(shared, header("204"), "only `required` differs");
}

/// An extractor declaring a 422 whose problem document is keyed in another
/// case and with a parameter.
struct Unprocessable;

impl kynos::extract::describe::Describe for Unprocessable {
    fn describe(operation: &mut kynos::router::operation::OperationCx<'_>) {
        operation.add_responses(&kynos::openapi::Responses::new().with(
            422,
            kynos::openapi::Response::with_content(
                "unprocessable",
                "Application/Problem+JSON; charset=utf-8",
                kynos::openapi::MediaType::new(kynos::openapi::Schema::Bool(true)),
            ),
        ));
    }
}

impl<C: Sync> kynos::extract::FromRequestParts<C> for Unprocessable {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut kynos::http::Parts,
        context: &C,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        let _ = (parts, context);
        std::future::ready(Ok(Self))
    }
}

#[kynos::get("/unprocessable")]
async fn unprocessable(checked: Unprocessable) -> NoContent {
    let _ = checked;
    NoContent
}

/// A media type's essence is matched in any ASCII case, whatever parameters
/// follow it, so a problem document keyed otherwise is still reached.
#[test]
fn an_interceptor_adding_on_problems_matches_the_problem_media_type_loosely() {
    let document = Router::<()>::new()
        .intercept(BackingOff)
        .mount(kynos::routes![unprocessable])
        .openapi()
        .expect("a describable router");
    let operation = operation(&document, "/unprocessable");

    assert!(
        declared_headers(&operation, "422")
            .expect("a declared 422")
            .contains(&"X-Backoff".to_owned())
    );
    assert!(
        !declared_headers(&operation, "204")
            .expect("a declared 204")
            .contains(&"X-Backoff".to_owned())
    );
}

/// The `$ref` an extractor declares its 503 as, overriding what the component
/// says of itself.
fn unavailable() -> kynos::openapi::RefOr<kynos::openapi::Response> {
    kynos::openapi::RefOr::Ref(
        kynos::openapi::Ref::response("Unavailable")
            .with_summary(UNAVAILABLE_SUMMARY)
            .with_description(UNAVAILABLE_DESCRIPTION),
    )
}

/// The summary `unavailable` overrides its component's with.
const UNAVAILABLE_SUMMARY: &str = "Draining";

/// The description `unavailable` overrides its component's with.
const UNAVAILABLE_DESCRIPTION: &str = "the store is draining";

/// An extractor declaring an inline problem 422 and a 503 held as a `$ref`.
struct Referencing;

impl kynos::extract::describe::Describe for Referencing {
    fn describe(operation: &mut kynos::router::operation::OperationCx<'_>) {
        operation.add_responses(
            &kynos::openapi::Responses::new()
                .with(
                    422,
                    kynos::openapi::Response::with_content(
                        "unprocessable",
                        "application/problem+json",
                        kynos::openapi::MediaType::new(kynos::openapi::Schema::Bool(true)),
                    ),
                )
                .with_pattern(kynos::openapi::StatusPattern::Code(503), unavailable()),
        );
    }
}

impl<C: Sync> kynos::extract::FromRequestParts<C> for Referencing {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut kynos::http::Parts,
        context: &C,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        let _ = (parts, context);
        std::future::ready(Ok(Self))
    }
}

#[kynos::get("/referencing")]
async fn referencing(checked: Referencing) -> NoContent {
    let _ = checked;
    NoContent
}

/// The same handler as `referencing`, at a path of its own.
#[kynos::get("/referencing-too")]
async fn referencing_too(checked: Referencing) -> NoContent {
    let _ = checked;
    NoContent
}

/// `referencing`, describing the `HEAD` it answers.
#[kynos::get("/referencing-head", head)]
async fn referencing_head(checked: Referencing) -> NoContent {
    let _ = checked;
    NoContent
}

/// Declares the `Unavailable` component `Referencing` refers to, as `response`.
fn declaring_unavailable(response: kynos::openapi::Response) -> impl Fn(&mut Document) {
    move |document| {
        document.components.responses.insert(
            "Unavailable".to_owned(),
            kynos::openapi::RefOr::Item(response.clone()),
        );
    }
}

/// An `Unavailable` answered with a problem document.
fn unavailable_problem() -> kynos::openapi::Response {
    kynos::openapi::Response::with_content(
        "unavailable",
        "application/problem+json",
        kynos::openapi::MediaType::new(kynos::openapi::Schema::Bool(true)),
    )
}

/// The `$ref` the operation at `path` and `method` declares under `status`,
/// in the document as published.
fn written(
    document: &Document,
    path: &str,
    method: kynos::openapi::Method,
    status: &str,
) -> kynos::openapi::RefOr<kynos::openapi::Response> {
    document
        .paths
        .items
        .get(path)
        .and_then(|item| item.operation(method))
        .and_then(|operation| operation.responses.responses.get(status))
        .cloned()
        .unwrap_or_else(|| panic!("{method:?} {path} declares {status}"))
}

/// The header names the published `Unavailable` component declares.
fn unavailable_headers(document: &Document) -> Vec<String> {
    let Some(kynos::openapi::RefOr::Item(response)) =
        document.components.responses.get("Unavailable")
    else {
        panic!("`Unavailable` is declared in place");
    };
    response.headers.keys().cloned().collect()
}

/// A response held as a `$ref` that every reference to which is covered gets
/// each deferred placement's header where it is defined, under the name the
/// application gave it, and every reference to it stays one.
#[test]
fn an_interceptor_adding_on_every_response_or_problems_files_on_a_ref_every_referrer_shares() {
    let document = Router::<()>::new()
        .intercept(Stamping)
        .intercept(BackingOff)
        .mount(kynos::routes![referencing])
        .map_openapi(declaring_unavailable(unavailable_problem()))
        .openapi()
        .expect("a describable router");

    assert_eq!(
        written(
            &document,
            "/referencing",
            kynos::openapi::Method::Get,
            "503"
        ),
        unavailable(),
        "the `$ref` was replaced"
    );
    assert_eq!(
        unavailable_headers(&document),
        vec!["X-Stamp".to_owned(), "X-Backoff".to_owned()]
    );

    // The controls: the inline responses carry what they did before.
    let operation = operation(&document, "/referencing");
    assert_eq!(
        declared_headers(&operation, "422"),
        Some(vec!["X-Stamp".to_owned(), "X-Backoff".to_owned()])
    );
    assert_eq!(
        declared_headers(&operation, "204"),
        Some(vec!["X-Stamp".to_owned()])
    );
}

/// `Problems` reads what the `$ref` names: a referent with no problem
/// document is not reached, while `Every` still is.
#[test]
fn a_problems_placement_reaches_a_ref_by_what_it_names() {
    let document = Router::<()>::new()
        .intercept(Stamping)
        .intercept(BackingOff)
        .mount(kynos::routes![referencing])
        .map_openapi(declaring_unavailable(kynos::openapi::Response::new(
            "unavailable",
        )))
        .openapi()
        .expect("a describable router");

    assert_eq!(unavailable_headers(&document), vec!["X-Stamp".to_owned()]);
}

/// A response component some reference reaches uncovered stays as written,
/// and each covered reference is replaced by a copy carrying the header, so
/// neither operation is described with a header it does not send, or without
/// one it does.
#[test]
fn a_ref_an_uncovered_operation_shares_is_copied_where_the_header_rides() {
    let document = Router::<()>::new()
        .mount(kynos::routes![referencing])
        .group(
            Group::<()>::new("/stamped")
                .intercept(Stamping)
                .mount(kynos::routes![referencing_too]),
        )
        .map_openapi(declaring_unavailable(unavailable_problem()))
        .openapi()
        .expect("a describable router");

    assert_eq!(unavailable_headers(&document), Vec::<String>::new());
    assert_eq!(
        written(
            &document,
            "/referencing",
            kynos::openapi::Method::Get,
            "503"
        ),
        unavailable()
    );
    let kynos::openapi::RefOr::Item(copy) = written(
        &document,
        "/stamped/referencing-too",
        kynos::openapi::Method::Get,
        "503",
    ) else {
        panic!("the covered reference is replaced by a copy");
    };
    let mut expected = unavailable_problem();
    expected.headers = copy.headers.clone();
    expected.description = Some(UNAVAILABLE_DESCRIPTION.to_owned());
    #[cfg(feature = "openapi32")]
    {
        expected.summary = Some(UNAVAILABLE_SUMMARY.to_owned());
    }
    assert_eq!(
        copy, expected,
        "the copy is the component, under the reference's own description, plus its header"
    );
    assert_eq!(copy.headers.keys().collect::<Vec<_>>(), vec!["X-Stamp"]);
}

/// The `HEAD` a covered `GET` describes refers where the `GET` does under the
/// same chain, so it counts as a covered reference rather than as one that
/// keeps the header off the component. The `GET` still refers; the `HEAD`
/// is then derived again from the filed component, so it declares that
/// header and none of the component's content.
#[test]
fn a_head_a_covered_get_describes_is_a_covered_reference() {
    let document = Router::<()>::new()
        .intercept(Stamping)
        .mount(kynos::routes![referencing_head])
        .map_openapi(declaring_unavailable(unavailable_problem()))
        .openapi()
        .expect("a describable router");

    assert_eq!(unavailable_headers(&document), vec!["X-Stamp".to_owned()]);
    assert_eq!(
        written(
            &document,
            "/referencing-head",
            kynos::openapi::Method::Get,
            "503"
        ),
        unavailable(),
        "the GET still refers"
    );
    let kynos::openapi::RefOr::Item(head) = written(
        &document,
        "/referencing-head",
        kynos::openapi::Method::Head,
        "503",
    ) else {
        panic!("the HEAD's reference to a component with content is inlined");
    };
    assert!(head.content.is_empty(), "{head:?}");
    assert_eq!(head.headers.keys().collect::<Vec<_>>(), vec!["X-Stamp"]);
}

/// The copy written in place of a covered `HEAD`'s reference is its `GET`'s
/// without content, as the `HEAD` is answered (RFC 9110 section 9.3.2).
#[test]
fn a_heads_copy_of_a_ref_carries_no_content() {
    let document = Router::<()>::new()
        .mount(kynos::routes![referencing])
        .group(
            Group::<()>::new("/stamped")
                .intercept(Stamping)
                .mount(kynos::routes![referencing_head]),
        )
        .map_openapi(declaring_unavailable(unavailable_problem()))
        .openapi()
        .expect("a describable router");

    assert_eq!(unavailable_headers(&document), Vec::<String>::new());
    let copy = |method| {
        let kynos::openapi::RefOr::Item(copy) =
            written(&document, "/stamped/referencing-head", method, "503")
        else {
            panic!("the covered {method:?} reference is replaced by a copy");
        };
        copy
    };
    let (get, head) = (
        copy(kynos::openapi::Method::Get),
        copy(kynos::openapi::Method::Head),
    );
    assert!(head.content.is_empty(), "the `HEAD` copy carries content");
    let mut expected = get;
    expected.content.clear();
    assert_eq!(
        head, expected,
        "the `HEAD` copy is its `GET`'s, less content"
    );
}

/// An extractor declaring its 200 as a `$ref` to `Report`, a component only
/// an edit adds, whose content a `Problems` placement does not reach.
struct Reporting;

impl kynos::extract::describe::Describe for Reporting {
    fn describe(operation: &mut kynos::router::operation::OperationCx<'_>) {
        operation.add_responses(&kynos::openapi::Responses::new().with_pattern(
            kynos::openapi::StatusPattern::Code(200),
            kynos::openapi::RefOr::Ref(kynos::openapi::Ref::response("Report")),
        ));
    }
}

impl<C: Sync> kynos::extract::FromRequestParts<C> for Reporting {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut kynos::http::Parts,
        context: &C,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        let _ = (parts, context);
        std::future::ready(Ok(Self))
    }
}

/// `referencing_head`, whose `GET` also declares `Reporting`'s 200.
#[kynos::get("/reporting-head", head)]
async fn reporting_head(checked: Referencing, report: Reporting) -> NoContent {
    let _ = (checked, report);
    NoContent
}

/// Filing a header by copying a covered `HEAD`'s reference is not an edit
/// of that `HEAD`: its other `$ref`, to a component an edit adds with
/// content no placement reaches, is still inlined without that content.
#[test]
fn a_heads_ref_beside_a_copied_one_is_inlined_without_content() {
    let document = Router::<()>::new()
        .mount(kynos::routes![referencing])
        .group(
            Group::<()>::new("/backed-off")
                .intercept(BackingOff)
                .mount(kynos::routes![reporting_head]),
        )
        .map_openapi(|document| {
            declaring_unavailable(unavailable_problem())(document);
            document.components.responses.insert(
                "Report".to_owned(),
                kynos::openapi::RefOr::Item(kynos::openapi::Response::with_content(
                    "the report",
                    "application/json",
                    kynos::openapi::MediaType::new(kynos::openapi::Schema::Bool(true)),
                )),
            );
        })
        .openapi()
        .expect("a describable router");

    let path = "/backed-off/reporting-head";
    assert_eq!(
        written(&document, path, kynos::openapi::Method::Get, "200"),
        kynos::openapi::RefOr::Ref(kynos::openapi::Ref::response("Report")),
        "the GET still refers"
    );
    let inlined = |status| {
        let kynos::openapi::RefOr::Item(response) =
            written(&document, path, kynos::openapi::Method::Head, status)
        else {
            panic!("the HEAD's {status} is inlined");
        };
        assert!(response.content.is_empty(), "{response:?}");
        response
    };
    assert_eq!(
        inlined("503").headers.keys().collect::<Vec<_>>(),
        vec!["X-Backoff"],
        "the copy filing wrote"
    );
    assert_eq!(inlined("200").description.as_deref(), Some("the report"));
}

/// Where every reference is covered but one operation's header differs from
/// another's under the same name, filing either on the component describes
/// the other operation wrongly, so the component stays bare and each
/// reference is replaced by a copy carrying its own.
#[test]
fn a_ref_every_referrer_covers_differently_is_copied_per_referrer() {
    let document = Router::<()>::new()
        .group(
            Group::<()>::new("/stamped")
                .intercept(Stamping)
                .mount(kynos::routes![referencing]),
        )
        .group(
            Group::<()>::new("/zoned")
                .intercept(Zoning)
                .mount(kynos::routes![referencing_too]),
        )
        .map_openapi(declaring_unavailable(unavailable_problem()))
        .openapi()
        .expect("a describable router");

    assert_eq!(unavailable_headers(&document), Vec::<String>::new());
    let stamp = |path: &str| {
        let operation = operation(&document, path);
        let header = |status: &str| {
            let Some(kynos::openapi::RefOr::Item(response)) =
                operation.responses.responses.get(status)
            else {
                panic!("{path} declares {status} in place");
            };
            response
                .headers
                .get("X-Stamp")
                .cloned()
                .unwrap_or_else(|| panic!("{path}'s {status} declares `X-Stamp`"))
        };
        let copied = header("503");
        assert_eq!(
            copied,
            header("204"),
            "{path}'s copy carries its own header"
        );
        copied
    };
    assert_ne!(
        stamp("/stamped/referencing"),
        stamp("/zoned/referencing-too")
    );
}

/// A field written onto every response under `Stamp`'s name, as a number.
#[derive(kynos::HeaderParams)]
struct Zone {
    /// Which zone answered.
    #[header(rename = "X-Stamp")]
    zone: u64,
}

/// Declares `Zone` on every response.
struct Zoning;

impl<C: Sync + 'static> kynos::middleware::Interceptor<C> for Zoning {
    type Reads = ();
    type Adds = Zone;
    type Short = std::convert::Infallible;

    const ADDS_ON: kynos::middleware::Placement = kynos::middleware::Placement::Every;

    async fn intercept(
        &self,
        request: kynos::http::Request,
        (): (),
        _: &C,
        next: kynos::middleware::Next<'_, C>,
    ) -> Result<kynos::middleware::Continued<Zone>, std::convert::Infallible> {
        Ok(next.run(request).await.with_headers(Zone { zone: 1 }))
    }
}

/// `Stamp`'s field, as a group spelling it in another case.
#[derive(kynos::HeaderParams)]
struct LowerStamp {
    /// Which deployment answered.
    #[header(rename = "x-stamp")]
    deployment: String,
}

/// Declares `LowerStamp` on every response, or on each success alone.
struct LowerStamping<const EVERY: bool>;

impl<C: Sync + 'static, const EVERY: bool> kynos::middleware::Interceptor<C>
    for LowerStamping<EVERY>
{
    type Reads = ();
    type Adds = LowerStamp;
    type Short = std::convert::Infallible;

    const ADDS_ON: kynos::middleware::Placement = if EVERY {
        kynos::middleware::Placement::Every
    } else {
        kynos::middleware::Placement::Success
    };

    async fn intercept(
        &self,
        request: kynos::http::Request,
        (): (),
        _: &C,
        next: kynos::middleware::Next<'_, C>,
    ) -> Result<kynos::middleware::Continued<LowerStamp>, std::convert::Infallible> {
        Ok(next.run(request).await.with_headers(LowerStamp {
            deployment: "eu-1".to_owned(),
        }))
    }
}

/// A response that already declares `X-Stamp`, as the handler sends it.
#[kynos::get("/self-stamped")]
async fn self_stamped() -> kynos::response::headers::WithHeaders<NoContent, Stamp> {
    kynos::response::headers::WithHeaders::new(
        NoContent,
        Stamp {
            deployment: "us-1".to_owned(),
        },
    )
}

/// A field name is case-insensitive (RFC 9110 section 5.1), so an
/// interceptor's field that the response already declares in another case
/// keeps that entry, and no second one joins it, when filed on the spot
/// (`Success`) or on the finished operation (`Every`).
#[test]
fn an_interceptors_field_declared_in_another_case_keeps_the_held_entry() {
    let router = || Router::<()>::new().mount(kynos::routes![self_stamped]);
    let answered = |document: kynos::Result<Document>| {
        let document = document.expect("a describable router");
        operation(&document, "/self-stamped").responses.responses["204"].clone()
    };
    let alone = answered(router().openapi());

    for (placement, under) in [
        (
            "Success",
            router().intercept(LowerStamping::<false>).openapi(),
        ),
        ("Every", router().intercept(LowerStamping::<true>).openapi()),
    ] {
        assert_eq!(answered(under), alone, "{placement}");
    }
}

/// As on an inline response, so on the component a `$ref` names: a field it
/// already declares in another case keeps that entry.
#[test]
fn a_ref_to_a_component_declaring_the_field_in_another_case_is_left_alone() {
    let mut held = unavailable_problem();
    held.headers.insert(
        "X-Stamp".to_owned(),
        kynos::openapi::RefOr::Item(kynos::openapi::Header::new(kynos::openapi::Schema::Bool(
            true,
        ))),
    );
    let document = Router::<()>::new()
        .intercept(LowerStamping::<true>)
        .mount(kynos::routes![referencing])
        .map_openapi(declaring_unavailable(held))
        .openapi()
        .expect("a describable router");

    assert_eq!(unavailable_headers(&document), vec!["X-Stamp"]);
    assert_eq!(
        written(
            &document,
            "/referencing",
            kynos::openapi::Method::Get,
            "503"
        ),
        unavailable()
    );
}

/// An edit that points the operation's reference elsewhere is the
/// application's account of that response, so neither component is touched.
#[test]
fn a_reference_an_edit_rewrote_is_left_alone() {
    let document = Router::<()>::new()
        .intercept(Stamping)
        .mount(kynos::routes![referencing])
        .map_openapi(declaring_unavailable(unavailable_problem()))
        .map_openapi(|document| {
            document.components.responses.insert(
                "Overloaded".to_owned(),
                kynos::openapi::RefOr::Item(unavailable_problem()),
            );
            let operation = document
                .paths
                .items
                .get_mut("/referencing")
                .and_then(|item| item.operation_mut(kynos::openapi::Method::Get))
                .expect("a described operation");
            operation.responses.responses.insert(
                "503".to_owned(),
                kynos::openapi::RefOr::Ref(kynos::openapi::Ref::response("Overloaded")),
            );
        })
        .openapi()
        .expect("a describable router");

    assert_eq!(unavailable_headers(&document), Vec::<String>::new());
    let Some(kynos::openapi::RefOr::Item(overloaded)) =
        document.components.responses.get("Overloaded")
    else {
        panic!("`Overloaded` is declared in place");
    };
    assert!(overloaded.headers.is_empty());
}

// --- Scope in the document's tags -------------------------------------------
//
// The same question again, on the axis the sections above do not reach. A tag
// is applied at four scopes -- `Router::tag`, `Group::tag`,
// `EndpointBuilder::tag`, and `tag = T` on the route attribute -- and
// `docs/routing.md` promises they "add rather than override". Each of them owes
// the document two things: the tag's *name* on every operation it covers, and
// the tag's *metadata* in the document's own `tags`. A name that arrives
// without its metadata is an operation filed under a heading no consumer can
// render, which the validator raises as `UndocumentedTag`; metadata that
// arrives without the name is a heading with nothing under it.
//
// Both halves are asserted for every scope, because a fix for one that forgets
// the other is a worse document than the silence it replaced.

/// A tag with metadata worth losing, so an assertion can tell a registered tag
/// from a bare name.
#[derive(kynos::Tag)]
#[tag(name = "users", description = "Managing user accounts")]
struct Users;

#[derive(kynos::Tag)]
#[tag(name = "ops", description = "Health and readiness")]
struct Ops;

#[derive(kynos::Tag)]
#[tag(name = "admin", description = "Restricted to staff")]
struct Admin;

/// Tagged on the attribute, which is the one scope no builder call supplies.
#[kynos::get("/tagged", tag = Users)]
async fn tagged() -> NoContent {
    NoContent
}

/// Tagged on the attribute, for the operation that sits under three scopes.
#[kynos::get("/suspension", tag = Admin)]
async fn suspension() -> NoContent {
    NoContent
}

/// A handler with no attribute, so only a builder can describe it.
async fn version() -> NoContent {
    NoContent
}

/// The `tags` of the one operation under `path`.
fn tags_on(document: &Document, path: &str) -> Vec<String> {
    operation(document, path).tags
}

/// The document's own metadata for `name`, if it declares any.
fn documented(document: &Document, name: &str) -> Option<kynos::openapi::Tag> {
    document.tags.iter().find(|tag| tag.name == name).cloned()
}

/// Every tag name an operation carries that the document never documents.
fn undocumented_tags(router: &Router<()>) -> Vec<String> {
    router
        .validate()
        .expect("a describable router")
        .into_iter()
        .filter_map(|violation| match violation.error {
            RouterError::Spec(kynos::openapi::SpecError::UndocumentedTag { name }) => Some(name),
            _ => None,
        })
        .collect()
}

/// The innermost scope reaches the operation it is written on.
///
/// The attribute is the only scope that is a fact about the operation rather
/// than about what encloses it, so nothing in the router can supply it and
/// nothing else in the suite would notice it going missing.
#[test]
fn a_route_attribute_tag_reaches_the_operation() {
    let document = Router::<()>::new()
        .mount(kynos::routes![tagged])
        .openapi()
        .expect("a describable router");

    assert_eq!(tags_on(&document, "/tagged"), ["users"]);
}

/// And it registers the metadata that makes the name mean something.
///
/// The name alone would group the operation under a heading the document never
/// describes. `#[derive(Tag)]` is what carries the description, so the scope
/// that names the type is the scope that owes the document its metadata.
#[test]
fn a_route_attribute_tag_documents_itself_in_the_document_tags() {
    let document = Router::<()>::new()
        .mount(kynos::routes![tagged])
        .openapi()
        .expect("a describable router");

    let users = documented(&document, "users").expect("`users` in the document `tags`");
    assert_eq!(users.description.as_deref(), Some("Managing user accounts"));
    assert_eq!(document.tags.len(), 1, "{:?}", document.tags);
}

/// The control against the half-fix.
///
/// Wiring the attribute's tag onto the operation without registering its
/// metadata turns a silent drop into a warning on every operation carrying one
/// — a strictly worse document than the one that dropped the tag. This is the
/// only assertion in the workspace that would notice, and it is green both
/// before the fix (nothing is tagged) and after (everything tagged is
/// documented), which is what makes it a control rather than a red test.
#[test]
fn a_route_attribute_tag_raises_no_undocumented_tag_violation() {
    let router = Router::<()>::new().mount(kynos::routes![tagged]);

    let undocumented = undocumented_tags(&router);
    assert!(undocumented.is_empty(), "{undocumented:?}");
}

/// The endpoint scope owes the same two things: the operation names the tag,
/// and the document `tags` declares it with its description.
///
/// `EndpointBuilder::tag` registers the tag's metadata as well as its name, so
/// a router that never repeats the tag itself still declares the heading it
/// groups the operation under.
#[test]
fn an_endpoint_builder_tag_documents_itself_in_the_document_tags() {
    let endpoint = EndpointBuilder::new(
        kynos::openapi::Method::Get,
        kynos::openapi::PathTemplate::parse("/version").expect("valid path"),
        version,
    )
    .tag::<Ops>();

    let router = Router::<()>::new().mount(endpoint);
    let document = router.openapi().expect("a describable router");

    assert_eq!(tags_on(&document, "/version"), ["ops"]);
    let ops = documented(&document, "ops").expect("`ops` in the document `tags`");
    assert_eq!(ops.description.as_deref(), Some("Health and readiness"));

    let undocumented = undocumented_tags(&router);
    assert!(undocumented.is_empty(), "{undocumented:?}");
}

/// Three scopes over one operation: its own tag, then each enclosing scope
/// outermost first.
///
/// The order is the contract a generator reads, since most consumers bucket an
/// operation by `tags[0]`. An operation that tags itself therefore wins its own
/// primary bucket over a blanket `Router::tag` — which is the whole of the
/// guarantee, and is why the sibling case below exists to say what happens when
/// it does not.
#[test]
fn an_operation_lists_its_own_tag_first_then_each_enclosing_scope_outermost_first() {
    let document = Router::<()>::new()
        .tag::<Ops>()
        .group(
            Group::<()>::new("/admin")
                .tag::<Users>()
                .mount(kynos::routes![suspension]),
        )
        .openapi()
        .expect("a describable router");

    assert_eq!(
        tags_on(&document, "/admin/suspension"),
        ["admin", "ops", "users"]
    );

    // Each scope's metadata, the router's and the group's as well as the
    // operation's own, and nothing beside them.
    for (name, description) in [
        ("admin", "Restricted to staff"),
        ("ops", "Health and readiness"),
        ("users", "Managing user accounts"),
    ] {
        let tag = documented(&document, name).unwrap_or_else(|| panic!("`{name}` documented"));
        assert_eq!(tag.description.as_deref(), Some(description), "{name}");
    }
    assert_eq!(document.tags.len(), 3, "{:?}", document.tags);
}

/// An operation with no tag of its own is filed under its *outermost*
/// enclosing scope.
///
/// The other half of the rule, and the half a reader is most likely to guess
/// wrong: `describe` walks `self.tags` before `mounted.tags`, so the router's
/// blanket tag precedes the group's more specific one. A consumer bucketing by
/// `tags[0]` files this operation under `ops` rather than under `users`.
///
/// Pinned rather than merely written down, because "the most specific claim
/// wins" is the intuitive rule and is not this one. Changing the order would
/// move the primary bucket of every operation that does not tag itself, which
/// is a document change no other assertion here would see.
#[test]
fn an_operation_with_no_tag_of_its_own_lists_its_enclosing_scopes_outermost_first() {
    let document = Router::<()>::new()
        .tag::<Ops>()
        .group(
            Group::<()>::new("/v2")
                .tag::<Users>()
                .mount(kynos::routes![alpha]),
        )
        .openapi()
        .expect("a describable router");

    assert_eq!(tags_on(&document, "/v2/alpha"), ["ops", "users"]);
}

/// One name declared at two scopes is one entry, in both places it appears.
///
/// `tags` is a set spelled as an array, and the document's `tags` keeps one
/// copy of a description however many scopes repeat it. Green before and
/// after: the fix must not turn a tag repeated at an enclosing scope into a
/// duplicate.
#[test]
fn a_tag_named_at_two_scopes_appears_once() {
    let document = Router::<()>::new()
        .group(
            Group::<()>::new("/v1")
                .tag::<Users>()
                .mount(kynos::routes![tagged]),
        )
        .openapi()
        .expect("a describable router");

    assert_eq!(tags_on(&document, "/v1/tagged"), ["users"]);
    assert_eq!(
        document
            .tags
            .iter()
            .filter(|tag| tag.name == "users")
            .count(),
        1,
        "{:?}",
        document.tags
    );
}

/// A tag named at two *enclosing* scopes survives in the outermost one's slot.
///
/// `a_tag_named_at_two_scopes_appears_once` above pairs the attribute with a
/// group, which is the one pair where "innermost" and "first scope to name it"
/// agree — so it cannot tell the rule from its opposite, and a stale claim that
/// the innermost position wins survived beside it. This pair can tell them
/// apart: the router names `Users` before the group does, and `add_tag` keeps
/// the first insertion, so `users` sits in the router's slot.
///
/// `Ops` between the two slots is what makes the difference observable. Without
/// it both readings emit `["users"]`; with it, keeping the group's instance
/// instead would emit `["ops", "users"]` and move the primary bucket.
#[test]
fn a_tag_named_at_two_enclosing_scopes_survives_at_the_outermost_of_them() {
    let document = Router::<()>::new()
        .tag::<Users>()
        .tag::<Ops>()
        .group(
            Group::<()>::new("/v3")
                .tag::<Users>()
                .mount(kynos::routes![alpha]),
        )
        .openapi()
        .expect("a describable router");

    assert_eq!(tags_on(&document, "/v3/alpha"), ["users", "ops"]);
}

/// A second type claiming `users` with other metadata, which the document
/// cannot hold beside [`Users`]: operations name a tag by its name alone.
#[derive(kynos::Tag)]
#[tag(name = "users", description = "Account holders, as billing sees them")]
struct BillingUsers;

/// A second type claiming `users` with metadata identical to [`Users`]'s.
#[derive(kynos::Tag)]
#[tag(name = "users", description = "Managing user accounts")]
struct SameUsers;

/// Two types describing one name differently is a router `build` refuses.
///
/// Keeping either description would publish the other type's operations under
/// a heading their own type never wrote.
#[test]
fn two_tag_types_describing_one_name_differently_are_refused_by_build() {
    let router = Router::<()>::new().tag::<Users>().group(
        Group::<()>::new("/billing")
            .tag::<BillingUsers>()
            .mount(kynos::routes![alpha]),
    );

    let Err(kynos::Error::Invalid { violations }) = router.build(()) else {
        panic!("two descriptions of `users` must be refused");
    };
    assert!(
        violations.iter().any(|violation| matches!(
            &violation.error,
            RouterError::Spec(kynos::openapi::SpecError::DuplicateTag { name }) if name == "users"
        )),
        "{violations:?}"
    );
}

/// `validate` reports the same refusal `build` makes, so a test that checks a
/// router without serving it sees it too.
#[test]
fn two_tag_types_describing_one_name_differently_are_a_validation_error() {
    let violations = Router::<()>::new()
        .tag::<Users>()
        .tag::<BillingUsers>()
        .mount(kynos::routes![alpha])
        .validate()
        .expect("a describable router");

    assert!(
        violations.iter().any(|violation| {
            violation.severity == kynos::openapi::Severity::Error
                && matches!(
                    &violation.error,
                    RouterError::Spec(kynos::openapi::SpecError::DuplicateTag { name })
                        if name == "users"
                )
        }),
        "{violations:?}"
    );
}

/// Two types whose metadata is identical describe one tag, and the document
/// says so once: nothing is lost, so nothing is refused.
#[test]
fn two_tag_types_describing_one_name_identically_appear_once() {
    let document = Router::<()>::new()
        .tag::<Users>()
        .tag::<SameUsers>()
        .mount(kynos::routes![alpha])
        .openapi()
        .expect("a describable router");

    assert_eq!(tags_on(&document, "/alpha"), ["users"]);
    assert_eq!(document.tags.len(), 1, "{:?}", document.tags);
}

/// The control for all of the above: naming no tag declares none.
///
/// Without it every assertion here would pass against an implementation that
/// tagged every operation with everything it had ever seen.
#[test]
fn no_tag_is_declared_when_none_is_named() {
    let document = Router::<()>::new()
        .mount(kynos::routes![alpha])
        .openapi()
        .expect("a describable router");

    assert_eq!(tags_on(&document, "/alpha"), [] as [String; 0]);
    assert!(document.tags.is_empty(), "{:?}", document.tags);
}

// --- Scope in a status two contributors reach -------------------------------
//
// `Handler::describe` contributes each argument's rejection before the return
// type's responses, and a status keys exactly one response. Where an extractor
// and the handler's error type both name one, the entry filed there is what
// every client is told about a status that carries *both* — so it publishes the
// types both halves can put on the wire, rather than whichever half was
// contributed first.

/// What `/reviews/{id}` captures. The capture that may fail to deserialize is
/// what makes `PathRejection`'s 400 reach the operation.
#[derive(Schema, PathParams)]
struct ReviewPath {
    #[allow(dead_code)]
    id: u64,
}

/// A failure answering with the status the capture's rejection already claims.
#[derive(Debug, thiserror::Error, ApiError)]
enum ReviewError {
    #[error("the review says nothing")]
    #[problem(
        status = 400,
        type = "https://errors.example.com/empty-review",
        title = "Empty review"
    )]
    Empty,
}

/// One operation, two contributors to one status.
#[kynos::get("/reviews/{id}")]
async fn review(Path(path): Path<ReviewPath>) -> Result<NoContent, ReviewError> {
    let _ = path;
    Err(ReviewError::Empty)
}

/// The problem schema declared on `status`, as JSON.
fn declared_problem(operation: &kynos::openapi::Operation, status: &str) -> serde_json::Value {
    let kynos::openapi::RefOr::Item(response) = operation
        .responses
        .responses
        .get(status)
        .unwrap_or_else(|| panic!("{status} is described"))
    else {
        panic!("{status} is described as a `$ref`");
    };

    serde_json::to_value(response).expect("a response serializes")
}

/// Every type URI a branch of `schema` constrains a problem's `type` to.
fn published(schema: &serde_json::Value) -> Vec<String> {
    let branches = schema["oneOf"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![schema.clone()]);

    branches
        .iter()
        .filter_map(|branch| branch["allOf"][1]["properties"]["type"]["const"].as_str())
        .map(ToOwned::to_owned)
        .collect()
}

/// A status an extractor and a handler error type share publishes both.
///
/// The 400 a `Path<T>` capture produces carries `about:blank`; the 400 this
/// handler returns carries the type its declaration named. Both are observable
/// on this operation, so both are declared — publishing one of them makes the
/// document wrong about the other, whichever way round it is dropped.
#[test]
fn a_status_an_extractor_and_an_error_type_share_publishes_both_types() {
    let document = Router::<()>::new()
        .mount(kynos::routes![review])
        .openapi()
        .expect("a describable router");
    let schema = declared_problem(&operation(&document, "/reviews/{id}"), "400")
        ["content"]["application/problem+json"]["schema"]
        .clone();

    assert_eq!(
        published(&schema),
        vec![
            "about:blank".to_owned(),
            "https://errors.example.com/empty-review".to_owned(),
        ],
        "{schema}"
    );
}

/// And says what each of them means, rather than what the first one meant.
///
/// The description is prose and under no exactly-one rule, so it joins the two
/// the way a shared status already joins the summaries of the variants
/// answering with it.
#[test]
fn a_shared_status_describes_both_halves_of_what_it_publishes() {
    let document = Router::<()>::new()
        .mount(kynos::routes![review])
        .openapi()
        .expect("a describable router");
    let response = declared_problem(&operation(&document, "/reviews/{id}"), "400");

    assert_eq!(
        response["description"],
        serde_json::json!("Bad Request; Empty review"),
        "{response}"
    );
}

/// The 403 an enum writes the description of, its two variants in one order.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/", describe(403 = "The request's origin is not allowed"))]
#[allow(dead_code)]
enum OriginRefused {
    #[error("cross-origin request rejected")]
    #[problem(status = 403, title = "Cross-origin request rejected")]
    CrossOrigin,

    #[error("malformed Origin header")]
    #[problem(status = 403, title = "Malformed Origin header")]
    Malformed,

    #[error("no such origin")]
    #[problem(status = 404, title = "Unknown origin")]
    Unknown,
}

/// [`OriginRefused`] with its 403 variants the other way round.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/", describe(403 = "The request's origin is not allowed"))]
#[allow(dead_code)]
enum OriginRefusedReordered {
    #[error("malformed Origin header")]
    #[problem(status = 403, title = "Malformed Origin header")]
    Malformed,

    #[error("cross-origin request rejected")]
    #[problem(status = 403, title = "Cross-origin request rejected")]
    CrossOrigin,
}

/// An enum holding [`OriginRefused`] beside a 403 of its own, and writing
/// the description of a status only the held error answers with.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/", describe(403 = "The request is not allowed", 404 = "No such origin is registered"))]
#[allow(dead_code)]
enum GatewayRefused {
    #[error("the gateway is closed")]
    #[problem(status = 403, title = "Gateway closed")]
    Closed,

    #[error(transparent)]
    Origin(OriginRefused),
}

/// A subset of [`OriginRefused`] keeping one of its 403 variants.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(subset_of = OriginRefused)]
#[allow(dead_code)]
enum OnlyCrossOrigin {
    #[error("cross-origin request rejected")]
    CrossOrigin,
}

/// The responses `E` declares, as JSON keyed by status.
fn responses_of<E: kynos::response::Responses>() -> serde_json::Value {
    let mut registry = kynos::schema::registry::Registry::default();
    serde_json::to_value(E::responses(&mut registry)).expect("responses serialize")
}

/// An enum's `describe` replaces the titles its variants' declarations would
/// join, so the description no longer depends on the order they are written
/// in; each variant's title still labels its branch, and a status it does not
/// name keeps the joined one.
#[test]
fn a_written_description_replaces_the_joined_titles_in_any_order() {
    let responses = responses_of::<OriginRefused>();
    let reordered = responses_of::<OriginRefusedReordered>();

    for described in [&responses["403"], &reordered["403"]] {
        assert_eq!(
            described["description"],
            serde_json::json!("The request's origin is not allowed"),
            "{described}"
        );
    }
    let mut titles: Vec<&str> =
        responses["403"]["content"]["application/problem+json"]["schema"]["oneOf"]
            .as_array()
            .expect("two types are a `oneOf`")
            .iter()
            .filter_map(|branch| branch["title"].as_str())
            .collect();
    titles.sort_unstable();
    assert_eq!(
        titles,
        ["Cross-origin request rejected", "Malformed Origin header"]
    );
    assert_eq!(
        responses["404"]["description"],
        serde_json::json!("Unknown origin")
    );
}

/// What an enum writes is what the whole enum says of the status: it replaces
/// the description a transparent variant's held error joins to its own, and
/// describes a status only that held error answers with. The held error's
/// branches still reach the schema, each under its title: a lone one keeps
/// the title its description said, as the enum's text no longer says it.
#[test]
fn a_written_description_covers_what_a_transparent_variant_answers() {
    let responses = responses_of::<GatewayRefused>();

    assert_eq!(
        responses["403"]["description"],
        serde_json::json!("The request is not allowed")
    );
    let schema = &responses["403"]["content"]["application/problem+json"]["schema"];
    assert_eq!(published(schema).len(), 3, "{}", responses["403"]);
    let mut titles: Vec<&str> = schema["oneOf"]
        .as_array()
        .expect("three types are a `oneOf`")
        .iter()
        .filter_map(|branch| branch["title"].as_str())
        .collect();
    titles.sort_unstable();
    assert_eq!(
        titles,
        [
            "Cross-origin request rejected",
            "Gateway closed",
            "Malformed Origin header"
        ]
    );
    let unknown = &responses["404"];
    assert_eq!(
        unknown["description"],
        serde_json::json!("No such origin is registered")
    );
    assert_eq!(
        unknown["content"]["application/problem+json"]["schema"]["title"],
        serde_json::json!("Unknown origin"),
        "{unknown}"
    );
}

/// A subset is described as the wider enum describes the variants it keeps,
/// so the wider enum's written description reaches it; and a lone branch keeps
/// its title, which the description no longer says.
#[test]
fn a_subset_is_described_by_the_wider_enums_written_description() {
    let responses = responses_of::<OnlyCrossOrigin>();
    let described = &responses["403"];

    assert_eq!(
        described["description"],
        serde_json::json!("The request's origin is not allowed")
    );
    assert_eq!(
        described["content"]["application/problem+json"]["schema"]["title"],
        serde_json::json!("Cross-origin request rejected"),
        "{described}"
    );
    assert!(responses.get("404").is_none(), "{responses}");
}

/// A failure answering with the capture's 400, whose enum writes the
/// description of it.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(describe(400 = "The review cannot be published"))]
enum PublishError {
    #[error("the review says nothing")]
    #[problem(
        status = 400,
        type = "https://errors.example.com/empty-review",
        title = "Empty review"
    )]
    Empty,
}

/// One operation, the capture's rejection and a described enum on one status.
#[kynos::get("/published/{id}")]
async fn publish_review(Path(path): Path<ReviewPath>) -> Result<NoContent, PublishError> {
    let _ = path;
    Err(PublishError::Empty)
}

/// An enum's written description is that enum's half of a status another
/// contributor shares, joined as a composed one is: it says what the enum's
/// failures mean, and says nothing for the extractor's, so neither replaces
/// the other.
#[test]
fn a_written_description_joins_another_contributors_on_one_operation() {
    let document = Router::<()>::new()
        .mount(kynos::routes![publish_review])
        .openapi()
        .expect("a describable router");
    let response = declared_problem(&operation(&document, "/published/{id}"), "400");

    assert_eq!(
        response["description"],
        serde_json::json!("Bad Request; The review cannot be published"),
        "{response}"
    );
}

/// The field a turned-away client waits on.
#[derive(Debug, kynos::HeaderParams)]
struct RetryAfter {
    #[header(rename = "Retry-After")]
    retry_after: u64,
}

/// Why admission turned a request away: a 503 sending `Retry-After`, and a
/// 429 that does not.
#[derive(Debug, thiserror::Error, ApiError)]
#[allow(dead_code)]
enum AdmissionRefused {
    #[error("the service is draining")]
    #[problem(status = 503)]
    Draining(#[problem(headers)] RetryAfter),

    #[error("too many requests")]
    #[problem(status = 429)]
    Throttled,
}

/// An extractor whose rejection is contributed before the handler's error.
struct Admitted;

impl kynos::extract::describe::Describe for Admitted {
    fn describe(operation: &mut kynos::router::operation::OperationCx<'_>) {
        let _ = operation;
    }
}

impl<C: Sync> kynos::extract::FromRequestParts<C> for Admitted {
    type Rejection = AdmissionRefused;

    fn from_request_parts(
        parts: &mut kynos::http::Parts,
        context: &C,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        let _ = (parts, context);
        std::future::ready(Ok(Self))
    }
}

/// The handler's failures, the other way round: a 429 sending `Retry-After`,
/// and a 503 that does not.
#[derive(Debug, thiserror::Error, ApiError)]
#[allow(dead_code)]
enum UploadError {
    #[error("the upload quota is spent")]
    #[problem(status = 429)]
    Quota(#[problem(headers)] RetryAfter),

    #[error("storage is offline")]
    #[problem(status = 503)]
    Offline,
}

/// One operation, two contributors to each of two statuses.
#[kynos::get("/uploads")]
async fn upload(admitted: Admitted) -> Result<NoContent, UploadError> {
    let _ = admitted;
    Err(UploadError::Offline)
}

/// A status two contributors reach declares the headers either sends there,
/// required only where both send them.
///
/// The 429 the handler sends carries `Retry-After` although the rejection
/// contributed first does not, so the field is declared; the 503 the rejection
/// sends carries it and the handler's does not, so it is not required.
#[test]
fn a_shared_status_declares_the_headers_either_contributor_sends() {
    let document = Router::<()>::new()
        .mount(kynos::routes![upload])
        .openapi()
        .expect("a describable router");
    let operation = operation(&document, "/uploads");

    for status in ["429", "503"] {
        let response = declared_problem(&operation, status);
        let field = &response["headers"]["Retry-After"];
        assert!(field.is_object(), "{status}: {response}");
        assert_eq!(field.get("required"), None, "{status}: {response}");
    }
}

/// What `/drafts` reads: any body, so the extractor's rejection is reached.
#[cfg(feature = "server")]
#[derive(serde::Deserialize, Schema)]
struct Draft {
    #[allow(dead_code)]
    text: String,
}

/// A failure answering 408 for a reason of the handler's own, after a 409.
#[cfg(feature = "server")]
#[derive(Debug, thiserror::Error, ApiError)]
#[allow(dead_code)]
enum DraftRefused {
    #[error("the draft was edited elsewhere")]
    #[problem(status = 409, title = "Draft edited elsewhere")]
    Conflict,

    #[error("the draft's upstream store timed out")]
    #[problem(
        status = 408,
        type = "https://errors.example.com/draft-store",
        title = "Draft store timed out"
    )]
    StoreTimedOut,
}

/// One operation reading a body, whose own error type declares a 408.
#[cfg(feature = "server")]
#[kynos::post("/drafts")]
async fn draft(
    kynos::extract::body::json::Json(draft): kynos::extract::body::json::Json<Draft>,
) -> Result<NoContent, DraftRefused> {
    let _ = draft;
    Err(DraftRefused::Conflict)
}

/// A 408 the operation declares itself is published as it wrote it: the
/// stalled body's 408 joins its schema, never its description or its place.
///
/// Every operation reading a body answers a stalled one 408, so the stall is
/// a contributor to a status the application already describes, and the
/// application's words and order are what its document should read.
#[cfg(feature = "server")]
#[test]
fn a_408_the_operation_declares_keeps_its_description_and_place_beside_the_stall() {
    let document = Router::<()>::new()
        .mount(kynos::routes![draft])
        .openapi()
        .expect("a describable router");
    let operation = operation(&document, "/drafts");

    let response = declared_problem(&operation, "408");
    assert_eq!(
        response["description"],
        serde_json::json!("Draft store timed out"),
        "{response}"
    );
    // The stall's `about:blank` beside the handler's own type.
    let mut types = published(&response["content"]["application/problem+json"]["schema"]);
    types.sort();
    assert_eq!(
        types,
        ["about:blank", "https://errors.example.com/draft-store"],
        "{response}"
    );

    let statuses: Vec<&str> = operation
        .responses
        .responses
        .keys()
        .map(String::as_str)
        .collect();
    let at = |status: &str| statuses.iter().position(|key| *key == status);
    assert!(at("409") < at("408"), "{statuses:?}");
}

/// A router built for a server with no idle timer declares no stall: the
/// operation's own 408 publishes its type alone, and an operation with none
/// declares no 408 at all.
#[cfg(feature = "server")]
#[test]
fn a_router_declaring_no_stall_leaves_every_408_to_the_application() {
    #[kynos::post("/notes")]
    async fn note(
        kynos::extract::body::text::Text(note): kynos::extract::body::text::Text,
    ) -> NoContent {
        let _ = note;
        NoContent
    }

    let document = Router::<()>::new()
        .declare_body_stall(false)
        .mount(kynos::routes![draft, note])
        .openapi()
        .expect("a describable router");

    let response = declared_problem(&operation(&document, "/drafts"), "408");
    assert_eq!(
        published(&response["content"]["application/problem+json"]["schema"]),
        ["https://errors.example.com/draft-store"],
        "{response}"
    );
    assert!(
        !operation(&document, "/notes")
            .responses
            .responses
            .contains_key("408"),
        "an operation with no 408 of its own declares none"
    );
}

/// An optional body is read by the same extractor as a required one, so it
/// answers a stall with the same 408 and declares it as the router says.
#[cfg(feature = "server")]
#[test]
fn an_optional_body_declares_the_stall_as_the_router_says() {
    #[kynos::post("/maybe")]
    async fn maybe(draft: Option<kynos::extract::body::json::Json<Draft>>) -> NoContent {
        let _ = draft.map(|kynos::extract::body::json::Json(draft)| draft);
        NoContent
    }

    let declares = |router: Router<()>| {
        let document = router
            .mount(kynos::routes![maybe])
            .openapi()
            .expect("a describable router");
        operation(&document, "/maybe")
            .responses
            .responses
            .contains_key("408")
    };
    assert!(declares(Router::new()));
    assert!(!declares(Router::new().declare_body_stall(false)));
}

/// A hand-written extractor reading through `Json`, which carries a stall
/// through as `BodyRejection::Stalled`'s 408.
#[cfg(feature = "server")]
struct Relayed<const READS: bool>;

#[cfg(feature = "server")]
impl<const READS: bool> kynos::extract::describe::Describe for Relayed<READS> {
    fn describe(operation: &mut kynos::router::operation::OperationCx<'_>) {
        let body = kynos::openapi::RequestBody::json(kynos::openapi::Schema::any());
        if READS {
            operation.read_request_body(body);
        } else {
            operation.set_request_body(body);
        }
    }
}

#[cfg(feature = "server")]
impl<C: Sync, const READS: bool> kynos::extract::FromRequest<C> for Relayed<READS> {
    type Rejection = kynos::error::rejection::BodyRejection;

    async fn from_request(
        parts: &mut kynos::http::Parts,
        body: kynos::http::body::Body,
        context: &C,
    ) -> Result<Self, Self::Rejection> {
        let kynos::extract::body::json::Json(draft) = <kynos::extract::body::json::Json<Draft> as kynos::extract::FromRequest<C>>::from_request(parts, body, context).await?;
        let _ = draft;
        Ok(Self)
    }
}

/// A hand-written extractor declares the stall's 408 only by saying, through
/// `read_request_body`, that its rejection carries one: `set_request_body`
/// is for a body whose stall it answers otherwise.
#[cfg(feature = "server")]
#[test]
fn a_hand_written_extractor_declares_the_stall_through_read_request_body() {
    #[kynos::post("/read")]
    async fn read(relayed: Relayed<true>) -> NoContent {
        let _ = relayed;
        NoContent
    }

    #[kynos::post("/set")]
    async fn set(relayed: Relayed<false>) -> NoContent {
        let _ = relayed;
        NoContent
    }

    let document = Router::<()>::new()
        .mount(kynos::routes![read, set])
        .openapi()
        .expect("a describable router");
    let declares = |path| {
        operation(&document, path)
            .responses
            .responses
            .contains_key("408")
    };
    assert!(declares("/read"));
    assert!(!declares("/set"));
}

// --- Scope in what a 403 publishes ------------------------------------------
//
// `AuthRejection::forbidden_as` puts an application's own problem type on a 403
// at run time. `Scopes::FORBIDDEN_TYPE` is the half a document assembled from
// types can read: a scope set names the URI its refusal may carry, and the
// operation's declared 403 narrows to a choice between that URI and
// `about:blank` — never to the URI alone, because `AuthRejection::forbidden()`
// stays available to every authorizer.
//
// A scope set naming none, and an argument naming no scope set at all, declare
// the shared component. That is the widest thing declarable rather than a gap:
// an authorizer under either may still put any URI on the wire.

/// What a verified token yields.
struct Claims;

/// Refuses everything, because nothing here runs it: the assertions below read
/// the *document*, and an authenticator is unreachable while one is built —
/// which is the whole reason `FORBIDDEN_TYPE` is a const on the scope set.
struct Tokens;

impl<C: Sync, P: kynos::security::Scope>
    kynos::security::Authenticator<kynos::security::schemes::Bearer<Claims, P>, C> for Tokens
{
    type Error = kynos::error::rejection::AuthRejection;

    fn authenticate(
        &self,
        presented: kynos::security::carrier::presented::Presented<
            kynos::security::carrier::BearerToken,
        >,
        head: kynos::security::Head<'_>,
        context: &C,
    ) -> impl Future<Output = Result<Claims, kynos::error::rejection::AuthRejection>> {
        let _ = (presented, head, context);
        std::future::ready(Err(
            kynos::error::rejection::AuthRejection::unauthenticated(),
        ))
    }
}

impl<C: Sync> kynos::security::Authorizer<Granted, C, Grant> for Tokens {
    fn authorize(
        &self,
        credential: &Claims,
        scopes: &[Grant],
        context: &C,
    ) -> impl Future<Output = Result<(), kynos::error::rejection::AuthRejection>> {
        let _ = (credential, scopes, context);
        std::future::ready(Err(kynos::error::rejection::AuthRejection::forbidden_as(
            INSUFFICIENT_SCOPE,
        )))
    }
}

/// The application context the guarded operations below describe against.
struct Guarded;

impl<P: kynos::security::Scope>
    kynos::security::Authenticates<kynos::security::schemes::Bearer<Claims, P>> for Guarded
where
    Tokens: kynos::security::Authorizer<kynos::security::schemes::Bearer<Claims, P>, Self, P>,
{
    type Authenticator = Tokens;

    fn authenticator(&self) -> &Self::Authenticator {
        &Tokens
    }
}

/// The refusal `Staff` names, and the one `Tokens` publishes.
const INSUFFICIENT_SCOPE: &str = "https://errors.example.com/insufficient-scope";

/// The scopes the operations below demand.
#[derive(Clone, Copy)]
enum Grant {
    Admin,
    ReadReports,
}

impl kynos::security::Scope for Grant {
    fn name(&self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::ReadReports => "reports:read",
        }
    }
}

/// A bearer token whose operations may demand a `Grant`.
type Granted = kynos::security::schemes::Bearer<Claims, Grant>;

/// A scope set that names the refusal it can produce.
struct Staff;

impl kynos::security::auth::Scopes for Staff {
    type Scope = Grant;
    const REQUIRED: &'static [Grant] = &[Grant::Admin];
    const FORBIDDEN_TYPE: Option<&'static str> = Some(INSUFFICIENT_SCOPE);
}

/// A scope set that names none, which is every one written before the const
/// existed.
struct ReadReports;

impl kynos::security::auth::Scopes for ReadReports {
    type Scope = Grant;
    const REQUIRED: &'static [Grant] = &[Grant::ReadReports];
}

#[kynos::get("/admin/audit")]
async fn audit(caller: kynos::security::auth::Scoped<Granted, Staff>) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

#[kynos::get("/reports")]
async fn reports(caller: kynos::security::auth::Scoped<Granted, ReadReports>) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

#[kynos::get("/me")]
async fn me(
    caller: kynos::security::auth::Auth<kynos::security::schemes::Bearer<Claims>>,
) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

/// A failure of the handler's own, answering with the status the guard already
/// declares.
#[derive(Debug, thiserror::Error, ApiError)]
enum AuditError {
    #[error("that record is sealed")]
    #[problem(
        status = 403,
        type = "https://errors.example.com/record-sealed",
        title = "Record sealed"
    )]
    Sealed,
}

/// A guard beside the extractors it precedes.
#[kynos::get("/reviews/{id}/audit")]
async fn audited_review(
    caller: kynos::security::auth::Auth<kynos::security::schemes::Bearer<Claims>>,
    Path(path): Path<ReviewPath>,
) -> NoContent {
    let _ = (caller.into_inner(), path);
    NoContent
}

#[kynos::get("/admin/sealed")]
async fn sealed(
    caller: kynos::security::auth::Scoped<Granted, Staff>,
) -> Result<NoContent, AuditError> {
    let _ = caller.into_inner();
    Err(AuditError::Sealed)
}

/// The schema declared for `status` on `path`, as JSON.
fn declared_problem_schema(document: &Document, path: &str, status: &str) -> serde_json::Value {
    declared_problem(&operation(document, path), status)["content"]
        ["application/problem+json"]["schema"]
        .clone()
}

/// The document the guarded operations emit.
fn guarded_document() -> Document {
    Router::<Guarded>::new()
        .mount(kynos::routes![audit, reports, me, sealed, audited_review])
        .openapi()
        .expect("a describable router")
}

/// The guard's slot is described like any argument's: its whole `security`
/// list, once, beside what the extractors after it declare.
///
/// The guarded handler implementations are separate from the unguarded ones,
/// so one that forgot to describe its guard would serve a credential check the
/// document never mentions.
#[test]
fn a_guard_before_other_arguments_declares_its_security_once() {
    let operation = operation(&guarded_document(), "/reviews/{id}/audit");

    let demanded: Vec<Vec<String>> = operation
        .security
        .as_deref()
        .expect("the guard's requirement")
        .iter()
        .map(|requirement| requirement.0.keys().cloned().collect())
        .collect();
    assert_eq!(demanded, vec![vec!["Bearer".to_owned()]]);

    assert_eq!(operation.parameters.len(), 1, "{:?}", operation.parameters);
    for status in ["400", "401", "403"] {
        assert!(
            operation.responses.responses.contains_key(status),
            "{status} is missing"
        );
    }
}

/// A scope set naming a type declares that type *and* `about:blank`.
///
/// Both, and this is the whole soundness argument: an authorizer refusing a
/// `Scoped<S, Staff>` may answer `AuthRejection::forbidden_as(INSUFFICIENT_SCOPE)`
/// or the plain `AuthRejection::forbidden()`, and both bodies reach a client of
/// this operation. Narrowing to the named URI alone would declare less than the
/// operation sends, which is the one direction `emitted ⊇ observable` forbids —
/// and it is a failure no document validator would report, because a document
/// that under-declares still validates.
#[test]
fn a_scope_set_naming_a_forbidden_type_declares_it_beside_about_blank() {
    let schema = declared_problem_schema(&guarded_document(), "/admin/audit", "403");

    assert_eq!(
        published(&schema),
        vec!["about:blank".to_owned(), INSUFFICIENT_SCOPE.to_owned(),],
        "{schema}"
    );
}

/// A scope set naming none declares the shared component, as it always has.
///
/// Not `about:blank`, which would be the intuitive reading and is unsound: an
/// authorizer under a scope set that named no type may still reach
/// `forbidden_as` with a URI of its own, and only a schema every problem
/// document satisfies is true of that. The const is opt-in precisely because
/// naming one is the promise that makes the narrowing honest.
#[test]
fn a_scope_set_naming_no_forbidden_type_declares_what_it_always_did() {
    let schema = declared_problem_schema(&guarded_document(), "/reports", "403");

    assert_eq!(
        schema["$ref"],
        serde_json::json!("#/components/schemas/Problem"),
        "{schema}"
    );
    assert!(published(&schema).is_empty(), "{schema}");
}

/// `Auth<S>` names no scope set, so its 403 has nothing to narrow to.
///
/// The seam is on `Scopes` rather than on `SecurityScheme` deliberately: a URI
/// hung on the scheme would pin one name to every check made under it. `Auth`
/// is the argument that pays for that choice, and this pins what it pays.
#[test]
fn an_unscoped_guard_declares_the_shared_component_for_its_403() {
    let schema = declared_problem_schema(&guarded_document(), "/me", "403");

    assert_eq!(
        schema["$ref"],
        serde_json::json!("#/components/schemas/Problem"),
        "{schema}"
    );
}

/// The 401 beside it narrows, and is not touched by any of this.
///
/// `AuthRejection::unauthenticated` has no URI field and is not getting one, so
/// `about:blank` is a fact about every 401 a guard sends whatever its scope set
/// declares.
#[test]
fn a_named_forbidden_type_leaves_the_401_narrowed_to_about_blank() {
    let document = guarded_document();

    for path in ["/admin/audit", "/reports", "/me"] {
        let schema = declared_problem_schema(&document, path, "401");
        assert_eq!(published(&schema), vec!["about:blank".to_owned()], "{path}");
    }
}

/// The narrowed 403 unions with a handler error's 403 rather than losing to it.
///
/// This is what the union buys and the bare `$ref` cost. A guard declaring the
/// shared component *wins* the whole entry — it admits every problem document,
/// so the handler's `const` is discarded — while two narrowed sides flatten
/// into a choice of three, each a `const` no other branch matches. That last
/// clause is `oneOf`'s exactly-one rule, and it is why a `$ref` with no const
/// can never be a branch.
#[test]
fn a_named_forbidden_type_meets_a_handler_errors_403_as_a_choice_of_three() {
    let schema = declared_problem_schema(&guarded_document(), "/admin/sealed", "403");

    assert_eq!(
        published(&schema),
        vec![
            "about:blank".to_owned(),
            INSUFFICIENT_SCOPE.to_owned(),
            "https://errors.example.com/record-sealed".to_owned(),
        ],
        "{schema}"
    );

    // Three branches under `oneOf` rather than one flattened away, so a body
    // carrying any of the three matches exactly one of them.
    assert_eq!(
        schema["oneOf"].as_array().map(Vec::len),
        Some(3),
        "{schema}"
    );
}

/// An authenticator's own error: the guard's refusals, held transparently as
/// the `Authenticator::Error` documentation spells it, beside a 500.
#[derive(Debug, thiserror::Error, ApiError)]
enum TokenError {
    #[error(transparent)]
    Rejected(#[from] kynos::error::rejection::AuthRejection),

    #[error("the token could not be read")]
    #[problem(status = 500)]
    Unreadable,
}

/// `Tokens`, failing with `TokenError`.
struct OwnTokens;

impl<C: Sync, P: kynos::security::Scope>
    kynos::security::Authenticator<kynos::security::schemes::Bearer<Claims, P>, C> for OwnTokens
{
    type Error = TokenError;

    fn authenticate(
        &self,
        presented: kynos::security::carrier::presented::Presented<
            kynos::security::carrier::BearerToken,
        >,
        head: kynos::security::Head<'_>,
        context: &C,
    ) -> impl Future<Output = Result<Claims, TokenError>> {
        let _ = (presented, head, context);
        std::future::ready(Err(TokenError::Unreadable))
    }
}

impl<C: Sync> kynos::security::Authorizer<Granted, C, Grant> for OwnTokens {
    fn authorize(
        &self,
        credential: &Claims,
        scopes: &[Grant],
        context: &C,
    ) -> impl Future<Output = Result<(), TokenError>> {
        let _ = (credential, scopes, context);
        std::future::ready(Err(kynos::error::rejection::AuthRejection::forbidden_as(
            INSUFFICIENT_SCOPE,
        )
        .into()))
    }
}

/// `Guarded`, authenticated by `OwnTokens`.
struct Owned;

impl<P: kynos::security::Scope>
    kynos::security::Authenticates<kynos::security::schemes::Bearer<Claims, P>> for Owned
where
    OwnTokens: kynos::security::Authorizer<kynos::security::schemes::Bearer<Claims, P>, Self, P>,
{
    type Authenticator = OwnTokens;

    fn authenticator(&self) -> &Self::Authenticator {
        &OwnTokens
    }
}

#[kynos::get("/owned/audit")]
async fn owned_audit(caller: kynos::security::auth::Scoped<Granted, Staff>) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

/// A scope set's narrowing survives an authenticator's own error holding an
/// `AuthRejection`: the held one declares the 403 the guard declares rather
/// than its own wide one, which would win the union and erase the named type.
/// The error's own 500 is declared beside it.
#[test]
fn a_held_auth_rejection_keeps_the_scope_sets_narrowed_403() {
    let document = Router::<Owned>::new()
        .mount(kynos::routes![owned_audit])
        .openapi()
        .expect("a describable router");
    let schema = declared_problem_schema(&document, "/owned/audit", "403");

    assert_eq!(
        published(&schema),
        vec!["about:blank".to_owned(), INSUFFICIENT_SCOPE.to_owned()],
        "{schema}"
    );
    assert_eq!(
        schema,
        declared_problem_schema(&guarded_document(), "/admin/audit", "403")
    );
    assert!(
        operation(&document, "/owned/audit")
            .responses
            .responses
            .contains_key("500")
    );
}

/// A bearer token whose authenticator never refuses a valid one.
#[derive(kynos::SecurityScheme)]
#[security(bearer, credential = Claims, forbids = false)]
struct Probe;

/// Fails `Probe`, and `StoredProbe` below, with `TokenError`; never reached.
struct Probes;

impl<C: Sync> kynos::security::Authenticator<Probe, C> for Probes {
    type Error = TokenError;

    fn authenticate(
        &self,
        presented: kynos::security::carrier::presented::Presented<
            kynos::security::carrier::BearerToken,
        >,
        head: kynos::security::Head<'_>,
        context: &C,
    ) -> impl Future<Output = Result<Claims, TokenError>> {
        let _ = (presented, head, context);
        std::future::ready(Err(TokenError::Unreadable))
    }
}

/// The context `Probes` authenticates in.
struct Probed;

impl kynos::security::Authenticates<Probe> for Probed {
    type Authenticator = Probes;

    fn authenticator(&self) -> &Self::Authenticator {
        &Probes
    }
}

#[kynos::get("/probe")]
async fn probe(caller: kynos::security::auth::Auth<Probe>) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

/// `TokenError` returned by a handler no guard precedes.
#[kynos::get("/probe/unguarded")]
async fn unguarded_probe() -> Result<NoContent, TokenError> {
    Err(TokenError::Unreadable)
}

/// The statuses `path` declares.
fn statuses(document: &Document, path: &str) -> BTreeSet<String> {
    operation(document, path)
        .responses
        .responses
        .keys()
        .cloned()
        .collect()
}

/// A held `AuthRejection` under a guard whose schemes never forbid declares
/// what the guard does, which has no 403, beside the error's own 500; and no
/// 503, since no scheme opted in to one.
///
/// Its own `Responses` would declare the wide 403, so a 403 here is the hold
/// losing to it.
#[test]
fn a_held_auth_rejection_declares_no_403_where_no_scheme_forbids() {
    let document = Router::<Probed>::new()
        .mount(kynos::routes![probe])
        .openapi()
        .expect("a describable router");

    assert_eq!(statuses(&document, "/probe"), paths(&["204", "401", "500"]));
}

/// The narrowing is the guard's alone: in the router that holds it, the same
/// error returned by a handler declares its own wide 403 again, whichever
/// operation is described first, and the guarded one still declares none.
///
/// The guard sets the hold while it describes its error and restores it after,
/// so the unguarded operation described after it must find none left; one
/// described before it must not leak its wide 403 into the guard. Both orders
/// emit the same document.
#[test]
fn a_held_auth_rejection_returned_by_a_handler_declares_the_wide_403_beside_a_guard() {
    let guard_first = Router::<Probed>::new()
        .mount(kynos::routes![probe, unguarded_probe])
        .openapi()
        .expect("a describable router");
    let handler_first = Router::<Probed>::new()
        .mount(kynos::routes![unguarded_probe, probe])
        .openapi()
        .expect("a describable router");

    for document in [&guard_first, &handler_first] {
        assert_eq!(statuses(document, "/probe"), paths(&["204", "401", "500"]));
        assert_eq!(
            statuses(document, "/probe/unguarded"),
            paths(&["204", "401", "403", "500"])
        );
        assert_eq!(
            declared_problem_schema(document, "/probe/unguarded", "403"),
            serde_json::json!({ "$ref": "#/components/schemas/Problem" })
        );
    }
    assert_eq!(guard_first, handler_first);
}

// --- Scope in what an unreachable store publishes ---------------------------
//
// `AuthRejection::unavailable` answers 503 where a credential store cannot be
// reached. The opt-in is the scheme's `MAY_BE_UNAVAILABLE`, which a document
// assembled from types can read, so the 503 reaches exactly the operations
// whose guard names an opted-in scheme, and a scheme that never opted in keeps
// declaring 401 and 403 alone.

/// A session cookie whose store can be down.
#[derive(kynos::SecurityScheme)]
#[security(api_key(in = "cookie", name = "session"), unavailable)]
struct Session;

/// A session store that is never reached: the assertions below read the
/// document.
struct Sessions;

impl<C: Sync> kynos::security::Authenticator<Session, C> for Sessions {
    type Error = kynos::error::rejection::AuthRejection;

    fn authenticate(
        &self,
        presented: kynos::security::carrier::presented::Presented<kynos::security::carrier::ApiKey>,
        head: kynos::security::Head<'_>,
        context: &C,
    ) -> impl Future<Output = Result<String, kynos::error::rejection::AuthRejection>> {
        let _ = (presented, head, context);
        std::future::ready(Err(kynos::error::rejection::AuthRejection::unavailable::<
            Session,
        >()))
    }
}

impl kynos::security::Authenticates<Session> for Guarded {
    type Authenticator = Sessions;

    fn authenticator(&self) -> &Self::Authenticator {
        &Sessions
    }
}

#[kynos::get("/session")]
async fn session(caller: kynos::security::auth::Auth<Session>) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

/// The 503 an opted-in scheme's guard declares is the `about:blank` problem
/// `Problem::new` writes, with the `Retry-After` it may carry, and the guard
/// beside it whose scheme never opted in declares none.
#[test]
fn only_a_scheme_that_may_be_unavailable_declares_a_503() {
    let document = Router::<Guarded>::new()
        .mount(kynos::routes![session, me])
        .openapi()
        .expect("a describable router");

    let unavailable = declared_problem(&operation(&document, "/session"), "503");
    assert_eq!(
        published(&unavailable["content"]["application/problem+json"]["schema"]),
        vec!["about:blank".to_owned()],
        "{unavailable}"
    );
    assert_eq!(
        unavailable["description"],
        serde_json::json!("Service Unavailable")
    );
    let retry_after = &unavailable["headers"]["Retry-After"];
    assert!(retry_after.is_object(), "{unavailable}");
    assert_eq!(retry_after.get("required"), None, "{unavailable}");

    let bearer = operation(&document, "/me");
    assert!(!bearer.responses.responses.contains_key("503"));
    assert!(bearer.responses.responses.contains_key("401"));
}

/// A key whose store can be down, and whose authenticator never refuses a
/// valid one.
#[derive(kynos::SecurityScheme)]
#[security(
    api_key(in = "header", name = "x-probe-key"),
    credential = Claims,
    forbids = false,
    unavailable
)]
struct StoredProbe;

impl<C: Sync> kynos::security::Authenticator<StoredProbe, C> for Probes {
    type Error = TokenError;

    fn authenticate(
        &self,
        presented: kynos::security::carrier::presented::Presented<kynos::security::carrier::ApiKey>,
        head: kynos::security::Head<'_>,
        context: &C,
    ) -> impl Future<Output = Result<Claims, TokenError>> {
        let _ = (presented, head, context);
        std::future::ready(Err(kynos::error::rejection::AuthRejection::unavailable::<
            StoredProbe,
        >()
        .into()))
    }
}

impl kynos::security::Authenticates<StoredProbe> for Probed {
    type Authenticator = Probes;

    fn authenticator(&self) -> &Self::Authenticator {
        &Probes
    }
}

#[kynos::get("/probe/stored")]
async fn stored_probe(caller: kynos::security::auth::Auth<StoredProbe>) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

#[kynos::get("/probe/either")]
async fn either_probe(
    caller: kynos::security::auth::Auth<kynos::security::requirement::AnyOf<(Probe, StoredProbe)>>,
) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

/// A held `AuthRejection` declares the 503 only under a guard naming a scheme
/// that opted in, as the `about:blank` problem `Problem::new` writes, and still
/// no 403 where none of its schemes forbids; the guard beside it naming only
/// `Probe` declares neither.
#[test]
fn a_held_auth_rejection_declares_a_503_only_where_a_scheme_may_be_unavailable() {
    let document = Router::<Probed>::new()
        .mount(kynos::routes![probe, stored_probe, either_probe])
        .openapi()
        .expect("a describable router");

    for path in ["/probe/stored", "/probe/either"] {
        assert_eq!(
            statuses(&document, path),
            paths(&["204", "401", "500", "503"]),
            "{path}"
        );
        assert_eq!(
            published(&declared_problem_schema(&document, path, "503")),
            vec!["about:blank".to_owned()],
            "{path}"
        );
    }
    assert_eq!(statuses(&document, "/probe"), paths(&["204", "401", "500"]));
}

// --- What `deny_unchecked_schemas` reaches ----------------------------------
//
// The setting promotes a warning the validator raises, so it refuses exactly
// what the validator sees. A derived body is registered as a component and
// named by `$ref`, which puts its `Unchecked` field under
// `components/schemas/<Name>/properties` rather than under the media type.

/// A supplier's feed: one field this service constrains, one it does not.
#[derive(Schema, serde::Deserialize)]
struct Feed {
    #[allow(dead_code)]
    supplier: String,
    #[allow(dead_code)]
    payload: kynos::schema::unchecked::Unchecked<serde_json::Value>,
}

#[kynos::post("/feeds")]
async fn ingest_feed(
    kynos::extract::body::json::Json(feed): kynos::extract::body::json::Json<Feed>,
) -> NoContent {
    let _ = feed;
    NoContent
}

/// The field's own warning is what the setting turns into a build error.
///
/// Without the setting the same router builds, so the refusal is the
/// setting's rather than something else wrong with the document.
#[test]
fn deny_unchecked_schemas_refuses_an_unchecked_field_of_a_registered_body() {
    use kynos::openapi::{Severity, SpecError};

    let router = || Router::<()>::new().mount(kynos::routes![ingest_feed]);

    let reported = router().validate().expect("a describable router");
    assert!(
        reported.iter().any(|violation| violation.error
            == RouterError::Spec(SpecError::UncheckedSchema)
            && violation.severity == Severity::Warning),
        "the field warns without the setting: {reported:?}"
    );
    router()
        .openapi()
        .expect("a warning alone does not refuse the router");

    let Err(kynos::Error::Invalid { violations }) = router().deny_unchecked_schemas().openapi()
    else {
        panic!("deny_unchecked_schemas built a router with an `Unchecked` field");
    };
    let unchecked: Vec<(&str, Severity)> = violations
        .iter()
        .filter(|violation| violation.error == RouterError::Spec(SpecError::UncheckedSchema))
        .map(|violation| (violation.location.as_str(), violation.severity))
        .collect();
    assert_eq!(
        unchecked,
        [(
            "#/components/schemas/Feed/properties/payload",
            Severity::Error
        )]
    );
}

// --- Which version the description claims ---------------------------------

/// The `openapi` field an assembled router's description carries.
fn claimed_version<C: 'static>(router: &Router<C>) -> String {
    router.openapi().expect("a describable router").openapi
}

/// `Router::openapi` picks the lowest version that expresses the API, and
/// never the cargo feature: under `openapi32` this router still says 3.1.
#[test]
fn a_router_using_no_3_2_construct_is_described_as_3_1() {
    let router = Router::<()>::new().mount(kynos::routes![alpha, beta]);

    assert_eq!(claimed_version(&router), "3.1.2");
}

/// A cookie group stating no style, so nothing in it is 3.2-only.
#[cfg(feature = "cookie")]
#[derive(kynos::CookieParams)]
struct Unstyled {
    #[allow(dead_code)]
    theme: String,
}

#[cfg(feature = "cookie")]
#[kynos::get("/preference")]
async fn preference(_: kynos::extract::params::cookie::Cookies<Unstyled>) -> NoContent {
    NoContent
}

/// A derived cookie is no 3.2 construct of its own accord: the `openapi32`
/// feature, wherever in the graph it is enabled, leaves this router at 3.1.
#[cfg(feature = "cookie")]
#[test]
fn a_derived_cookie_leaves_the_description_at_3_1() {
    let router = Router::<()>::new().mount(kynos::routes![preference]);

    assert_eq!(claimed_version(&router), "3.1.2");
}

/// A cookie group asking for the `cookie` style, which 3.1 does not have.
#[cfg(all(feature = "cookie", feature = "openapi32"))]
#[derive(kynos::CookieParams)]
struct Styled {
    #[allow(dead_code)]
    #[cookie(style = "cookie")]
    greeting: String,
}

#[cfg(all(feature = "cookie", feature = "openapi32"))]
#[kynos::get("/styled")]
async fn styled(_: kynos::extract::params::cookie::Cookies<Styled>) -> NoContent {
    NoContent
}

/// Asking for `style: cookie` is using a 3.2 construct, and raises the
/// description as one does.
#[cfg(all(feature = "cookie", feature = "openapi32"))]
#[test]
fn a_cookie_asking_for_its_style_raises_the_description_to_3_2() {
    let router = Router::<()>::new().mount(kynos::routes![preference, styled]);

    assert_eq!(claimed_version(&router), "3.2.0");
}

/// The one violation a router refused to describe reports.
fn sole_refusal<C: 'static>(router: &Router<C>) -> RouterError {
    let Err(kynos::Error::Invalid { violations }) = router.openapi() else {
        panic!("a router carrying an unrecognised field was described");
    };
    let [violation] = violations.as_slice() else {
        panic!("one violation: {violations:#?}");
    };
    assert_eq!(violation.location, "#");
    violation.error.clone()
}

/// A router's own metadata holding `key` beside its extensions.
fn info_with(key: &str) -> kynos::openapi::Info {
    let mut info = kynos::openapi::Info::new("API", "1.0.0");
    info.extensions.insert(key, true);
    info
}

/// A key without the `x-` prefix is no field either version expresses, so
/// describing the router refuses it in every build rather than claiming
/// whichever version would carry it.
#[test]
fn an_unrecognised_field_refuses_the_description() {
    let router = Router::<()>::new()
        .info(info_with("foo"))
        .mount(kynos::routes![alpha]);

    assert_eq!(
        sole_refusal(&router),
        RouterError::Spec(kynos::openapi::SpecError::RequiresV3_2 {
            blockers: vec!["#/info/foo".to_owned()],
        })
    );
}

/// A stream that ends at once: describing one is all that is asked of it.
#[cfg(feature = "openapi32")]
struct NoEvents;

#[cfg(feature = "openapi32")]
impl futures_core::Stream for NoEvents {
    type Item = Result<kynos::response::stream::sse::Event<u8>, std::convert::Infallible>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Ready(None)
    }
}

/// A `text/event-stream` response, whose `itemSchema` 3.1 has no field for.
#[cfg(feature = "openapi32")]
#[kynos::get("/events")]
async fn events() -> kynos::response::stream::sse::Sse<NoEvents> {
    kynos::response::stream::sse::Sse::new(NoEvents)
}

/// The `QUERY` method, which 3.1's Path Item has no field for, with the body
/// every `QUERY` operation requires.
#[cfg(feature = "openapi32")]
#[kynos::query("/search")]
async fn search(_: kynos::extract::body::text::Text) -> NoContent {
    NoContent
}

/// An `in: querystring` parameter, a location 3.1 does not have.
#[cfg(feature = "openapi32")]
#[kynos::get("/filtered")]
async fn filtered(
    _: kynos::extract::params::querystring::QueryString<String, kynos::http::media::Json>,
) -> NoContent {
    NoContent
}

/// Each 3.2-only construct raises the description on its own: the router
/// beside it uses none, and says 3.1.
#[cfg(feature = "openapi32")]
#[test]
fn an_sse_operation_raises_the_description_to_3_2() {
    let router = Router::<()>::new().mount(kynos::routes![alpha, events]);

    assert_eq!(claimed_version(&router), "3.2.0");
}

/// A `Cache-Control` group, in another case than the stream declares it.
#[cfg(feature = "openapi32")]
#[derive(kynos::HeaderParams)]
struct StoredEvents {
    /// The application's own caching policy.
    #[header(rename = "cache-control")]
    cache_control: String,
}

#[cfg(feature = "openapi32")]
#[kynos::get("/stored-events")]
async fn stored_events()
-> kynos::response::headers::WithHeaders<kynos::response::stream::sse::Sse<NoEvents>, StoredEvents>
{
    kynos::response::headers::WithHeaders::new(
        kynos::response::stream::sse::Sse::new(NoEvents),
        StoredEvents {
            cache_control: "no-store".to_owned(),
        },
    )
}

/// The declared `header` of an operation's 200, as the document spells it.
#[cfg(feature = "openapi32")]
fn declared_header(operation: &kynos::openapi::Operation, header: &str) -> serde_json::Value {
    let response = serde_json::to_value(&operation.responses.responses["200"])
        .expect("a serializable response");
    response["headers"][header].clone()
}

/// An event stream's 200 declares the two fields it is always sent with, each
/// required, and a group naming one replaces it rather than standing beside it.
#[cfg(feature = "openapi32")]
#[test]
fn an_event_stream_declares_the_fields_it_is_sent_with() {
    let document = Router::<()>::new()
        .mount(kynos::routes![events, stored_events])
        .openapi()
        .expect("a describable router");

    let events = operation(&document, "/events");
    assert_eq!(
        declared_headers(&events, "200"),
        Some(vec![
            "Cache-Control".to_owned(),
            "X-Accel-Buffering".to_owned()
        ])
    );
    for name in ["Cache-Control", "X-Accel-Buffering"] {
        assert_eq!(declared_header(&events, name)["required"], true, "{name}");
    }

    assert_eq!(
        declared_headers(&operation(&document, "/stored-events"), "200"),
        Some(vec![
            "cache-control".to_owned(),
            "X-Accel-Buffering".to_owned()
        ])
    );
}

/// `SecurityHeaders` sends `no-store` over the stream's `no-cache`, so the one
/// entry the 200 keeps must admit the value that is sent.
#[cfg(feature = "openapi32")]
#[test]
fn an_event_stream_under_security_headers_fixes_no_value_that_is_not_sent() {
    let document = Router::<()>::new()
        .mount(kynos::routes![events])
        .intercept(kynos::middleware::security_headers::SecurityHeaders::new())
        .openapi()
        .expect("a describable router");

    let events = operation(&document, "/events");
    assert_eq!(
        declared_header(&events, "Cache-Control")["content"]["text/plain"]["schema"],
        serde_json::json!({ "type": "string" })
    );
}

/// A caching interceptor spelling its field in lowercase.
#[cfg(feature = "openapi32")]
struct LowerCaching;

#[cfg(feature = "openapi32")]
impl kynos::middleware::Interceptor<()> for LowerCaching {
    type Reads = ();
    type Adds = StoredEvents;
    type Short = std::convert::Infallible;

    async fn intercept(
        &self,
        request: kynos::http::Request,
        (): (),
        (): &(),
        next: kynos::middleware::Next<'_, ()>,
    ) -> Result<kynos::middleware::Continued<StoredEvents>, std::convert::Infallible> {
        Ok(next.run(request).await.with_headers(StoredEvents {
            cache_control: "no-store".to_owned(),
        }))
    }
}

/// One `Cache-Control` is sent, so an interceptor spelling it in another case
/// than the stream documents no second one: the stream's entry stands.
#[cfg(feature = "openapi32")]
#[test]
fn an_event_stream_under_a_lowercase_group_declares_the_field_once() {
    let router = || Router::<()>::new().mount(kynos::routes![events]);
    let alone = router().openapi().expect("a describable router");
    let under = router()
        .intercept(LowerCaching)
        .openapi()
        .expect("a describable router");

    assert_eq!(
        operation(&under, "/events").responses.responses["200"],
        operation(&alone, "/events").responses.responses["200"]
    );
}

#[cfg(feature = "openapi32")]
#[test]
fn a_query_operation_raises_the_description_to_3_2() {
    let router = Router::<()>::new().mount(kynos::routes![alpha, search]);

    assert_eq!(claimed_version(&router), "3.2.0");
}

#[cfg(feature = "openapi32")]
#[test]
fn a_querystring_parameter_raises_the_description_to_3_2() {
    let router = Router::<()>::new().mount(kynos::routes![alpha, filtered]);

    assert_eq!(claimed_version(&router), "3.2.0");
}

/// A 3.2 construct beside an unrecognised field does not carry the description
/// to 3.2, which cannot express the field either: the refusal names the field
/// alone, since the construct is not what stands in the way.
#[cfg(feature = "openapi32")]
#[test]
fn an_unrecognised_field_refuses_a_description_using_3_2() {
    let router = Router::<()>::new()
        .info(info_with("foo"))
        .mount(kynos::routes![alpha, search]);

    assert_eq!(
        sole_refusal(&router),
        RouterError::Spec(kynos::openapi::SpecError::RequiresV3_2 {
            blockers: vec!["#/info/foo".to_owned()],
        })
    );
}

/// `openapi_as` targets and never downgrades: 3.1 asked of an API using
/// 3.2-only constructs is one refusal naming where each is, not a document
/// with the operations missing.
#[cfg(feature = "openapi32")]
#[test]
fn openapi_as_3_1_refuses_a_3_2_construct_and_names_it() {
    use kynos::openapi::{SpecError, SpecVersion};

    let router = Router::<()>::new().mount(kynos::routes![alpha, events, search, filtered]);

    let Err(kynos::Error::Invalid { violations }) = router.openapi_as(SpecVersion::V3_1) else {
        panic!("a 3.2-only construct was emitted as 3.1");
    };
    let [violation] = violations.as_slice() else {
        panic!("one violation: {violations:#?}");
    };
    assert_eq!(
        violation.error,
        RouterError::Spec(SpecError::RequiresV3_2 {
            blockers: vec![
                "#/paths/~1events/get/responses/200/content/text~1event-stream/itemSchema"
                    .to_owned(),
                "#/paths/~1search/query".to_owned(),
                "#/paths/~1filtered/get/parameters/0".to_owned(),
            ],
        })
    );
    assert_eq!(
        violation.to_string(),
        "error at #: cannot emit as OpenAPI 3.1: 3 3.2-only or unrecognised field(s) in use: \
         #/paths/~1events/get/responses/200/content/text~1event-stream/itemSchema, \
         #/paths/~1search/query, #/paths/~1filtered/get/parameters/0"
    );
}

// --- What `server` and a nested router's `info` reach ---------------------

/// A declared server is published as declared, and a nested router's servers
/// follow the outer router's own.
#[test]
fn a_declared_server_reaches_the_documents_servers() {
    use kynos::openapi::Server;

    let document = Router::<()>::new()
        .server(Server::new("https://api.example.com"))
        .mount(kynos::routes![alpha])
        .nest(
            "/v2",
            Router::<()>::new()
                .server(Server::new("https://v2.example.com"))
                .mount(kynos::routes![beta]),
        )
        .openapi()
        .expect("a describable router");

    assert_eq!(
        document.servers,
        [
            Server::new("https://api.example.com"),
            Server::new("https://v2.example.com"),
        ]
    );
}

/// `info` is the outer router's when it declares one, the nested router's
/// when only that one does, and the placeholder when neither does.
#[test]
fn a_nested_routers_info_is_used_only_when_the_outer_declares_none() {
    use kynos::openapi::Info;

    let inner = || {
        Router::<()>::new()
            .info(Info::new("Inner", "2.0.0"))
            .mount(kynos::routes![beta])
    };
    let info = |router: Router<()>| router.openapi().expect("a describable router").info;

    assert_eq!(
        info(
            Router::<()>::new()
                .info(Info::new("Outer", "1.0.0"))
                .nest("/v2", inner())
        ),
        Info::new("Outer", "1.0.0")
    );
    assert_eq!(
        info(Router::<()>::new().nest("/v2", inner())),
        Info::new("Inner", "2.0.0")
    );
    assert_eq!(
        info(Router::<()>::new().mount(kynos::routes![alpha])),
        Info::new("API", "0.0.0")
    );
}

/// `externalDocs` follows `info`'s rule: the outer router's when it declares
/// one, the first absorbed router's when only that one does, and absent when
/// none does.
#[test]
fn a_nested_routers_external_docs_are_used_only_when_the_outer_declares_none() {
    use kynos::openapi::ExternalDocumentation;

    let docs = |url: &str| ExternalDocumentation::new(url);
    let inner = |url: &str| {
        Router::<()>::new()
            .external_docs(docs(url))
            .mount(kynos::routes![beta])
    };
    let external_docs = |router: Router<()>| {
        router
            .openapi()
            .expect("a describable router")
            .external_docs
    };

    assert_eq!(
        external_docs(
            Router::<()>::new()
                .external_docs(docs("https://outer.example.com"))
                .nest("/v2", inner("https://inner.example.com"))
        ),
        Some(docs("https://outer.example.com"))
    );
    assert_eq!(
        external_docs(
            Router::<()>::new()
                .merge(inner("https://first.example.com"))
                .merge(
                    Router::<()>::new()
                        .external_docs(docs("https://second.example.com"))
                        .mount(kynos::routes![alpha])
                )
        ),
        Some(docs("https://first.example.com"))
    );
    assert_eq!(
        external_docs(Router::<()>::new().mount(kynos::routes![alpha])),
        None
    );
}

/// The application-wide policies are the root router's alone, so an
/// absorbed router that sets one is refused rather than silently overridden,
/// through `nest` and `merge` alike. Setting one to its default counts too:
/// the root's own value would replace it just the same.
#[test]
fn a_policy_set_on_a_nested_or_merged_router_is_a_violation() {
    use kynos::{
        http::forwarded::{ProxyHeader, TrustedProxies},
        openapi::{Severity, Violation},
        router::policy::{FallbackPolicy, TrailingSlashPolicy},
    };

    type Set = fn(Router<()>) -> Router<()>;
    let policies: Vec<(&str, Set)> = vec![
        ("not_found", |router| {
            router.not_found(FallbackPolicy::Empty)
        }),
        ("method_not_allowed", |router| {
            router.method_not_allowed(FallbackPolicy::Problem)
        }),
        ("trailing_slashes", |router| {
            router.trailing_slashes(TrailingSlashPolicy::Redirect)
        }),
        ("trusted_proxies", |router| {
            router.trusted_proxies(TrustedProxies::hops(ProxyHeader::XForwarded, 1))
        }),
        ("operation_id_case", |router| {
            router.operation_id_case(kynos::router::operation::OperationIdCase::LowerCamel)
        }),
        #[cfg(feature = "server")]
        ("declare_body_stall", |router| {
            router.declare_body_stall(true)
        }),
    ];
    let refused = |policy| Violation {
        location: "#".to_owned(),
        severity: Severity::Error,
        error: RouterError::NestedRouterPolicy { policy },
    };
    let violations = |router: Router<()>| router.validate().expect("a describable router");

    for (policy, set) in policies {
        let inner = || set(Router::<()>::new().mount(kynos::routes![beta]));

        assert_eq!(
            violations(Router::<()>::new().nest("/v2", inner())),
            [refused(policy)],
            "`{policy}` through `nest`"
        );
        assert_eq!(
            violations(Router::<()>::new().merge(inner())),
            [refused(policy)],
            "`{policy}` through `merge`"
        );
        assert_eq!(
            violations(set(
                Router::<()>::new().nest("/v2", Router::<()>::new().mount(kynos::routes![beta]))
            )),
            [],
            "`{policy}` on the root router"
        );
    }
}

// --- What an interceptor's `Reads` answers with -----------------------------
//
// A handler's head extractor files its rejection's responses beside its
// parameters. An interceptor's `Reads` is the same decode with the same
// `HeaderRejection`, run before the interceptor's body, so it owes the document
// the same 400 -- and only where the decode can fail at all, since a 400 no
// request can produce is a promise `tests/matrix.rs` refuses.

/// A header every covered request must send.
#[derive(kynos::HeaderParams)]
struct TenantHeader {
    /// Not an `Option`, so its absence is a rejection.
    #[header(rename = "X-Tenant")]
    tenant: String,
}

/// Reads [`TenantHeader`] and answers with nothing of its own.
struct Tenant;

impl kynos::middleware::Interceptor<()> for Tenant {
    type Reads = TenantHeader;
    type Adds = ();
    type Short = std::convert::Infallible;

    async fn intercept(
        &self,
        request: kynos::http::Request,
        reads: TenantHeader,
        context: &(),
        next: kynos::middleware::Next<'_, ()>,
    ) -> Result<kynos::middleware::Continued<()>, std::convert::Infallible> {
        let _ = (context, reads.tenant);
        Ok(next.run(request).await)
    }
}

/// The 400 reaches the operations the interceptor covers, and no other.
#[test]
fn an_interceptor_whose_reads_can_fail_declares_its_rejection() {
    let document = Router::<()>::new()
        .mount(kynos::routes![alpha])
        .group(
            Group::<()>::new("/tenanted")
                .intercept(Tenant)
                .mount(kynos::routes![beta]),
        )
        .openapi()
        .expect("a describable router");

    assert_eq!(declaring(&document, "400"), paths(&["/tenanted/beta"]));
}

/// A derived group saying `described = false`: read on every covered request,
/// and declared on none.
#[derive(kynos::HeaderParams)]
#[header(described = false)]
struct ProvenanceHeaders {
    #[header(rename = "Origin")]
    origin: Option<String>,
    #[header(rename = "Referer")]
    referer: Option<String>,
}

/// Reads [`ProvenanceHeaders`], as a same-origin check would.
struct SameOrigin;

impl kynos::middleware::Interceptor<()> for SameOrigin {
    type Reads = ProvenanceHeaders;
    type Adds = ();
    type Short = std::convert::Infallible;

    async fn intercept(
        &self,
        request: kynos::http::Request,
        reads: ProvenanceHeaders,
        context: &(),
        next: kynos::middleware::Next<'_, ()>,
    ) -> Result<kynos::middleware::Continued<()>, std::convert::Infallible> {
        let _ = (context, reads.origin, reads.referer);
        Ok(next.run(request).await)
    }
}

#[kynos::get("/provenance")]
async fn provenance(
    _read: kynos::extract::params::header::Headers<ProvenanceHeaders>,
) -> NoContent {
    NoContent
}

/// `#[header(described = false)]` keeps a derived group out of both
/// description paths, an interceptor's `Reads` and a handler's `Headers`,
/// while a described group beside it is still declared.
#[test]
fn an_undescribed_derived_group_declares_no_parameter() {
    let document = Router::<()>::new()
        .intercept(SameOrigin)
        .mount(kynos::routes![provenance])
        .group(
            Group::<()>::new("/tenanted")
                .intercept(Tenant)
                .mount(kynos::routes![beta]),
        )
        .openapi()
        .expect("a describable router");

    let parameters = |path: &str| -> Vec<String> {
        operation(&document, path)
            .parameters
            .iter()
            .filter_map(|parameter| match parameter {
                kynos::openapi::RefOr::Item(item) => Some(item.name.clone()),
                kynos::openapi::RefOr::Ref(_) => None,
            })
            .collect()
    };

    assert_eq!(parameters("/provenance"), Vec::<String>::new());
    // The control: the described group reaches the same router's description,
    // so the case above is about `described` rather than a pass that declares
    // no header at all.
    assert_eq!(parameters("/tenanted/beta"), ["X-Tenant"]);
}

/// A `Reads` whose decode never fails declares no 400: `()` reads nothing, and
/// `Preconditions` drops a condition it cannot parse rather than refusing it.
#[test]
fn an_interceptor_whose_reads_cannot_fail_declares_no_rejection() {
    let router = Router::<()>::new().intercept(kynos::middleware::request_id::RequestId::new());

    #[cfg(feature = "cache")]
    let router = router.intercept(kynos::middleware::conditional::Conditional::new());

    let document = router
        .mount(kynos::routes![alpha])
        .openapi()
        .expect("a describable router");

    assert_eq!(declaring(&document, "400"), BTreeSet::new());
}

// --- Scope in what a broken bound publishes ----------------------------------
//
// `Schema::CONSTRAINT_PROBLEM` puts an application's own problem on the
// refusal of a value breaking a bound its type declares. The status keeps the
// type an input decodes into beside `about:blank`, which the same input still
// sends for a value that never decoded, and only where that input reads a type
// naming one; a parameter's problem asking for 422 is declared there alone.

/// The problem the types below name.
const VALIDATION_FAILED: kynos::schema::constraints::ConstraintProblem =
    kynos::schema::constraints::ConstraintProblem::of_type(
        "https://errors.example.com/validation-failed",
    );

#[derive(Schema, serde::Deserialize)]
#[schema(constraint_problem = VALIDATION_FAILED)]
struct NewTorrent {
    #[schema(max_length = 2048)]
    magnet: String,
}

#[derive(Schema, serde::Deserialize)]
struct Untyped {
    #[schema(max_length = 2048)]
    magnet: String,
}

/// A page size naming the same type, as a query parameter's value.
#[derive(Schema, Debug)]
#[schema(constraint_problem = VALIDATION_FAILED)]
struct Limit(#[schema(maximum = 100)] u32);

impl std::str::FromStr for Limit {
    type Err = std::num::ParseIntError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        raw.parse().map(Self)
    }
}

impl std::fmt::Display for Limit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl kynos::schema::ParamValue for Limit {}

#[derive(Schema, kynos::QueryParams)]
struct TorrentPage {
    limit: Option<Limit>,
}

#[kynos::post("/torrents")]
async fn add_torrent(
    _: kynos::extract::params::query::Query<TorrentPage>,
    _: kynos::extract::body::json::Json<NewTorrent>,
) -> NoContent {
    NoContent
}

#[kynos::post("/untyped")]
async fn add_untyped(_: kynos::extract::body::json::Json<Untyped>) -> NoContent {
    NoContent
}

/// One validation problem at one status, a parameter's as a body's.
const INVALID: kynos::schema::constraints::ConstraintProblem =
    kynos::schema::constraints::ConstraintProblem::of_type("https://errors.example.com/invalid")
        .titled("The request is invalid")
        .unprocessable();

/// An offset answering a broken bound with [`INVALID`].
#[derive(Schema, Debug)]
#[schema(constraint_problem = INVALID)]
struct Offset(#[schema(maximum = 1000)] u32);

impl std::str::FromStr for Offset {
    type Err = std::num::ParseIntError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        raw.parse().map(Self)
    }
}

impl std::fmt::Display for Offset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl kynos::schema::ParamValue for Offset {}

#[derive(Schema, kynos::QueryParams)]
struct Window {
    offset: Option<Offset>,
}

#[kynos::get("/window")]
async fn window(_: kynos::extract::params::query::Query<Window>) -> NoContent {
    NoContent
}

/// A parameter whose problem asks for 422 declares it there, under its title
/// and alone, since nothing else a parameter sends answers 422; its 400 keeps
/// the `about:blank` an undecodable value sends, and names no other type.
#[test]
fn an_unprocessable_parameter_problem_declares_its_own_422() {
    let document = Router::<()>::new()
        .mount(kynos::routes![window])
        .openapi()
        .expect("a describable router");

    let declared = declared_problem(&operation(&document, "/window"), "422");
    assert_eq!(
        declared["description"], "The request is invalid",
        "{declared}"
    );
    let schema = &declared["content"]["application/problem+json"]["schema"];
    assert_eq!(published(schema), [INVALID.type_uri], "{schema}");
    assert_eq!(
        schema["allOf"][1]["required"],
        serde_json::json!(["errors"]),
        "{schema}"
    );

    let schema = declared_problem_schema(&document, "/window", "400");
    assert_eq!(published(&schema), ["about:blank"], "{schema}");
}

/// What a broken bound of [`PageWindow`] sends, at 422 so it is declared alone.
const PAGING_INVALID: kynos::schema::constraints::ConstraintProblem =
    kynos::schema::constraints::ConstraintProblem::of_type(
        "https://errors.example.com/paging-invalid",
    )
    .titled("The paging is invalid")
    .unprocessable();

/// A shared query group naming its own problem.
#[derive(kynos::QueryParams)]
#[schema(constraint_problem = PAGING_INVALID)]
struct PageWindow {
    #[schema(maximum = 200)]
    limit: Option<u32>,
}

/// A group naming no problem of its own, flattening [`PageWindow`].
#[derive(kynos::QueryParams)]
struct Catalogue {
    #[param(flatten)]
    paging: PageWindow,
    tag: Option<String>,
}

#[kynos::get("/catalogue")]
async fn catalogue(_: kynos::extract::params::query::Query<Catalogue>) -> NoContent {
    NoContent
}

/// A flattened group's own problem is declared on each operation taking the
/// group flattening it, since the flattened group's decoder sends it; a
/// parent naming none of its own does not hide it.
#[test]
fn a_flattened_query_groups_problem_is_declared_on_its_parents_operation() {
    let document = Router::<()>::new()
        .mount(kynos::routes![catalogue])
        .openapi()
        .expect("a describable router");

    let declared = declared_problem(&operation(&document, "/catalogue"), "422");
    assert_eq!(
        declared["description"], "The paging is invalid",
        "{declared}"
    );
    let schema = &declared["content"]["application/problem+json"]["schema"];
    assert_eq!(published(schema), [PAGING_INVALID.type_uri], "{schema}");
}

/// A body and a parameter whose types name a problem declare it beside
/// `about:blank`, each at its input's own status, with the `errors` member it
/// always sends; a body whose type names none declares `about:blank` alone.
#[test]
fn a_named_constraint_problem_is_declared_beside_about_blank() {
    let document = Router::<()>::new()
        .mount(kynos::routes![add_torrent, add_untyped])
        .openapi()
        .expect("a describable router");

    for status in ["400", "422"] {
        let schema = declared_problem_schema(&document, "/torrents", status);
        let mut published = published(&schema);
        published.sort();
        assert_eq!(
            published,
            ["about:blank", VALIDATION_FAILED.type_uri],
            "{status}: {schema}"
        );

        let named = schema["oneOf"]
            .as_array()
            .and_then(|branches| {
                branches.iter().find(|branch| {
                    branch["allOf"][1]["properties"]["type"]["const"] == VALIDATION_FAILED.type_uri
                })
            })
            .unwrap_or_else(|| panic!("{status}: no branch for the named type: {schema}"));
        assert_eq!(
            named["allOf"][1]["required"],
            serde_json::json!(["errors"]),
            "{status}: {named}"
        );
    }

    let schema = declared_problem_schema(&document, "/untyped", "422");
    assert_eq!(published(&schema), ["about:blank"], "{schema}");
}

/// Any shelf, which a named instantiation describes instead.
#[derive(Schema, serde::Deserialize)]
struct Shelf<T> {
    items: Vec<T>,
}

#[derive(Schema, serde::Deserialize)]
struct Book {
    title: String,
}

kynos::name_instantiation! {
    /// The books on one shelf.
    Bookshelf = Shelf<Book>;
}

#[kynos::post("/books")]
async fn shelve(_: kynos::extract::body::json::Json<Bookshelf>) -> NoContent {
    NoContent
}

/// A name declared on a nested router reaches the whole document: the
/// operation's body refers to it, it carries the alias's prose, and the mangled
/// name is in no component.
#[test]
fn a_named_instantiation_declared_on_a_nested_router_names_its_component() {
    let document = Router::<()>::new()
        .nest(
            "/v1",
            Router::<()>::new()
                .name_instantiation::<Bookshelf>()
                .mount(kynos::routes![shelve]),
        )
        .openapi()
        .expect("a describable router");

    let operation =
        serde_json::to_value(operation(&document, "/v1/books")).expect("an operation serializes");
    assert_eq!(
        operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/Bookshelf",
        "{operation}"
    );

    let schemas = &document.components.schemas;
    assert!(!schemas.contains_key("Shelf_Book"), "{schemas:?}");
    let Some(kynos::openapi::Schema::Object(shelf)) = schemas.get("Bookshelf") else {
        panic!("`Bookshelf` is an object component: {schemas:?}");
    };
    assert_eq!(
        shelf.description.as_deref(),
        Some("The books on one shelf.")
    );
}

// --- The HEAD a GET describes -----------------------------------------------

/// `object`'s `GET`, describing the HEAD it answers as `head_object`.
fn object_and_its_head() -> impl kynos::router::endpoint::set::IntoEndpoints<(), Stacks = ()> {
    EndpointBuilder::new(
        kynos::openapi::Method::Get,
        kynos::openapi::PathTemplate::parse("/objects/current").expect("a valid path"),
        object,
    )
    .operation_id("get_object")
    .describe_head("head_object")
}

/// The HEAD a `GET` describes is that `GET` under its own name with no
/// response carrying content (RFC 9110 section 9.3.2) and no range handling,
/// every other field the `GET` declares still declared; a `GET` that describes
/// none leaves its HEAD out.
#[test]
fn a_described_head_is_its_get_without_content() {
    let document = inlined(
        Router::<()>::new()
            .mount(object_and_its_head())
            .mount(kynos::routes![alpha])
            .openapi()
            .expect("a describable router"),
    );

    let item = &document.paths.items["/objects/current"];
    let get = item
        .operation(kynos::openapi::Method::Get)
        .expect("the GET")
        .clone();
    let head = item
        .operation(kynos::openapi::Method::Head)
        .expect("the HEAD it describes")
        .clone();

    // Not vacuous: the GET's 200 has content to remove and fields to keep.
    let Some(kynos::openapi::RefOr::Item(ok)) = get.responses.responses.get("200") else {
        panic!("an inline 200");
    };
    assert!(!ok.content.is_empty() && ok.headers.contains_key("ETag"));

    // Not vacuous either: the GET declares range handling, which a HEAD lacks
    // (RFC 9110 section 14.2), so its HEAD declares none.
    let ranged = |parameter: &kynos::openapi::RefOr<kynos::openapi::Parameter>| {
        parameter
            .as_item()
            .is_some_and(|parameter| ["Range", "If-Range"].contains(&parameter.name.as_str()))
    };
    assert!(get.parameters.iter().any(ranged));
    assert!(get.responses.responses.contains_key("206"));
    assert!(get.responses.responses.contains_key("416"));

    let mut expected = get.clone();
    expected.operation_id = Some("head_object".to_owned());
    expected.parameters.retain(|parameter| !ranged(parameter));
    expected.responses.responses.shift_remove("206");
    expected.responses.responses.shift_remove("416");
    for response in expected.responses.responses.values_mut() {
        let kynos::openapi::RefOr::Item(response) = response else {
            panic!("an inline response");
        };
        response.content.clear();
    }
    assert_eq!(head, expected);

    let alpha = &document.paths.items["/alpha"];
    assert!(alpha.operation(kynos::openapi::Method::Head).is_none());
}

// The same `GET` as `object`, describing its HEAD through the attribute; no
// doc comment, which the builder it is compared with has no summary for.
#[kynos::get("/objects/current", head)]
async fn get_object(conditions: Conditions) -> Delivery<OctetStream> {
    object(conditions).await
}

/// The attribute's `head` reaches the document as the builder's does: the
/// same HEAD, under the name derived from the handler's.
#[test]
fn a_route_attributes_head_describes_what_the_builders_does() {
    let attributed = Router::<()>::new()
        .mount(kynos::routes![get_object])
        .openapi()
        .expect("a describable router");
    let built = Router::<()>::new()
        .mount(object_and_its_head())
        .openapi()
        .expect("a describable router");

    let head = |document: &Document| {
        document.paths.items["/objects/current"]
            .operation(kynos::openapi::Method::Head)
            .expect("a described HEAD")
            .clone()
    };
    assert_eq!(head(&attributed), head(&built));
}

/// `referencing`, describing the HEAD it answers; its 503 is the `$ref`
/// `Referencing` declares, to a component only an edit adds.
#[kynos::get("/referencing/described-head", head)]
async fn referencing_described_head(checked: Referencing) -> NoContent {
    let _ = checked;
    NoContent
}

/// The described HEAD's 503 at `/referencing/described-head`, if any.
fn described_head_503(
    document: &Document,
) -> Option<kynos::openapi::RefOr<kynos::openapi::Response>> {
    document.paths.items["/referencing/described-head"]
        .operation(kynos::openapi::Method::Head)
        .map(|head| head.responses.responses["503"].clone())
}

/// A described HEAD's `$ref` to a component an edit adds with content is
/// inlined without that content, as one to a component the router declared
/// is, while the GET keeps its `$ref`: the HEAD sends no body (RFC 9110
/// section 9.3.2) whichever declared the component.
#[test]
fn a_described_heads_ref_to_an_edited_in_component_is_inlined_without_content() {
    let document = Router::<()>::new()
        .mount(kynos::routes![referencing_described_head])
        .map_openapi(declaring_unavailable(unavailable_problem()))
        .openapi()
        .expect("a describable router");

    let get = &document.paths.items["/referencing/described-head"]
        .operation(kynos::openapi::Method::Get)
        .expect("the GET")
        .responses
        .responses["503"];
    assert_eq!(get, &unavailable());

    let Some(kynos::openapi::RefOr::Item(head)) = described_head_503(&document) else {
        panic!("the HEAD's 503 is inlined");
    };
    assert!(head.content.is_empty(), "{head:?}");
    assert_eq!(head.description.as_deref(), Some(UNAVAILABLE_DESCRIPTION));
}

/// A described HEAD an edit rewrote is the application's account of it, so
/// its `$ref` stays as the edit left it; one an edit removed is not derived
/// back, and stays refused as the removal of an operation the router serves.
#[test]
fn a_described_head_an_edit_rewrote_or_removed_is_left_as_edited() {
    let rewritten = Router::<()>::new()
        .mount(kynos::routes![referencing_described_head])
        .map_openapi(|document| {
            declaring_unavailable(unavailable_problem())(document);
            let head = document
                .paths
                .items
                .get_mut("/referencing/described-head")
                .and_then(|item| item.operation_mut(kynos::openapi::Method::Head))
                .expect("the described HEAD");
            head.summary = Some("Whether the report is available.".to_owned());
        })
        .openapi()
        .expect("a describable router");
    assert_eq!(described_head_503(&rewritten), Some(unavailable()));

    let removed = Router::<()>::new()
        .mount(kynos::routes![referencing_described_head])
        .map_openapi(|document| {
            declaring_unavailable(unavailable_problem())(document);
            let item = document
                .paths
                .items
                .get_mut("/referencing/described-head")
                .expect("the path");
            assert!(item.head.take().is_some(), "the described HEAD");
        });
    let located = violations_like(&removed, |error| {
        matches!(
            error,
            RouterError::MappedOperation { method: kynos::openapi::Method::Head, path }
                if path == "/referencing/described-head"
        )
    });
    assert_eq!(located, ["#/paths/~1referencing~1described-head/head"]);
}

/// The router's violations of `error`'s kind, by location.
fn violations_like(router: &Router<()>, error: fn(&RouterError) -> bool) -> Vec<String> {
    router
        .validate()
        .expect("a describable router")
        .into_iter()
        .filter(|violation| error(&violation.error))
        .map(|violation| violation.location)
        .collect()
}

#[kynos::head("/objects/current")]
async fn object_head() -> NoContent {
    NoContent
}

/// A path declaring its own HEAD beside a `GET` describing one is refused at
/// the HEAD, whichever was mounted first: both were asked for.
#[test]
fn a_described_head_beside_a_declared_one_is_refused() {
    for router in [
        Router::<()>::new()
            .mount(object_and_its_head())
            .mount(kynos::routes![object_head]),
        Router::<()>::new()
            .mount(kynos::routes![object_head])
            .mount(object_and_its_head()),
    ] {
        let located = violations_like(
            &router,
            |error| matches!(error, RouterError::HeadDescribedTwice { path } if path == "/objects/current"),
        );
        assert_eq!(located, ["#/paths/~1objects~1current/head"]);
        assert!(router.openapi().is_err());
    }
}

/// Only a `GET` answers a HEAD, so describing one from any other method is
/// refused at that operation.
#[test]
fn a_head_described_by_another_method_is_refused() {
    let router = Router::<()>::new().mount(
        EndpointBuilder::new(
            kynos::openapi::Method::Post,
            kynos::openapi::PathTemplate::parse("/alpha").expect("a valid path"),
            alpha,
        )
        .describe_head("head_alpha"),
    );

    let located = violations_like(&router, |error| {
        matches!(
            error,
            RouterError::HeadWithoutGet { method: kynos::openapi::Method::Post, path } if path == "/alpha"
        )
    });
    assert_eq!(located, ["#/paths/~1alpha/post"]);
}

// --- The case a derived operationId is published in -------------------------

/// Named by the handler, and describing a HEAD named after it.
#[kynos::get("/cased/derived", head)]
async fn get_cased_report() -> NoContent {
    NoContent
}

/// Named by the handler, and describing a HEAD named by hand.
#[kynos::get("/cased/half", head = "probe_cased_half")]
async fn get_cased_half() -> NoContent {
    NoContent
}

/// Named by hand, the HEAD too.
#[kynos::get(
    "/cased/written",
    operation_id = "fetch_cased_written",
    head = "probe_cased_written"
)]
async fn get_cased_written() -> NoContent {
    NoContent
}

/// Each `operationId` the document publishes, by `paths` key and method.
fn operation_ids(document: &Document) -> BTreeSet<String> {
    document
        .paths
        .items
        .iter()
        .flat_map(|(path, item)| {
            [kynos::openapi::Method::Get, kynos::openapi::Method::Head]
                .into_iter()
                .filter_map(move |method| {
                    let id = item.operation(method)?.operation_id.clone()?;
                    Some(format!("{} {path} {id}", method.as_wire_str()))
                })
        })
        .collect()
}

/// A case recases exactly what the framework derived: the handler's name and
/// the HEAD a bare `head` names after it. What was written -- `operation_id`,
/// `head = "..."` and the builder's -- is published as written, and a router
/// that sets no case publishes each name as derived.
#[test]
fn a_case_recases_only_the_operation_ids_the_framework_derived() {
    use kynos::router::operation::OperationIdCase;

    let described = |case: Option<OperationIdCase>| {
        let router = Router::<()>::new()
            .mount(kynos::routes![
                get_cased_report,
                get_cased_half,
                get_cased_written
            ])
            .mount(object_and_its_head());
        let router = match case {
            Some(case) => router.operation_id_case(case),
            None => router,
        };
        operation_ids(&router.openapi().expect("a describable router"))
    };
    let expected = |derived: [&str; 3]| {
        let [get, head, half] = derived;
        [
            format!("GET /cased/derived {get}"),
            format!("HEAD /cased/derived {head}"),
            format!("GET /cased/half {half}"),
            "HEAD /cased/half probe_cased_half".to_owned(),
            "GET /cased/written fetch_cased_written".to_owned(),
            "HEAD /cased/written probe_cased_written".to_owned(),
            "GET /objects/current get_object".to_owned(),
            "HEAD /objects/current head_object".to_owned(),
        ]
        .into_iter()
        .collect::<BTreeSet<_>>()
    };

    let as_written = ["get_cased_report", "head_cased_report", "get_cased_half"];
    assert_eq!(described(None), expected(as_written));
    assert_eq!(
        described(Some(OperationIdCase::AsWritten)),
        expected(as_written)
    );
    assert_eq!(
        described(Some(OperationIdCase::LowerCamel)),
        expected(["getCasedReport", "headCasedReport", "getCasedHalf"])
    );
    assert_eq!(
        described(Some(OperationIdCase::UpperCamel)),
        expected(["GetCasedReport", "HeadCasedReport", "GetCasedHalf"])
    );
}

/// Named by hand as `get_cased_report` is once recased.
#[kynos::post("/cased/copy", operation_id = "getCasedReport")]
async fn copy_cased_report() -> NoContent {
    NoContent
}

/// Uniqueness is the published names': a derived name that only collides
/// with a written one once recased is a repeated `operationId`, and is not
/// one before.
#[test]
fn a_recased_operation_id_repeating_a_written_one_is_refused() {
    use kynos::{openapi::SpecError, router::operation::OperationIdCase};

    let repeated = |router: &Router<()>| {
        violations_like(router, |error| {
            matches!(
                error,
                RouterError::Spec(SpecError::DuplicateOperationId { operation_id, .. })
                    if operation_id == "getCasedReport"
            )
        })
    };
    let router = || Router::<()>::new().mount(kynos::routes![get_cased_report, copy_cased_report]);

    assert_eq!(repeated(&router()), [] as [String; 0]);
    let cased = router().operation_id_case(OperationIdCase::LowerCamel);
    assert_eq!(repeated(&cased).len(), 1);
    assert!(cased.openapi().is_err());
}

/// One problem type two operations answer with.
#[derive(Debug, thiserror::Error, ApiError)]
enum StockError {
    #[error("the item is out of stock")]
    #[problem(
        status = 409,
        type = "https://errors.example.com/orders/out-of-stock",
        title = "Out of stock"
    )]
    OutOfStock,
}

#[kynos::get("/stock/first")]
async fn first_stock() -> Result<NoContent, StockError> {
    Err(StockError::OutOfStock)
}

#[kynos::get("/stock/second")]
async fn second_stock() -> Result<NoContent, StockError> {
    Err(StockError::OutOfStock)
}

/// The recovery's 500 and the `ApiError`'s 409 are each written once under
/// `components/responses`, named for the problem they carry, and every
/// operation refers to that one component, which says what the operation's
/// own response said and leaves the document valid.
#[test]
fn a_problem_the_framework_writes_at_two_operations_is_one_named_component() {
    use kynos::openapi::{Ref, RefOr, validate::Validator};

    let document = Router::<()>::new()
        .catch_panics()
        .mount(kynos::routes![first_stock, second_stock])
        .openapi()
        .expect("a describable router");
    let written = inlined(document.clone());

    for (status, name) in [
        ("409", "OutOfStockProblemStatus409"),
        ("500", "ProblemStatus500"),
    ] {
        let shared = document.components.responses.get(name).unwrap_or_else(|| {
            panic!("no {name} among {:?}", document.components.responses.keys())
        });
        assert!(
            shared
                .as_item()
                .is_some_and(|response| response.content.contains_key("application/problem+json")),
            "{name} is the problem response itself"
        );
        for path in ["/stock/first", "/stock/second"] {
            let operation = |document: &Document| {
                document.paths.items[path]
                    .operation(kynos::openapi::Method::Get)
                    .expect("a described GET")
                    .responses
                    .responses[status]
                    .clone()
            };
            assert_eq!(
                operation(&document),
                RefOr::Ref(Ref::response(name)),
                "{path}"
            );
            assert_eq!(&operation(&written), shared, "{path}");
        }
    }

    let version = document.spec_version().unwrap_or_default();
    assert_eq!(Validator::new(version).validate(&document), []);
}
