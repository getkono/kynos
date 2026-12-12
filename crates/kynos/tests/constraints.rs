//! That a field's `#[schema(...)]` constraints are what `Json` enforces, and
//! every other input that deserializes a `Schema` type with it.
//!
//! A constraint is one declaration with two projections: the keyword the
//! description emits, and the check the derive generates after
//! deserialization. Each document below is read both ways — by `Json<T>`, and
//! by a real JSON Schema validator over the schema `T` emits — and the two must
//! agree on whether it is admitted. Where the body is refused, the refusal is a
//! 422 keyed by the JSON Pointer of the member that broke its bound.

// `test-util` carries the JSON Schema validator, which is what makes this a
// check against an oracle rather than an assertion written from the derive.
#![cfg(all(feature = "macros", feature = "json", feature = "test-util"))]

use std::collections::{BTreeMap, BTreeSet, HashMap};

use kynos::{
    Schema,
    error::rejection::BodyRejection,
    extract::{FromRequest, body::json::Json},
    http::{HeaderValue, Request, body::Body, header},
    schema::{Schema as SchemaTrait, constraints::ConstraintProblem},
};
use serde::Deserialize;
use serde_json::{Value, json};

/// The schema `T` emits, with everything it refers to reachable from the root.
fn emitted<T: SchemaTrait>() -> Value {
    let mut registry = kynos::schema::registry::Registry::new();
    let body = T::schema(&mut registry);

    let mut root = serde_json::to_value(body).expect("a schema serializes");
    let components =
        serde_json::to_value(registry.into_components()).expect("the components serialize");
    root.as_object_mut()
        .expect("a derived schema is an object")
        .insert("components".to_owned(), components);
    root
}

/// Extracts `T` from `request`, as a handler's last argument is.
async fn extract<T: FromRequest<()>>(request: Request) -> Result<T, T::Rejection> {
    let (mut parts, body) = request.into_parts();
    T::from_request(&mut parts, body, &()).await
}

/// What `Json<T>` makes of `document`: `None` where it is admitted, and the
/// failures keyed by pointer where it is refused as not fitting its schema.
async fn read<T>(document: &Value) -> Option<BTreeMap<String, String>>
where
    Json<T>: FromRequest<(), Rejection = BodyRejection>,
{
    let bytes = serde_json::to_vec(document).expect("a document serializes");
    let mut request = Request::new(Body::from_bytes(bytes::Bytes::from(bytes)));
    request.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );

    match extract::<Json<T>>(request).await {
        Ok(_) => None,
        Err(BodyRejection::Schema { failures, .. }) => Some(failures),
        Err(other) => panic!("a well-formed document refused as something else: {other:?}"),
    }
}

/// Holds `Json<T>` to the validator over `document`, and returns where it
/// refused the document, if it did.
async fn agree<T>(document: Value) -> Option<Vec<String>>
where
    T: SchemaTrait,
    Json<T>: FromRequest<(), Rejection = BodyRejection>,
{
    let schema = emitted::<T>();
    let validator =
        jsonschema::draft202012::new(&schema).expect("an emitted schema compiles as draft 2020-12");
    let admitted = validator.is_valid(&document);
    let refused = read::<T>(&document).await;

    assert_eq!(
        admitted,
        refused.is_none(),
        "the validator and `Json` disagree on {document}: refused at {refused:?}\nschema: {schema}"
    );
    refused.map(|failures| failures.into_keys().collect())
}

/// Asserts `document` is admitted.
async fn admits<T>(document: Value)
where
    T: SchemaTrait,
    Json<T>: FromRequest<(), Rejection = BodyRejection>,
{
    assert_eq!(agree::<T>(document).await, None);
}

/// Asserts `document` is refused at exactly `pointers`.
async fn refuses<T>(document: Value, pointers: &[&str])
where
    T: SchemaTrait,
    Json<T>: FromRequest<(), Rejection = BodyRejection>,
{
    let expected: Vec<String> = pointers.iter().map(|&pointer| pointer.to_owned()).collect();
    assert_eq!(agree::<T>(document).await, Some(expected));
}

/// A member that carries a bound of its own, reached through each container.
#[derive(Debug, Schema, Deserialize)]
struct Line {
    #[schema(minimum = 1)]
    quantity: u32,
}

/// Every enforced keyword, on every kind of value that takes one.
#[derive(Debug, Schema, Deserialize)]
struct Order {
    #[schema(min_length = 2, max_length = 4)]
    name: String,
    #[schema(minimum = 1, maximum = 10)]
    seats: u32,
    #[schema(exclusive_minimum = 0, exclusive_maximum = 1)]
    ratio: f64,
    #[schema(multiple_of = 5)]
    step: i64,
    #[schema(min_items = 1, max_items = 2, unique_items)]
    tags: Vec<String>,
    #[schema(max_length = 3)]
    #[serde(default)]
    nickname: Option<String>,
    first: Line,
    lines: Vec<Line>,
    #[serde(rename = "by/sku")]
    by_sku: BTreeMap<String, Line>,
}

fn order() -> Value {
    json!({
        "name": "abc",
        "seats": 3,
        "ratio": 0.5,
        "step": 10,
        "tags": ["a", "b"],
        "nickname": null,
        "first": { "quantity": 1 },
        "lines": [{ "quantity": 1 }, { "quantity": 2 }],
        "by/sku": { "x~y": { "quantity": 1 } },
    })
}

/// `order()` with `member` replaced by `value`.
fn order_with(member: &str, value: Value) -> Value {
    let mut document = order();
    document[member] = value;
    document
}

#[tokio::test]
async fn a_document_inside_every_bound_is_admitted() {
    admits::<Order>(order()).await;
    admits::<Order>(order_with("nickname", json!("abc"))).await;
    admits::<Order>(order_with("name", json!("ab"))).await;
    admits::<Order>(order_with("seats", json!(10))).await;
    admits::<Order>(order_with("seats", json!(1))).await;
    admits::<Order>(order_with("tags", json!(["a"]))).await;
}

#[tokio::test]
async fn a_string_is_bounded_in_characters_not_bytes() {
    // Four characters, twelve bytes in UTF-8.
    admits::<Order>(order_with("name", json!("ééé€"))).await;
    refuses::<Order>(order_with("name", json!("a")), &["/name"]).await;
    refuses::<Order>(order_with("name", json!("abcde")), &["/name"]).await;
}

#[tokio::test]
async fn a_number_is_held_to_its_inclusive_and_exclusive_bounds() {
    refuses::<Order>(order_with("seats", json!(0)), &["/seats"]).await;
    refuses::<Order>(order_with("seats", json!(11)), &["/seats"]).await;
    refuses::<Order>(order_with("ratio", json!(0)), &["/ratio"]).await;
    refuses::<Order>(order_with("ratio", json!(1)), &["/ratio"]).await;
    refuses::<Order>(order_with("step", json!(12)), &["/step"]).await;
    admits::<Order>(order_with("step", json!(-15))).await;
}

#[tokio::test]
async fn an_array_is_held_to_its_length_and_uniqueness() {
    refuses::<Order>(order_with("tags", json!([])), &["/tags"]).await;
    refuses::<Order>(order_with("tags", json!(["a", "b", "c"])), &["/tags"]).await;
    refuses::<Order>(order_with("tags", json!(["a", "a"])), &["/tags"]).await;
}

#[tokio::test]
async fn an_optional_value_is_bounded_only_when_present() {
    refuses::<Order>(order_with("nickname", json!("abcd")), &["/nickname"]).await;
}

#[tokio::test]
async fn a_nested_bound_is_reported_at_the_member_that_broke_it() {
    refuses::<Order>(
        order_with("first", json!({ "quantity": 0 })),
        &["/first/quantity"],
    )
    .await;
    refuses::<Order>(
        order_with("lines", json!([{ "quantity": 1 }, { "quantity": 0 }])),
        &["/lines/1/quantity"],
    )
    .await;
    // RFC 6901 escapes `~` and `/` in a member name.
    refuses::<Order>(
        order_with("by/sku", json!({ "x~y": { "quantity": 0 } })),
        &["/by~1sku/x~0y/quantity"],
    )
    .await;
}

#[tokio::test]
async fn every_broken_bound_is_reported() {
    let mut document = order();
    document["name"] = json!("a");
    document["seats"] = json!(0);
    document["lines"] = json!([{ "quantity": 0 }]);
    refuses::<Order>(document, &["/lines/0/quantity", "/name", "/seats"]).await;
}

/// A map a webhook sends as headers, which lends its kind to a newtype.
#[derive(Debug, Schema, Deserialize)]
struct Headers(BTreeMap<String, String>);

/// Maps bounded by how many properties they hold: plainly, as an `Option`,
/// and through a newtype.
#[derive(Debug, Schema, Deserialize)]
struct Webhook {
    #[schema(min_properties = 1, max_properties = 2)]
    headers: BTreeMap<String, String>,
    #[schema(max_properties = 1)]
    #[serde(default)]
    labels: Option<HashMap<String, u32>>,
    #[schema(max_properties = 1)]
    extra: Headers,
}

#[tokio::test]
async fn a_map_is_held_to_how_many_properties_it_holds() {
    let webhook = json!({ "headers": { "a": "1" }, "labels": null, "extra": {} });
    admits::<Webhook>(webhook.clone()).await;

    let with = |member: &str, value: Value| {
        let mut document = webhook.clone();
        document[member] = value;
        document
    };
    admits::<Webhook>(with("headers", json!({ "a": "1", "b": "2" }))).await;
    admits::<Webhook>(with("labels", json!({ "a": 1 }))).await;
    refuses::<Webhook>(with("headers", json!({})), &["/headers"]).await;
    refuses::<Webhook>(
        with("headers", json!({ "a": "1", "b": "2", "c": "3" })),
        &["/headers"],
    )
    .await;
    refuses::<Webhook>(with("labels", json!({ "a": 1, "b": 2 })), &["/labels"]).await;
    refuses::<Webhook>(with("extra", json!({ "a": "1", "b": "2" })), &["/extra"]).await;
}

/// Items and values bounded without a newtype: a list, a set, an `Option` of
/// a map, a list of lists, and a list of a type that bounds itself.
#[derive(Debug, Schema, Deserialize)]
struct Labelled {
    #[schema(max_items = 3, items(min_length = 1, max_length = 4))]
    labels: Vec<String>,
    #[schema(items(maximum = 9))]
    slots: BTreeSet<u32>,
    #[schema(max_properties = 2, values(max_length = 3))]
    #[serde(default)]
    headers: Option<BTreeMap<String, String>>,
    #[schema(items(max_items = 2, items(minimum = 1)))]
    grid: Vec<Vec<i32>>,
    #[schema(items(max_length = 4))]
    skus: Vec<Sku>,
}

fn labelled() -> Value {
    json!({
        "labels": ["a", "abcd"],
        "slots": [0, 9],
        "headers": { "x-a": "abc" },
        "grid": [[1, 2], []],
        "skus": ["abcd"],
    })
}

#[tokio::test]
async fn each_item_and_value_is_held_to_the_bounds_listed_for_it() {
    let with = |member: &str, value: Value| {
        let mut document = labelled();
        document[member] = value;
        document
    };
    admits::<Labelled>(labelled()).await;
    admits::<Labelled>(with("headers", json!(null))).await;

    refuses::<Labelled>(with("labels", json!(["a", ""])), &["/labels/1"]).await;
    refuses::<Labelled>(
        with("labels", json!(["abcde", "a", ""])),
        &["/labels/0", "/labels/2"],
    )
    .await;
    // The list's own bound and its items' are told apart.
    refuses::<Labelled>(with("labels", json!(["a", "a", "a", "a"])), &["/labels"]).await;
    // A set's item is reported at the set.
    refuses::<Labelled>(with("slots", json!([1, 10])), &["/slots"]).await;
    refuses::<Labelled>(
        with("headers", json!({ "x/a": "abcd" })),
        &["/headers/x~1a"],
    )
    .await;
    refuses::<Labelled>(with("grid", json!([[1], [1, 0]])), &["/grid/1/1"]).await;
    refuses::<Labelled>(with("grid", json!([[1, 1, 1]])), &["/grid/0"]).await;
    // The item type's own bound still holds beside the one listed for it.
    refuses::<Labelled>(
        with("skus", json!(["ab", "abcde"])),
        &["/skus/0", "/skus/1"],
    )
    .await;
}

/// A map key that gives no member name, so the default `MapKey::as_member`.
#[derive(Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Opaque(String);

impl SchemaTrait for Opaque {
    fn schema(registry: &mut kynos::schema::registry::Registry) -> kynos::openapi::Schema {
        String::schema(registry)
    }
}

impl kynos::schema::MapKey for Opaque {}

#[derive(Debug, Schema, Deserialize)]
struct Unnamed {
    #[schema(values(max_length = 3))]
    by_opaque: BTreeMap<Opaque, String>,
}

#[tokio::test]
async fn a_value_whose_key_names_no_member_is_reported_at_the_map() {
    admits::<Unnamed>(json!({ "by_opaque": { "a": "abc" } })).await;
    // With no member name, a pointer cannot reach the value, so the map
    // holding it is where it broke.
    refuses::<Unnamed>(
        json!({ "by_opaque": { "a": "abcd", "b": "abc" } }),
        &["/by_opaque"],
    )
    .await;
}

/// A list bound item by item is described with the bounds under `items`,
/// beside what the item type emits; a map with them under
/// `additionalProperties`.
#[test]
fn an_item_bound_is_described_under_items_and_a_value_bound_under_additional_properties() {
    let schema = emitted::<Labelled>();
    let properties = &schema["properties"];
    assert_eq!(
        properties["labels"],
        json!({
            "type": "array",
            "maxItems": 3,
            "items": { "type": "string", "minLength": 1, "maxLength": 4 },
        })
    );
    assert_eq!(
        properties["headers"]["additionalProperties"],
        json!({ "type": "string", "maxLength": 3 })
    );
    assert_eq!(properties["skus"]["items"]["maxLength"], json!(4));
}

/// A newtype, which is its member's value on the wire.
#[derive(Debug, Schema, Deserialize)]
struct Sku(#[schema(min_length = 3)] String);

/// A tuple struct, whose members are positions in an array.
#[derive(Debug, Schema, Deserialize)]
struct Range(#[schema(minimum = 0)] i32, #[schema(maximum = 9)] i32);

/// A flattened member, whose members are the parent's own.
#[derive(Debug, Schema, Deserialize)]
struct Tagged {
    sku: Sku,
    range: Range,
    #[serde(flatten)]
    line: Line,
}

#[tokio::test]
async fn a_newtype_a_tuple_and_a_flattened_member_report_where_the_wire_puts_them() {
    let tagged = json!({ "sku": "abc", "range": [0, 9], "quantity": 1 });
    admits::<Tagged>(tagged.clone()).await;

    let mut short = tagged.clone();
    short["sku"] = json!("ab");
    refuses::<Tagged>(short, &["/sku"]).await;

    let mut out_of_range = tagged.clone();
    out_of_range["range"] = json!([-1, 10]);
    refuses::<Tagged>(out_of_range, &["/range/0", "/range/1"]).await;

    let mut flattened = tagged;
    flattened["quantity"] = json!(0);
    refuses::<Tagged>(flattened, &["/quantity"]).await;
}

/// A transparent struct, which is its one named member on the wire.
#[derive(Debug, Schema, Deserialize)]
#[serde(transparent)]
struct Code {
    value: String,
}

/// Whether `$ty` implements `$kind`: the inherent constant exists only under
/// the bound, and shadows the trait's where it does.
macro_rules! implements {
    ($ty:ty: $kind:path) => {{
        struct Probe<T: ?Sized>(std::marker::PhantomData<T>);
        // Each probe reads one of the two constants, so the other is unused.
        #[allow(dead_code)]
        trait Otherwise {
            const IMPLEMENTS: bool = false;
        }
        impl<T: ?Sized> Otherwise for Probe<T> {}
        #[allow(dead_code)]
        impl<T: ?Sized + $kind> Probe<T> {
            const IMPLEMENTS: bool = true;
        }
        <Probe<$ty>>::IMPLEMENTS
    }};
}

/// A derived type takes its member's kind only where it is that member on the
/// wire, so a bound written on a field of the type applies to the member: a
/// one-member tuple struct and a transparent struct do, and a struct with a
/// named member or a tuple of two, which are an object and an array, do not.
#[test]
fn only_a_type_that_is_its_member_on_the_wire_takes_its_kind() {
    use kynos::schema::constraints::{Numeric, Textual};

    assert!(implements!(Sku: Textual));
    assert!(implements!(Code: Textual));
    assert!(!implements!(Line: Numeric));
    assert!(!implements!(Range: Numeric));
}

/// A temperature serde reads as a bare number, whatever its sign.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
struct Kelvin(f64);

impl From<&Kelvin> for f64 {
    fn from(kelvin: &Kelvin) -> Self {
        kelvin.0
    }
}

/// A code serde reads as a bare string, whatever its length.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
struct Ticket(String);

impl From<&Ticket> for Sku {
    fn from(ticket: &Ticket) -> Self {
        Sku(ticket.0.clone())
    }
}

/// Fields described as another type: one under a bound of its own, and one
/// under the bound the type it names declares.
#[derive(Debug, Schema, Deserialize)]
struct Reading {
    #[schema(as = f64, minimum = 0)]
    temperature: Kelvin,
    #[schema(as = Sku)]
    ticket: Ticket,
}

#[tokio::test]
async fn a_field_described_as_another_type_is_held_to_what_that_type_states() {
    let reading = json!({ "temperature": 1.5, "ticket": "abc" });
    admits::<Reading>(reading.clone()).await;

    let mut cold = reading.clone();
    cold["temperature"] = json!(-1);
    refuses::<Reading>(cold, &["/temperature"]).await;

    let mut short = reading;
    short["ticket"] = json!("ab");
    refuses::<Reading>(short, &["/ticket"]).await;
}

/// A code serde reads as a bare string, standing in for a type from another
/// crate: nothing here implements `From<&Voucher>` for a type it describes.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
struct Voucher(String);

impl Voucher {
    fn code(&self) -> String {
        self.0.clone()
    }

    fn sku(&self) -> Sku {
        Sku(self.0.clone())
    }
}

/// Fields converted through a named function rather than `From`: one under a
/// bound of its own, and one under the bound the type it names declares.
#[derive(Debug, Schema, Deserialize)]
struct Redemption {
    #[schema(as = String, via = Voucher::code, max_length = 4)]
    voucher: Voucher,
    #[schema(as = Sku, via = Voucher::sku)]
    item: Voucher,
}

#[tokio::test]
async fn a_field_converted_through_a_named_function_is_held_to_what_its_type_states() {
    let redemption = json!({ "voucher": "abcd", "item": "abc" });
    admits::<Redemption>(redemption.clone()).await;

    let mut long = redemption.clone();
    long["voucher"] = json!("abcde");
    refuses::<Redemption>(long, &["/voucher"]).await;

    let mut short = redemption;
    short["item"] = json!("ab");
    refuses::<Redemption>(short, &["/item"]).await;
}

/// A count serde reads as a number, which is a kind of its own.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
struct Count(u32);

impl kynos::schema::constraints::Numeric for Count {
    fn number(&self) -> Option<f64> {
        Some(f64::from(self.0))
    }
}

impl From<&Count> for String {
    fn from(count: &Count) -> Self {
        count.0.to_string()
    }
}

/// A newtype over a member described as another type.
#[derive(Debug, Schema, Deserialize)]
struct Headcount(#[schema(as = String)] Count);

/// A newtype whose member is described as another type takes no kind: not its
/// member's, which is not what the description states, and not the described
/// type's, which the member is not.
#[test]
fn a_member_described_as_another_type_lends_no_kind() {
    use kynos::schema::constraints::{Numeric, Textual};

    assert!(implements!(Count: Numeric));
    assert!(!implements!(Headcount: Numeric));
    assert!(!implements!(Headcount: Textual));
}

/// Strings carrying content of their own: base64 bytes under a length bound,
/// a document embedded as text, and a newtype that lends its string's kind.
#[derive(Debug, Schema, Deserialize)]
struct Upload {
    #[schema(
        content_encoding = "base64",
        content_media_type = "application/x-bittorrent",
        max_length = 8
    )]
    torrent: String,
    #[schema(content_media_type = "application/json")]
    #[serde(default)]
    manifest: Option<String>,
    #[schema(content_encoding = "base64url")]
    sku: Sku,
}

/// `contentEncoding` and `contentMediaType` are annotations in draft 2020-12,
/// so the description carries them and neither side asserts them: content
/// that does not decode is admitted by the validator and by `Json` alike,
/// while a bound beside them is still enforced.
#[tokio::test]
async fn a_content_annotation_is_described_and_asserted_by_neither_side() {
    let schema = emitted::<Upload>();
    let properties = &schema["properties"];
    assert_eq!(
        properties["torrent"],
        json!({
            "type": "string",
            "maxLength": 8,
            "contentEncoding": "base64",
            "contentMediaType": "application/x-bittorrent",
        })
    );
    assert_eq!(
        properties["manifest"]["contentMediaType"],
        json!("application/json")
    );
    assert_eq!(properties["manifest"].get("contentEncoding"), None);
    assert_eq!(properties["sku"]["contentEncoding"], json!("base64url"));
    assert_eq!(properties["sku"]["$ref"], json!("#/components/schemas/Sku"));

    let upload = json!({ "torrent": "QUJD", "manifest": "{}", "sku": "abc" });
    admits::<Upload>(upload.clone()).await;

    let mut undecodable = upload.clone();
    undecodable["torrent"] = json!("!!");
    undecodable["manifest"] = json!("not json");
    undecodable["sku"] = json!("a b c");
    admits::<Upload>(undecodable).await;

    let mut long = upload;
    long["torrent"] = json!("QUJDREVGR0hJ");
    refuses::<Upload>(long, &["/torrent"]).await;
}

/// Limits an application enforces elsewhere, which a bound names rather than
/// restates.
mod limits {
    pub(super) const MAX_TAGS: usize = 2;
    pub(super) const FLOOR: i8 = -3;
}

const CEILING: f32 = 7.5;

/// Each bound named by a `const` path or computed by a `const` expression.
#[derive(Debug, Schema, Deserialize)]
struct Limited {
    #[schema(max_length = limits::MAX_TAGS + 1)]
    name: String,
    #[schema(minimum = limits::FLOOR, exclusive_maximum = CEILING)]
    level: f64,
    #[schema(maximum = i16::MAX, multiple_of = limits::MAX_TAGS)]
    even: i32,
    #[schema(min_items = limits::MAX_TAGS - 1, max_items = limits::MAX_TAGS)]
    tags: Vec<String>,
}

/// A bound written as a `const` is the same value on both sides: the keyword
/// the description emits, and the check `Json` runs.
#[tokio::test]
async fn a_bound_named_by_a_const_is_described_and_enforced_as_its_value() {
    let properties = &emitted::<Limited>()["properties"];
    assert_eq!(properties["name"]["maxLength"], json!(3));
    assert_eq!(properties["level"]["minimum"], json!(-3.0));
    assert_eq!(properties["level"]["exclusiveMaximum"], json!(7.5));
    assert_eq!(properties["even"]["maximum"], json!(32767.0));
    assert_eq!(properties["even"]["multipleOf"], json!(2.0));
    assert_eq!(properties["tags"]["minItems"], json!(1));
    assert_eq!(properties["tags"]["maxItems"], json!(2));

    let limited = json!({ "name": "abc", "level": -3, "even": 32766, "tags": ["a", "b"] });
    admits::<Limited>(limited.clone()).await;

    let mut broken = limited;
    broken["name"] = json!("abcd");
    broken["level"] = json!(7.5);
    broken["even"] = json!(32767);
    broken["tags"] = json!([]);
    refuses::<Limited>(broken, &["/even", "/level", "/name", "/tags"]).await;
}

/// A bound the application parenthesized is its own expression, which the
/// expansion must not make a redundant argument that `unused_parens` warns on.
#[deny(unused_parens)]
mod parenthesized {
    use kynos::Schema;

    use super::limits;

    #[derive(Schema)]
    pub(super) struct Bounded {
        #[schema(max_length = (limits::MAX_TAGS + 1))]
        pub(super) name: String,
        #[schema(minimum = (limits::FLOOR))]
        pub(super) level: f64,
    }
}

/// A parenthesized bound describes the value inside the parentheses.
#[test]
fn a_parenthesized_const_bound_is_described_as_its_value() {
    let properties = &emitted::<parenthesized::Bounded>()["properties"];
    assert_eq!(properties["name"]["maxLength"], json!(3));
    assert_eq!(properties["level"]["minimum"], json!(-3.0));
}

/// Externally tagged, the default: a payload sits under its variant's name.
#[derive(Debug, Schema, Deserialize)]
#[serde(rename_all = "snake_case")]
enum External {
    Named {
        #[schema(maximum = 5)]
        size: u8,
    },
    Wrapped(Line),
    Pair(#[schema(min_length = 1)] String, Line),
}

/// Internally tagged: a variant's members sit beside the tag.
#[derive(Debug, Schema, Deserialize)]
#[serde(tag = "kind")]
enum Internal {
    Named {
        #[schema(maximum = 5)]
        size: u8,
    },
    Wrapped(Line),
}

/// Adjacently tagged: a payload sits under the content member.
#[derive(Debug, Schema, Deserialize)]
#[serde(tag = "kind", content = "body")]
enum Adjacent {
    Named {
        #[schema(maximum = 5)]
        size: u8,
    },
    Pair(#[schema(min_length = 1)] String, Line),
}

#[tokio::test]
async fn an_enum_reports_where_its_tagging_puts_the_payload() {
    admits::<External>(json!({ "named": { "size": 5 } })).await;
    refuses::<External>(json!({ "named": { "size": 6 } }), &["/named/size"]).await;
    refuses::<External>(
        json!({ "wrapped": { "quantity": 0 } }),
        &["/wrapped/quantity"],
    )
    .await;
    refuses::<External>(
        json!({ "pair": ["", { "quantity": 0 }] }),
        &["/pair/0", "/pair/1/quantity"],
    )
    .await;

    admits::<Internal>(json!({ "kind": "Named", "size": 5 })).await;
    refuses::<Internal>(json!({ "kind": "Named", "size": 6 }), &["/size"]).await;
    refuses::<Internal>(json!({ "kind": "Wrapped", "quantity": 0 }), &["/quantity"]).await;

    admits::<Adjacent>(json!({ "kind": "Named", "body": { "size": 5 } })).await;
    refuses::<Adjacent>(
        json!({ "kind": "Named", "body": { "size": 6 } }),
        &["/body/size"],
    )
    .await;
    refuses::<Adjacent>(
        json!({ "kind": "Pair", "body": ["", { "quantity": 1 }] }),
        &["/body/0"],
    )
    .await;
}

fn three() -> u32 {
    3
}

/// Members serde fills when the document leaves them out, which the emitted
/// schema therefore leaves out of `required`.
#[derive(Debug, Schema, Deserialize)]
struct Profile {
    /// `String::default()` breaks this bound itself.
    #[serde(default)]
    #[schema(min_length = 1)]
    name: String,
    /// The filled value meets this bound, so a value breaking it was sent.
    #[serde(default)]
    #[schema(max_length = 3)]
    code: String,
    #[serde(default = "three")]
    #[schema(minimum = 1)]
    retries: u32,
    /// The filled value breaks `min_length` alone, so a value breaking
    /// `max_length` was sent.
    #[serde(default)]
    #[schema(min_length = 1, max_length = 3)]
    label: String,
    /// The filled value breaks `minimum` alone, so a value breaking it and
    /// `multiple_of` too was sent, although both are reported at one place.
    #[serde(default)]
    #[schema(minimum = 1, multiple_of = 2)]
    parity: i32,
    /// The same, one member down: the filled value's own member breaks
    /// `minimum` alone.
    #[serde(default)]
    stride: Stride,
    /// The same through an alias, whose failures are all moved to the
    /// object holding it.
    #[serde(default)]
    tally: Tally,
    /// The same through a set, whose members' failures are all moved to the
    /// set: the filled set's one member breaks `minimum` alone.
    #[serde(default = "evens")]
    evens: BTreeSet<Even>,
}

#[derive(Debug, Default, Schema, Deserialize)]
struct Stride {
    #[schema(minimum = 1, multiple_of = 2)]
    step: i32,
}

#[derive(Debug, Default, Schema, Deserialize)]
struct Tally {
    #[serde(alias = "n")]
    #[schema(minimum = 1, multiple_of = 2)]
    count: i32,
}

#[derive(Debug, Schema, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Even {
    #[schema(minimum = 1, multiple_of = 2)]
    value: i32,
}

fn evens() -> BTreeSet<Even> {
    BTreeSet::from([Even { value: 0 }])
}

/// A container default whose filled value breaks a member's bound.
#[derive(Debug, Default, Schema, Deserialize)]
#[serde(default)]
struct Paging {
    #[schema(minimum = 1)]
    page: u32,
}

/// A container default whose filled value meets the member's bound.
#[derive(Debug, Schema, Deserialize)]
#[serde(default)]
struct Window {
    #[schema(minimum = 1)]
    size: u32,
}

impl Default for Window {
    fn default() -> Self {
        Self { size: 10 }
    }
}

/// A generic container: `Vec<T>` is `Default` whatever `T` is, so the check
/// reaches the value `items` is filled with, and `extra`'s is out of reach
/// where nothing bounds `T` by `Default`, which still compiles.
#[derive(Debug, Schema, Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    #[schema(min_items = 1)]
    items: Vec<T>,
    #[serde(default)]
    extra: T,
}

#[tokio::test]
async fn a_member_serde_filled_is_not_refused_for_its_filled_value() {
    admits::<Profile>(json!({})).await;
    admits::<Paging>(json!({})).await;
    admits::<Window>(json!({})).await;
    admits::<Envelope<String>>(json!({})).await;
}

#[tokio::test]
async fn a_defaulted_member_is_held_to_its_bounds_where_its_filled_value_meets_them() {
    refuses::<Profile>(json!({ "code": "abcd" }), &["/code"]).await;
    refuses::<Profile>(json!({ "retries": 0 }), &["/retries"]).await;
    refuses::<Profile>(json!({ "label": "abcdef" }), &["/label"]).await;
    refuses::<Profile>(json!({ "parity": -1 }), &["/parity"]).await;
    refuses::<Profile>(json!({ "stride": { "step": -1 } }), &["/stride/step"]).await;
    refuses::<Profile>(json!({ "tally": { "n": -1 } }), &["/tally"]).await;
    refuses::<Profile>(json!({ "evens": [{ "value": -1 }] }), &["/evens"]).await;
    refuses::<Window>(json!({ "size": 0 }), &["/size"]).await;
}

/// A field and a variant serde also reads under an `alias`.
#[derive(Debug, Schema, Deserialize)]
struct Account {
    #[serde(alias = "nick")]
    #[schema(max_length = 3)]
    handle: String,
}

#[derive(Debug, Schema, Deserialize)]
struct Holder {
    account: Account,
}

#[derive(Debug, Schema, Deserialize)]
enum Shape {
    #[serde(alias = "sq")]
    Square {
        #[schema(maximum = 5)]
        side: u8,
    },
}

#[tokio::test]
async fn a_member_read_under_an_alias_is_reported_at_the_object_holding_it() {
    // Which name the document used is gone once it is read, so the pointer
    // names the object, which the document does hold.
    refuses::<Account>(json!({ "nick": "abcd" }), &[""]).await;
    refuses::<Account>(json!({ "handle": "abcd" }), &[""]).await;
    refuses::<Holder>(json!({ "account": { "nick": "abcd" } }), &["/account"]).await;
    refuses::<Shape>(json!({ "sq": { "side": 6 } }), &[""]).await;
    admits::<Shape>(json!({ "Square": { "side": 5 } })).await;
}

/// A map key bounded through `MapKey::key_constraints`, which the description
/// emits as `propertyNames`.
#[derive(Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Code3(String);

impl SchemaTrait for Code3 {
    fn schema(registry: &mut kynos::schema::registry::Registry) -> kynos::openapi::Schema {
        String::schema(registry)
    }
}

impl kynos::schema::MapKey for Code3 {
    fn key_constraints() -> kynos::schema::constraints::Constraints {
        let mut constraints = kynos::schema::constraints::Constraints::default();
        constraints.min_length = Some(2);
        constraints.max_length = Some(3);
        constraints
    }

    fn as_member(&self) -> Option<&str> {
        Some(&self.0)
    }
}

#[derive(Debug, Schema, Deserialize)]
struct Catalogue {
    by_code: BTreeMap<Code3, Line>,
}

#[tokio::test]
async fn a_map_key_is_held_to_its_property_names_at_the_map() {
    admits::<Catalogue>(
        json!({ "by_code": { "ab": { "quantity": 1 }, "abc": { "quantity": 1 } } }),
    )
    .await;
    // Lengths count code points here too.
    admits::<Catalogue>(json!({ "by_code": { "ééé": { "quantity": 1 } } })).await;
    // A key has no location of its own, since a pointer to it names its
    // value, so it is reported at the map.
    refuses::<Catalogue>(
        json!({ "by_code": { "abcd": { "quantity": 1 } } }),
        &["/by_code"],
    )
    .await;
    refuses::<Catalogue>(
        json!({ "by_code": { "a": { "quantity": 1 } } }),
        &["/by_code"],
    )
    .await;
    refuses::<Catalogue>(
        json!({ "by_code": { "abcd": { "quantity": 0 } } }),
        &["/by_code", "/by_code/abcd/quantity"],
    )
    .await;
}

/// The problem the types below name for a broken bound.
const VALIDATION_FAILED: ConstraintProblem =
    ConstraintProblem::of_type("https://errors.example.com/validation-failed");

/// A body naming its own problem, holding a member that names another.
#[derive(Debug, Clone, Schema, Deserialize)]
#[schema(constraint_problem = VALIDATION_FAILED)]
struct Named {
    #[schema(maximum = 100)]
    limit: u32,
    inner: Option<Inner>,
}

/// A member naming a type of its own, which the body holding it overrides.
#[derive(Debug, Clone, Schema, Deserialize)]
#[schema(constraint_problem = ConstraintProblem::of_type("https://errors.example.com/inner"))]
struct Inner {
    #[schema(minimum = 1)]
    quantity: u32,
}

/// The rejection `Json<T>` sends for `document`, which it must refuse.
async fn refusal<T>(document: &Value) -> BodyRejection
where
    Json<T>: FromRequest<(), Rejection = BodyRejection>,
{
    let bytes = serde_json::to_vec(document).expect("a document serializes");
    let mut request = Request::new(Body::from_bytes(bytes::Bytes::from(bytes)));
    request.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    extract::<Json<T>>(request)
        .await
        .err()
        .expect("the document is refused")
}

/// A broken bound carries the problem the decoded type names, whichever
/// member broke it, and through the wrappers that are their `T`; a body that
/// does not decode into the type at all consulted no bound and carries none.
#[tokio::test]
async fn a_broken_bound_carries_the_problem_its_body_names() {
    let carried = |rejection: BodyRejection| match rejection {
        BodyRejection::Schema { problem, .. } => problem,
        other => panic!("a well-formed document refused as something else: {other:?}"),
    };

    let broken = json!({ "limit": 101 });
    assert_eq!(
        carried(refusal::<Named>(&broken).await),
        Some(VALIDATION_FAILED)
    );
    assert_eq!(
        carried(refusal::<Box<Named>>(&broken).await),
        Some(VALIDATION_FAILED)
    );
    assert_eq!(
        carried(refusal::<Option<Named>>(&broken).await),
        Some(VALIDATION_FAILED)
    );
    assert_eq!(
        carried(refusal::<std::borrow::Cow<'static, Named>>(&broken).await),
        Some(VALIDATION_FAILED)
    );
    // A borrow never decodes from a body, so its answer is read directly.
    assert_eq!(
        <&Named as SchemaTrait>::CONSTRAINT_PROBLEM,
        Some(VALIDATION_FAILED)
    );

    // Only the decoded type's own answer counts.
    let nested = json!({ "limit": 1, "inner": { "quantity": 0 } });
    assert_eq!(
        carried(refusal::<Named>(&nested).await),
        Some(VALIDATION_FAILED)
    );

    assert_eq!(
        carried(refusal::<Named>(&json!({ "limit": "many" })).await),
        None
    );
    assert_eq!(
        carried(refusal::<Line>(&json!({ "quantity": 0 })).await),
        None
    );
}

/// `Form<T>` runs the same check after `serde_html_form` reads the body.
#[cfg(feature = "form")]
mod form {
    use kynos::{
        Schema,
        error::rejection::BodyRejection,
        extract::body::form::Form,
        http::{HeaderValue, Request, body::Body, header},
    };
    use serde::Deserialize;

    #[derive(Debug, Schema, Deserialize)]
    struct Signup {
        #[schema(min_length = 2)]
        name: String,
        #[schema(maximum = 10)]
        seats: u32,
    }

    async fn read(body: &'static str) -> Result<Signup, BodyRejection> {
        let mut request =
            Request::new(Body::from_bytes(bytes::Bytes::from_static(body.as_bytes())));
        request.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        super::extract::<Form<Signup>>(request)
            .await
            .map(|Form(signup)| signup)
    }

    #[tokio::test]
    async fn a_form_body_is_held_to_the_same_bounds() {
        let signup = read("name=ab&seats=10").await.expect("inside every bound");
        assert_eq!((signup.name.as_str(), signup.seats), ("ab", 10));

        match read("name=a&seats=11").await {
            Err(BodyRejection::Schema { failures, .. }) => {
                assert_eq!(
                    failures.into_keys().collect::<Vec<_>>(),
                    ["/name", "/seats"]
                );
            }
            other => panic!("a form breaking two bounds was not refused at both: {other:?}"),
        }
    }

    #[derive(Debug, Schema, Deserialize)]
    struct Readings {
        #[schema(unique_items)]
        v: Vec<f64>,
    }

    /// A form carries a NaN no JSON document can, and one sitting between two
    /// copies of a value must not hide the repeat.
    #[tokio::test]
    async fn a_repeat_is_refused_with_a_nan_between_its_copies() {
        let mut request = Request::new(Body::from_bytes(bytes::Bytes::from_static(
            b"v=1&v=NaN&v=1",
        )));
        request.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        match super::extract::<Form<Readings>>(request).await {
            Err(BodyRejection::Schema { failures, .. }) => {
                assert_eq!(failures.into_keys().collect::<Vec<_>>(), ["/v"]);
            }
            other => panic!("a repeated reading was not refused at `/v`: {other:?}"),
        }
    }
}

/// `JsonLines<Records<T>>` and `JsonSeq<Records<T>>` run the same check on
/// each record as it is yielded, keyed under the record's position: OpenAPI
/// 3.2 reads a sequential media type as an array in the same order.
#[cfg(feature = "openapi32")]
mod records {
    use kynos::{
        error::rejection::BodyRejection,
        extract::body::json_lines::{JsonLines, JsonSeq, records::Records},
        http::{HeaderValue, Request, body::Body, header},
    };
    use serde_json::{Value, json};

    use super::{Line, emitted};

    /// A body carrying `documents`, framed as `media_type` frames them.
    fn request(media_type: &'static str, documents: &[Value]) -> Request {
        let mut bytes = Vec::new();
        for document in documents {
            if media_type == "application/json-seq" {
                bytes.push(0x1e);
            }
            bytes.extend(serde_json::to_vec(document).expect("a document serializes"));
            bytes.push(b'\n');
        }
        let mut request = Request::new(Body::from_bytes(bytes::Bytes::from(bytes)));
        request
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(media_type));
        request
    }

    /// Each record's outcome: `None` where admitted, and the pointers it was
    /// refused at otherwise.
    async fn outcomes(mut records: Records<Line>) -> Vec<Option<Vec<String>>> {
        let mut outcomes = Vec::new();
        while let Some(record) = records.next().await {
            outcomes.push(match record {
                Ok(_) => None,
                Err(BodyRejection::Schema { failures, .. }) => Some(failures.into_keys().collect()),
                Err(other) => panic!("a well-formed record refused as something else: {other:?}"),
            });
        }
        outcomes
    }

    /// Holds each framing to the validator over the item schema, record by
    /// record, and returns where the records were refused.
    async fn agree(documents: &[Value]) -> Vec<Option<Vec<String>>> {
        let schema = emitted::<Line>();
        let validator = jsonschema::draft202012::new(&schema)
            .expect("an emitted schema compiles as draft 2020-12");

        let JsonLines { items } =
            super::extract::<JsonLines<Records<Line>>>(request("application/x-ndjson", documents))
                .await
                .expect("an NDJSON body is taken unread");
        let lines = outcomes(items).await;
        let JsonSeq { items } =
            super::extract::<JsonSeq<Records<Line>>>(request("application/json-seq", documents))
                .await
                .expect("a JSON text sequence is taken unread");
        let sequence = outcomes(items).await;

        assert_eq!(lines, sequence, "the two framings disagree");
        for (document, outcome) in documents.iter().zip(&lines) {
            assert_eq!(
                validator.is_valid(document),
                outcome.is_none(),
                "the validator and the record disagree on {document}: refused at {outcome:?}"
            );
        }
        lines
    }

    #[tokio::test]
    async fn each_record_is_held_to_its_bounds_and_reading_continues() {
        let refused = agree(&[
            json!({ "quantity": 1 }),
            json!({ "quantity": 0 }),
            json!({ "quantity": 2 }),
        ])
        .await;
        assert_eq!(refused, [None, Some(vec!["/1/quantity".to_owned()]), None]);
    }
}

/// `QueryString<T, Json>` runs the same check on the document it decoded.
#[cfg(feature = "openapi32")]
mod query_string {
    use kynos::{
        error::rejection::QueryRejection,
        extract::{FromRequestParts, params::querystring::QueryString},
        http::{Request, StatusCode, Uri, body::Body, media},
    };
    use serde_json::json;

    use super::{Line, emitted};

    /// What `QueryString<Line, Json>` makes of the query in `uri`.
    async fn read(uri: &'static str) -> Result<QueryString<Line, media::Json>, QueryRejection> {
        let mut request = Request::new(Body::empty());
        *request.uri_mut() = Uri::from_static(uri);
        let mut parts = request.into_parts().0;
        QueryString::<Line, media::Json>::from_request_parts(&mut parts, &()).await
    }

    #[tokio::test]
    async fn a_query_string_is_held_to_the_same_bounds() {
        let schema = emitted::<Line>();
        let validator = jsonschema::draft202012::new(&schema)
            .expect("an emitted schema compiles as draft 2020-12");

        assert!(validator.is_valid(&json!({ "quantity": 1 })));
        read("/search?%7B%22quantity%22%3A1%7D")
            .await
            .expect("inside every bound");

        assert!(!validator.is_valid(&json!({ "quantity": 0 })));
        let rejection = read("/search?%7B%22quantity%22%3A0%7D")
            .await
            .expect_err("a broken bound is refused");
        assert_eq!(rejection.status(), StatusCode::BAD_REQUEST);
        match rejection {
            QueryRejection::Schema {
                name,
                failures,
                problem,
                ..
            } => {
                assert_eq!(name, "querystring");
                assert_eq!(failures.into_keys().collect::<Vec<_>>(), ["/quantity"]);
                assert_eq!(problem, None);
            }
            other => panic!("a broken bound was refused as something else: {other:?}"),
        }
    }

    /// A query string whose type names a problem carries it, at the
    /// parameter's 400.
    #[tokio::test]
    async fn a_query_string_carries_the_problem_its_schema_names() {
        let mut request = Request::new(Body::empty());
        *request.uri_mut() = Uri::from_static("/search?%7B%22limit%22%3A101%7D");
        let mut parts = request.into_parts().0;
        let rejection =
            QueryString::<super::Named, media::Json>::from_request_parts(&mut parts, &())
                .await
                .expect_err("a broken bound is refused");

        assert_eq!(rejection.status(), StatusCode::BAD_REQUEST);
        assert!(
            matches!(
                rejection,
                QueryRejection::Schema {
                    problem: Some(super::VALIDATION_FAILED),
                    ..
                }
            ),
            "{rejection:?}"
        );
    }
}

/// `MultipartForm<T>` runs the same check on the value its parts built, each
/// part sitting under its field's name.
#[cfg(feature = "multipart")]
mod multipart {
    use kynos::{
        Schema,
        error::rejection::BodyRejection,
        extract::body::multipart::MultipartForm,
        http::{HeaderValue, Request, body::Body, header},
    };

    #[derive(Debug, Schema, kynos::MultipartForm)]
    struct Upload {
        #[schema(max_length = 3)]
        name: String,
    }

    /// What `MultipartForm<Upload>` makes of one `name` part holding `value`.
    async fn read(value: &str) -> Result<Upload, BodyRejection> {
        let body = format!(
            "--x\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\n{value}\r\n--x--\r\n"
        );
        let mut request = Request::new(Body::from_bytes(bytes::Bytes::from(body)));
        request.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("multipart/form-data; boundary=x"),
        );
        super::extract::<MultipartForm<Upload>>(request)
            .await
            .map(|MultipartForm(upload)| upload)
    }

    #[tokio::test]
    async fn a_multipart_body_is_held_to_the_same_bounds() {
        let upload = read("abc").await.expect("inside every bound");
        assert_eq!(upload.name, "abc");

        match read("abcd").await {
            Err(BodyRejection::Schema { failures, .. }) => {
                assert_eq!(failures.into_keys().collect::<Vec<_>>(), ["/name"]);
            }
            other => panic!("a part breaking its bound was not refused at it: {other:?}"),
        }
    }
}

/// `Protobuf<T>` runs the same check on the message it decoded, each member
/// under its field's name, since that is what the description names it.
#[cfg(feature = "protobuf")]
mod protobuf {
    use kynos::{
        Schema,
        error::rejection::BodyRejection,
        extract::body::protobuf::Protobuf,
        http::{HeaderValue, Request, body::Body, header},
    };
    use prost::Message as _;

    #[derive(Clone, PartialEq, prost::Message, kynos::ProtobufMessage, Schema)]
    struct Batch {
        #[prost(string, tag = "1")]
        #[schema(max_length = 3)]
        series: String,
        #[prost(uint64, repeated, tag = "2")]
        #[schema(max_items = 1)]
        samples: Vec<u64>,
    }

    /// What `Protobuf<Batch>` makes of `batch`, encoded as a client sends it.
    async fn read(batch: &Batch) -> Result<Batch, BodyRejection> {
        let mut request = Request::new(Body::from_bytes(bytes::Bytes::from(batch.encode_to_vec())));
        request.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/protobuf"),
        );
        super::extract::<Protobuf<Batch>>(request)
            .await
            .map(|Protobuf(batch)| batch)
    }

    #[tokio::test]
    async fn a_protobuf_body_is_held_to_the_same_bounds() {
        let inside = Batch {
            series: "cpu".to_owned(),
            samples: vec![7],
        };
        assert_eq!(read(&inside).await.expect("inside every bound"), inside);

        let outside = Batch {
            series: "disk".to_owned(),
            samples: vec![7, 11],
        };
        match read(&outside).await {
            Err(BodyRejection::Schema { failures, .. }) => {
                assert_eq!(
                    failures.into_keys().collect::<Vec<_>>(),
                    ["/samples", "/series"]
                );
            }
            other => panic!("a message breaking its bounds was not refused at them: {other:?}"),
        }
    }
}

/// `pattern`, which is enforced with a regular expression engine compiled in
/// only under its own feature.
///
/// The documents stay where the validator reads ECMA-262 as the check does:
/// its own translation leaves `.`, `\s` and `\b` Unicode-aware, so those are
/// held in `kynos-macros`, against what the specification says of them.
#[cfg(feature = "pattern")]
mod pattern {
    use super::{
        BTreeMap, Deserialize, Json, Line, Schema, SchemaTrait, Value, admits, json, read, refuses,
    };

    #[derive(Debug, Schema, Deserialize)]
    struct Handle {
        #[schema(pattern = "^[a-z]+$")]
        slug: String,
        /// Not anchored, so a digit anywhere in it will do.
        #[schema(pattern = "\\d")]
        code: Option<String>,
        #[schema(pattern = "^\\w+$")]
        word: String,
        /// Filled with `""`, which the pattern refuses.
        #[serde(default)]
        #[schema(pattern = "^x")]
        mark: String,
    }

    fn handle() -> Value {
        json!({ "slug": "ada", "code": "a1", "word": "a_1" })
    }

    fn handle_with(member: &str, value: Value) -> Value {
        let mut document = handle();
        document[member] = value;
        document
    }

    #[tokio::test]
    async fn a_string_is_held_to_its_pattern() {
        admits::<Handle>(handle()).await;
        admits::<Handle>(handle_with("code", Value::Null)).await;
        admits::<Handle>(handle_with("mark", json!("xy"))).await;
        refuses::<Handle>(handle_with("slug", json!("Ada")), &["/slug"]).await;
        refuses::<Handle>(handle_with("code", json!("ab")), &["/code"]).await;
    }

    /// Tags and headers whose every item or value must match.
    #[derive(Debug, Schema, Deserialize)]
    struct Tagged {
        #[schema(items(pattern = "^[a-z]+$"))]
        tags: Vec<String>,
        #[schema(values(pattern = "^[0-9]+$"))]
        counts: BTreeMap<String, String>,
    }

    #[tokio::test]
    async fn each_item_and_value_is_held_to_the_pattern_listed_for_it() {
        admits::<Tagged>(json!({ "tags": ["a"], "counts": { "a": "1" } })).await;
        refuses::<Tagged>(
            json!({ "tags": ["a", "B"], "counts": { "a": "x" } }),
            &["/counts/a", "/tags/1"],
        )
        .await;
    }

    #[tokio::test]
    async fn a_pattern_reads_digits_and_word_characters_as_ascii() {
        // ARABIC-INDIC DIGIT THREE is a Unicode digit and `é` a Unicode
        // letter; ECMA-262's `\d` and `\w` admit neither.
        refuses::<Handle>(handle_with("code", json!("\u{663}")), &["/code"]).await;
        refuses::<Handle>(handle_with("word", json!("é")), &["/word"]).await;
    }

    #[tokio::test]
    async fn a_violation_names_the_pattern_as_declared() {
        let failures = read::<Handle>(&handle_with("word", json!("a-b")))
            .await
            .expect("refused");
        assert_eq!(
            failures,
            BTreeMap::from([(
                "/word".to_owned(),
                "must match the pattern `^\\w+$`".to_owned()
            )])
        );
    }

    /// A generic container shares one compiled pattern across its
    /// instantiations, since the pattern names no parameter.
    #[derive(Debug, Schema, Deserialize)]
    struct Labelled<T> {
        #[schema(pattern = "^[A-Z]")]
        label: String,
        value: T,
    }

    #[tokio::test]
    async fn a_generic_container_checks_its_pattern_in_every_instantiation() {
        admits::<Labelled<u32>>(json!({ "label": "A", "value": 1 })).await;
        refuses::<Labelled<String>>(json!({ "label": "a", "value": "x" }), &["/label"]).await;
    }

    /// A map key whose `MapKey::key_constraints` declares `$pattern`, which
    /// the description emits as `propertyNames.pattern`.
    macro_rules! patterned_key {
        ($name:ident, $pattern:literal) => {
            #[derive(Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
            struct $name(String);

            impl SchemaTrait for $name {
                fn schema(
                    registry: &mut kynos::schema::registry::Registry,
                ) -> kynos::openapi::Schema {
                    String::schema(registry)
                }
            }

            impl kynos::schema::MapKey for $name {
                fn key_constraints() -> kynos::schema::constraints::Constraints {
                    let mut constraints = kynos::schema::constraints::Constraints::default();
                    constraints.pattern = Some($pattern.to_owned());
                    constraints
                }

                fn as_member(&self) -> Option<&str> {
                    Some(&self.0)
                }
            }
        };
    }

    patterned_key!(Sku, "^[A-Z]{3}-\\d{4}$");
    patterned_key!(Lookahead, "a(?=b)");

    #[derive(Debug, Schema, Deserialize)]
    struct Stock {
        by_sku: BTreeMap<Sku, Line>,
    }

    #[tokio::test]
    async fn a_map_key_is_held_to_its_pattern_at_the_map() {
        admits::<Stock>(json!({ "by_sku": { "ABC-1234": { "quantity": 1 } } })).await;
        admits::<Stock>(json!({ "by_sku": {} })).await;
        refuses::<Stock>(
            json!({ "by_sku": { "abc-1234": { "quantity": 1 } } }),
            &["/by_sku"],
        )
        .await;
        // ECMA-262's `\d` is ASCII, so ARABIC-INDIC DIGIT THREE is no digit.
        refuses::<Stock>(
            json!({ "by_sku": { "ABC-123\u{663}": { "quantity": 1 } } }),
            &["/by_sku"],
        )
        .await;
        refuses::<Stock>(
            json!({ "by_sku": { "abc": { "quantity": 0 } } }),
            &["/by_sku", "/by_sku/abc/quantity"],
        )
        .await;
    }

    #[tokio::test]
    async fn a_key_violation_names_the_key_and_the_pattern_as_declared() {
        let failures = read::<Stock>(&json!({ "by_sku": { "abc": { "quantity": 1 } } }))
            .await
            .expect("refused");
        assert_eq!(
            failures,
            BTreeMap::from([(
                "/by_sku".to_owned(),
                "the key `abc` must match the pattern `^[A-Z]{3}-\\d{4}$`".to_owned()
            )])
        );
    }

    #[derive(Debug, Schema, Deserialize)]
    struct Ledger {
        by_entry: BTreeMap<Lookahead, Line>,
    }

    #[kynos::post("/ledgers")]
    async fn post_ledger(Json(ledger): Json<Ledger>) -> kynos::response::status::NoContent {
        let _ = ledger;
        kynos::response::status::NoContent
    }

    /// A key's pattern is a run-time value, so one no check could enforce is
    /// refused when the router is built rather than when a request meets it.
    #[test]
    fn a_router_refuses_a_key_pattern_no_check_could_enforce() {
        let router = kynos::Router::<()>::new().mount(kynos::routes![post_ledger]);

        let Err(kynos::Error::KeyPattern(refused)) = router.openapi() else {
            panic!("a router keying a map by an untranslatable pattern was described");
        };
        assert_eq!(refused.pattern, "a(?=b)");
        assert!(
            refused.reason.contains("lookaround and backreferences"),
            "{refused}"
        );
    }
}
