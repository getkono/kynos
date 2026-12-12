//! Field constraints, as one declaration the document and the parser share.
//!
//! A `#[schema(...)]` bound on a derived field has two projections. One is the
//! keyword [`Constraints::apply`] writes into the description. The other is
//! the check `#[derive(Schema)]` generates as
//! [`Schema::check_constraints`](crate::schema::Schema::check_constraints),
//! which an extractor runs on the value it decoded, naming each member that
//! broke its bound: a body extractor refuses with a 422, and `QueryString` and
//! the parameter derives with a 400 unless the [`ConstraintProblem`] the
//! value's type names asks for a 422. The check is generated code
//! over the typed value, and a value inside every bound costs no allocation
//! once each `pattern` it meets has compiled and warmed its engine's cache.
//!
//! A keyword reaches a field's value through the trait for its kind —
//! [`Numeric`], [`Textual`], [`Items`], [`UniqueItems`] or [`Properties`] —
//! so a bound on a type that cannot hold it is a compile error. Like the
//! keyword, each one applies only to a value of its kind: an absent `Option`
//! is `null` and satisfies every bound, as does a [`Nullable`] left out or
//! sent as `null`.
//!
//! `items(...)` and `values(...)` hold each item of an array, or each value
//! of a map, to the bounds they list, so a list of bounded strings needs no
//! newtype per bound. They reach the field through [`EachItem`] and
//! [`EachValue`], and each item or value through the kind trait of the bound,
//! as a field does; the bounds land under `items` or `additionalProperties`.
//!
//! `content_encoding` and `content_media_type` are the two keys that are not
//! bounds: JSON Schema makes `contentEncoding` and `contentMediaType`
//! annotations, which a validator does not assert, so the derive describes
//! them and checks nothing. They still reach the field through [`Textual`],
//! since they describe a string's content and nothing else.
//!
//! `pattern` takes a regular expression engine on the request path, so the
//! derive accepts it only under the `pattern` feature, which compiles one in.
//! The pattern is an ECMA-262 regular expression, as JSON Schema reads it; the
//! derive translates it to the engine's dialect, keeping `\d`, `\w` and `\b`
//! ASCII as ECMA-262 does, and refuses one the engine cannot run, such as a
//! lookaround. The engine matches in time linear in the string, and compiles
//! each field's pattern once per process. A map key's pattern, from
//! [`MapKey::key_constraints`], is translated the same way when the router is
//! built, which refuses one that does not translate, and compiled once per
//! process too.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fmt,
    sync::Arc,
};

use kynos_openapi::Schema as OpenApiSchema;

use crate::schema::{MapKey, Nullable};

/// Constraints attached to a field by `#[derive(Schema)]`.
///
/// These become JSON Schema assertions and the check the derive generates. The
/// module documentation says which bounds are enforced.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Constraints {
    /// `minimum`, for numeric fields.
    pub minimum: Option<f64>,
    /// `maximum`, for numeric fields.
    pub maximum: Option<f64>,
    /// `exclusiveMinimum`, for numeric fields.
    pub exclusive_minimum: Option<f64>,
    /// `exclusiveMaximum`, for numeric fields.
    pub exclusive_maximum: Option<f64>,
    /// `multipleOf`, for numeric fields.
    pub multiple_of: Option<f64>,
    /// `minLength`, for string fields.
    pub min_length: Option<u64>,
    /// `maxLength`, for string fields.
    pub max_length: Option<u64>,
    /// `pattern`, an ECMA-262 regular expression, for string fields.
    pub pattern: Option<String>,
    /// `minItems`, for array fields.
    pub min_items: Option<u64>,
    /// `maxItems`, for array fields.
    pub max_items: Option<u64>,
    /// `uniqueItems`, for array fields.
    pub unique_items: Option<bool>,
    /// `minProperties`, for map fields.
    pub min_properties: Option<u64>,
    /// `maxProperties`, for map fields.
    pub max_properties: Option<u64>,
    /// The constraints each item of an array field is held to, emitted under
    /// its `items`.
    pub items: Option<Box<Constraints>>,
    /// The constraints each value of a map field is held to, emitted under its
    /// `additionalProperties`.
    pub values: Option<Box<Constraints>>,
    /// `format`, a semantic annotation such as `uuid` or `date-time`.
    pub format: Option<String>,
    /// `contentEncoding`, an annotation naming how a string field encodes
    /// binary content, such as `base64`.
    pub content_encoding: Option<String>,
    /// `contentMediaType`, an annotation naming the media type of a string
    /// field's content, once decoded under its `contentEncoding`.
    pub content_media_type: Option<String>,
}

/// Emits one `const` builder per field holding a `Copy` value.
macro_rules! copy_builders {
    ($($field:ident: $ty:ty => $keyword:literal),+ $(,)?) => {
        $(
            #[doc = concat!("Sets `", $keyword, "`.")]
            #[must_use]
            pub const fn $field(mut self, value: $ty) -> Self {
                self.$field = Some(value);
                self
            }
        )+
    };
}

/// Emits one builder per field holding a `String`.
///
/// Not `const`: replacing a `String` drops the one it held, which a `const fn`
/// cannot do.
macro_rules! text_builders {
    ($($field:ident => $keyword:literal),+ $(,)?) => {
        $(
            #[doc = concat!("Sets `", $keyword, "`.")]
            #[must_use]
            pub fn $field(mut self, value: impl Into<String>) -> Self {
                self.$field = Some(value.into());
                self
            }
        )+
    };
}

/// Built field by field, since the struct is `#[non_exhaustive]`: each method
/// sets one keyword and returns the set. Those taking a number or a flag are
/// `const`, so a bound can be named once and shared. A set built here is what
/// a hand-written schema [applies](Self::apply) to its description; the check a
/// value is held to is the one `#[derive(Schema)]` generates.
///
/// ```
/// use kynos::schema::constraints::Constraints;
///
/// const PAGE_SIZE: Constraints = Constraints::new().minimum(1.0).maximum(500.0);
///
/// let mut by_field = Constraints::default();
/// by_field.minimum = Some(1.0);
/// by_field.maximum = Some(500.0);
/// assert_eq!(PAGE_SIZE, by_field);
///
/// let cursor = Constraints::new().max_length(64).format("byte");
/// assert_eq!(cursor.format.as_deref(), Some("byte"));
/// ```
impl Constraints {
    /// No constraint set, the same as [`Default::default`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            minimum: None,
            maximum: None,
            exclusive_minimum: None,
            exclusive_maximum: None,
            multiple_of: None,
            min_length: None,
            max_length: None,
            pattern: None,
            min_items: None,
            max_items: None,
            unique_items: None,
            min_properties: None,
            max_properties: None,
            items: None,
            values: None,
            format: None,
            content_encoding: None,
            content_media_type: None,
        }
    }

    copy_builders!(
        minimum: f64 => "minimum",
        maximum: f64 => "maximum",
        exclusive_minimum: f64 => "exclusiveMinimum",
        exclusive_maximum: f64 => "exclusiveMaximum",
        multiple_of: f64 => "multipleOf",
        min_length: u64 => "minLength",
        max_length: u64 => "maxLength",
        min_items: u64 => "minItems",
        max_items: u64 => "maxItems",
        unique_items: bool => "uniqueItems",
        min_properties: u64 => "minProperties",
        max_properties: u64 => "maxProperties",
    );

    text_builders!(
        pattern => "pattern",
        format => "format",
        content_encoding => "contentEncoding",
        content_media_type => "contentMediaType",
    );

    /// Holds each item of an array to `each`, emitted under its `items`.
    #[must_use]
    pub fn items(mut self, each: Self) -> Self {
        self.items = Some(Box::new(each));
        self
    }

    /// Holds each value of a map to `each`, emitted under its
    /// `additionalProperties`.
    #[must_use]
    pub fn values(mut self, each: Self) -> Self {
        self.values = Some(Box::new(each));
        self
    }

    /// Whether any constraint is set.
    ///
    /// An empty set applied to a schema leaves it unchanged, so a caller that
    /// would emit the result as a keyword can skip it entirely.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Applies these constraints to a schema.
    ///
    /// A set constraint replaces the keyword the type itself emitted; an unset
    /// one leaves it alone, so an empty set is a no-op.
    ///
    /// The keywords land beside a `$ref` rather than under an `allOf`: from
    /// OpenAPI 3.1 onward a schema `$ref` applies its siblings, so a
    /// constrained field of a named type is the intersection it looks like.
    #[must_use]
    pub fn apply(&self, schema: OpenApiSchema) -> OpenApiSchema {
        // `false` admits no instance, so there is nothing to narrow.
        if self.is_empty() || matches!(schema, OpenApiSchema::Bool(false)) {
            return schema;
        }

        // `true` is the empty keyword set, so promoting it loses nothing.
        let mut object = match schema {
            OpenApiSchema::Object(object) => object,
            OpenApiSchema::Bool(_) => Box::default(),
        };

        macro_rules! set {
            ($($field:ident),+ $(,)?) => {
                $(
                    if self.$field.is_some() {
                        object.$field.clone_from(&self.$field);
                    }
                )+
            };
        }

        set!(
            minimum,
            maximum,
            exclusive_minimum,
            exclusive_maximum,
            multiple_of,
            min_length,
            max_length,
            pattern,
            min_items,
            max_items,
            unique_items,
            min_properties,
            max_properties,
            format,
            content_encoding,
            content_media_type,
        );

        // Narrowed in place where the type emitted the subschema, and added
        // where it did not, as beside a `$ref`: there `items` or
        // `additionalProperties` holding the bounds alone is the same
        // intersection.
        let each = |constraints: &Option<Box<Self>>, held: &mut Option<Box<OpenApiSchema>>| {
            if let Some(constraints) = constraints.as_deref().filter(|each| !each.is_empty()) {
                let schema = held.take().map_or(OpenApiSchema::Bool(true), |held| *held);
                *held = Some(Box::new(constraints.apply(schema)));
            }
        };
        each(&self.items, &mut object.items);
        each(&self.values, &mut object.additional_properties);

        OpenApiSchema::Object(object)
    }
}

/// Where a value sits in the document it was read from, as an RFC 6901 JSON
/// Pointer.
///
/// Built on the stack as a check descends, one step per member or element, and
/// written out only when a violation is reported, so locating a value that
/// satisfies its bounds allocates nothing.
///
/// ```
/// use kynos::schema::constraints::Pointer;
///
/// let root = Pointer::root();
/// let lines = root.member("lines");
/// let line = lines.index(1);
/// assert_eq!(line.member("a/b").to_string(), "/lines/1/a~1b");
/// assert_eq!(root.to_string(), "");
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Pointer<'a> {
    step: Option<(&'a Pointer<'a>, Step<'a>)>,
}

/// One reference token of a [`Pointer`].
#[derive(Clone, Copy, Debug)]
enum Step<'a> {
    Member(&'a str),
    Index(usize),
}

impl<'a> Pointer<'a> {
    /// The whole document.
    #[must_use]
    pub const fn root() -> Self {
        Self { step: None }
    }

    /// The member of this object named `name`.
    #[must_use]
    pub const fn member(&'a self, name: &'a str) -> Self {
        Self {
            step: Some((self, Step::Member(name))),
        }
    }

    /// The element of this array at `index`.
    #[must_use]
    pub const fn index(&'a self, index: usize) -> Self {
        Self {
            step: Some((self, Step::Index(index))),
        }
    }
}

impl fmt::Display for Pointer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some((parent, step)) = self.step else {
            return Ok(());
        };
        parent.fmt(f)?;
        match step {
            Step::Index(index) => write!(f, "/{index}"),
            Step::Member(name) => {
                f.write_str("/")?;
                // RFC 6901 §3: `~` and `/` are the two characters a reference
                // token escapes, and `~` first so `/`'s escape is not escaped.
                for (index, part) in name.split('/').enumerate() {
                    if index > 0 {
                        f.write_str("~1")?;
                    }
                    f.write_str(&part.replace('~', "~0"))?;
                }
                Ok(())
            }
        }
    }
}

/// The bounds a value broke, keyed by where each one was broken.
///
/// What [`Schema::check_constraints`](crate::schema::Schema::check_constraints)
/// reports into, and what a body extractor turns into the 422's
/// [`BodyRejection::Schema`](crate::error::rejection::BodyRejection::Schema)
/// failures.
///
/// Two are equal when every location broke the same bounds in the same order,
/// including those a 422 does not name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Violations {
    failures: BTreeMap<String, Vec<String>>,
}

impl Violations {
    /// No violations.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            failures: BTreeMap::new(),
        }
    }

    /// Records that the value at `at` broke a bound, described by `detail`.
    ///
    /// One failure is named per location, the first reported. The rest are
    /// still recorded, so two values breaking different bounds at one location
    /// are told apart.
    pub fn report(&mut self, at: Pointer<'_>, detail: impl Into<String>) {
        self.failures
            .entry(at.to_string())
            .or_default()
            .push(detail.into());
    }

    /// Reports what `check` finds at `at` itself, for a member whose own
    /// location the document cannot name — a set's, whose wire position is
    /// not its iteration order.
    ///
    /// `check` reports relative to [`Pointer::root`], and each failure it
    /// reports is moved to `at`, naming the location inside the member, so
    /// the one at the inner pointer that sorts first is the one named.
    pub(crate) fn within(&mut self, at: Pointer<'_>, check: impl FnOnce(&mut Self)) {
        let mut inner = Self::new();
        check(&mut inner);
        for (pointer, detail) in inner.into_each() {
            self.report(
                at,
                format!("a member breaks a bound at `{pointer}`: {detail}"),
            );
        }
    }

    /// Records each of `other`'s failures after those already reported at
    /// its location, as [`report`](Self::report) does.
    pub(crate) fn absorb(&mut self, other: Self) {
        for (pointer, details) in other.failures {
            self.failures.entry(pointer).or_default().extend(details);
        }
    }

    /// Every failure, each location's in the order reported, the locations
    /// in pointer order.
    pub(crate) fn into_each(self) -> impl Iterator<Item = (String, String)> {
        self.failures.into_iter().flat_map(|(pointer, details)| {
            details
                .into_iter()
                .map(move |detail| (pointer.clone(), detail))
        })
    }

    /// Whether nothing was reported.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.failures.is_empty()
    }

    /// The failures, keyed by JSON Pointer: the first reported at each
    /// location.
    #[must_use]
    pub fn into_failures(self) -> BTreeMap<String, String> {
        self.failures
            .into_iter()
            .filter_map(|(pointer, details)| Some((pointer, details.into_iter().next()?)))
            .collect()
    }

    /// Holds `value`, sitting at `at`, to the bounds its schema declares: the
    /// [failures](Self::into_failures) when it breaks any.
    ///
    /// The check every extractor runs on the value it decoded, for a value
    /// taken without one — under
    /// [`Unchecked`](crate::schema::unchecked::Unchecked), say, to fold its
    /// failures into an application's own problem beside checks the schema
    /// cannot state — so no bound is restated by hand.
    ///
    /// ```
    /// use kynos::{
    ///     Schema,
    ///     schema::constraints::{Pointer, Violations},
    /// };
    ///
    /// #[derive(Schema)]
    /// struct UploadLimit {
    ///     #[schema(minimum = 1)]
    ///     bytes_per_sec: Option<u32>,
    /// }
    ///
    /// let broken = UploadLimit { bytes_per_sec: Some(0) };
    /// let failures = Violations::of(&broken, Pointer::root()).unwrap_err();
    /// assert_eq!(failures["/bytes_per_sec"], "must be at least 1");
    ///
    /// let unlimited = UploadLimit { bytes_per_sec: None };
    /// assert!(Violations::of(&unlimited, Pointer::root()).is_ok());
    /// ```
    ///
    /// # Errors
    ///
    /// The failures, keyed by JSON Pointer from `at`, when `value` breaks any
    /// bound.
    pub fn of<T: crate::schema::Schema + ?Sized>(
        value: &T,
        at: Pointer<'_>,
    ) -> Result<(), BTreeMap<String, String>> {
        let mut violations = Self::new();
        value.check_constraints(at, &mut violations);
        if violations.is_empty() {
            Ok(())
        } else {
            Err(violations.into_failures())
        }
    }
}

/// The RFC 9457 problem a value answers with when it breaks a bound its
/// schema declares, as
/// [`Schema::CONSTRAINT_PROBLEM`](crate::schema::Schema::CONSTRAINT_PROBLEM)
/// names it for a type.
///
/// Built from its `type` URI, every other part defaulting to what an
/// `about:blank` refusal sends: the status's reason phrase as its `title`, the
/// input's own status (422 for a body, 400 for a parameter), and the
/// rejection's summary as its `detail`. The `errors` member naming each
/// failure is sent whatever this says. One value states the whole problem,
/// so a catalogue's validation problem is named once, as a `const`, and every
/// type answering with it answers alike.
///
/// ```
/// use kynos::schema::constraints::{ConstraintDetail, ConstraintProblem};
///
/// const VALIDATION_FAILED: ConstraintProblem =
///     ConstraintProblem::of_type("https://errors.example.com/validation-failed")
///         .titled("The request is invalid")
///         .unprocessable()
///         .with_detail(ConstraintDetail::FirstFailure);
///
/// assert_eq!(VALIDATION_FAILED.title, Some("The request is invalid"));
/// assert!(VALIDATION_FAILED.unprocessable);
///
/// let plain = ConstraintProblem::of_type("https://errors.example.com/out-of-range");
/// assert_eq!(plain.title, None);
/// assert!(!plain.unprocessable);
/// assert_eq!(plain.detail, ConstraintDetail::Summary);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConstraintProblem {
    /// The problem `type`.
    ///
    /// It reaches the client verbatim, so it should name a class of failure
    /// and be absolute (RFC 9457 section 3.1.1).
    pub type_uri: &'static str,

    /// The problem's `title`, or `None` for the status's reason phrase.
    ///
    /// One type has one title (RFC 9457 section 3.1.3), so a type an
    /// `ApiError` also publishes takes the title it publishes there.
    pub title: Option<&'static str>,

    /// Whether a parameter breaking a bound answers 422 Unprocessable Content
    /// rather than 400 Bad Request.
    ///
    /// A body answers 422 either way. A parameter answers 400 by default,
    /// since its value is part of the request's target rather than its
    /// content (RFC 9110 section 15.5.21); a catalogue defining one validation
    /// problem at one status for both sets this.
    pub unprocessable: bool,

    /// What the problem's `detail` says.
    pub detail: ConstraintDetail,
}

impl ConstraintProblem {
    /// The problem of type `type_uri`, every other part as an `about:blank`
    /// refusal sends it.
    #[must_use]
    pub const fn of_type(type_uri: &'static str) -> Self {
        Self {
            type_uri,
            title: None,
            unprocessable: false,
            detail: ConstraintDetail::Summary,
        }
    }

    /// Sets the problem's `title`.
    #[must_use]
    pub const fn titled(mut self, title: &'static str) -> Self {
        self.title = Some(title);
        self
    }

    /// Answers a parameter's broken bound with 422, as a body's is.
    #[must_use]
    pub const fn unprocessable(mut self) -> Self {
        self.unprocessable = true;
        self
    }

    /// Sets what the problem's `detail` says.
    #[must_use]
    pub const fn with_detail(mut self, detail: ConstraintDetail) -> Self {
        self.detail = detail;
        self
    }
}

/// What a [`ConstraintProblem`]'s `detail` says. Either way, the `errors`
/// member names every failure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConstraintDetail {
    /// The rejection's summary, naming the input that broke a bound: "the
    /// request body does not satisfy its schema", "query parameter `limit`
    /// does not satisfy its schema".
    #[default]
    Summary,

    /// The failure at the location sorting first, naming the input and where
    /// in it, and how many other locations broke a bound: "the request body at
    /// `/limit` must be at most 100 (and 1 more failure)", "query parameter
    /// `limit` must be at least 1".
    FirstFailure,
}

/// A value `minimum`, `maximum`, `exclusive_minimum`, `exclusive_maximum` and
/// `multiple_of` apply to.
///
/// JSON Schema bounds are numbers, so a value is compared as an `f64`: an
/// `i64` or `u64` past 2^53 is compared at the nearest `f64`, which is how the
/// bound itself is written in the description.
///
/// A field of a type serde writes as a number but which holds none itself is
/// described as one with `#[schema(as = u64)]`, or another number type: its
/// check converts the value through `From<&F>`, or the function a
/// `via = path` beside it names, and holds the number to the bound. An impl
/// whose `number` returns `None` for every value checks nothing.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a number, so a numeric bound cannot apply to it",
    label = "not a number",
    note = "`minimum`, `maximum`, `exclusive_minimum`, `exclusive_maximum` and `multiple_of` \
            apply to the integer and float types, and to an `Option`, `Nullable`, `Box` or `Arc` \
            of one; implement `kynos::schema::constraints::Numeric` for a newtype that is a \
            number on the wire",
    note = "or, on a `Schema` field whose serde form is a number, describe it as one with \
            `#[schema(as = u64)]`, converting through `From<&{Self}>` or `via = path`",
    note = "or, to bound each item of an array or each value of a map, list the bound in \
            `items(...)` or `values(...)`, as in `#[schema(items(maximum = 100))]`"
)]
pub trait Numeric {
    /// This value as a JSON number, or `None` where it is `null`.
    fn number(&self) -> Option<f64>;
}

/// A value `min_length`, `max_length` and `pattern` apply to, and that
/// `content_encoding` and `content_media_type` describe.
///
/// A length is counted in Unicode code points, as JSON Schema counts it, not
/// in bytes.
///
/// A field of a type serde writes as a string but which holds none itself,
/// such as a hash written as hex, is described as one with
/// `#[schema(as = String)]`: its check converts the value through
/// `From<&F>`, or the function a `via = path` beside it names, and holds the
/// string to the bound. An impl whose `text` returns `None` for every value
/// checks nothing, so a bound on it is described and never enforced.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a string, so a string bound cannot apply to it",
    label = "not a string",
    note = "`min_length`, `max_length`, `pattern`, `content_encoding` and `content_media_type` \
            apply to `String`, and to an `Option`, `Nullable`, `Box` or `Arc` of one; implement \
            `kynos::schema::constraints::Textual` for a newtype that is a string on the wire",
    note = "or, on a `Schema` field whose serde form is a string, describe it as one with \
            `#[schema(as = String)]`, converting through `From<&{Self}>` or `via = path`",
    note = "or, to bound each item of an array or each value of a map, list the bound in \
            `items(...)` or `values(...)`, as in `#[schema(items(max_length = 128))]`"
)]
pub trait Textual {
    /// This value as a JSON string, or `None` where it is `null`.
    fn text(&self) -> Option<&str>;
}

/// A value `min_items` and `max_items` apply to.
///
/// A field of a type serde writes as an array but which is no sequence itself
/// is described as one with `#[schema(as = Vec<T>)]`: its check converts the
/// value through `From<&F>`, or the function a `via = path` beside it names,
/// and holds the sequence to the bound.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an array, so an item bound cannot apply to it",
    label = "not an array",
    note = "`min_items` and `max_items` apply to sequences and sets, and to an `Option`, \
            `Nullable`, `Box` or `Arc` of one",
    note = "or, on a `Schema` field whose serde form is an array, describe it as one with \
            `#[schema(as = Vec<T>)]`, converting through `From<&{Self}>` or `via = path`"
)]
pub trait Items {
    /// How many items this array holds, or `None` where it is `null`.
    fn item_count(&self) -> Option<usize>;
}

/// A value `unique_items` applies to.
///
/// A sequence's items are compared through their `PartialOrd`, by sorting
/// references to them, so a request body cannot force the pairwise `O(n²)`
/// check an equality alone allows. An item that is not equal to itself, such
/// as a NaN a form or multipart body can carry, equals no other item, so it is
/// set aside first: it is never a repeat and never hides one. That relies on
/// the order being total over the items left, which a derived `PartialOrd`
/// is over the standard library's types, since there only a value unordered
/// against itself is unordered against another; a hand-written `PartialOrd`
/// that leaves two self-equal items unordered breaks that contract, and the
/// check may then miss a repeat or panic, as `slice::sort_unstable_by` may.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot say whether its items are unique",
    label = "no uniqueness check",
    note = "`unique_items` applies to a `Vec`, `VecDeque`, slice or array whose items are \
            `PartialOrd`, and to a set, whose items are unique already; a `BTreeSet` or \
            `HashSet` states the same contract in the type"
)]
pub trait UniqueItems {
    /// Whether no two items are equal, or `None` where this is `null`.
    fn has_unique_items(&self) -> Option<bool>;
}

/// A value `min_properties` and `max_properties` apply to.
///
/// A field of a type serde writes as an object but which is no map itself is
/// described as one with `#[schema(as = BTreeMap<K, V>)]`: its check converts
/// the value through `From<&F>`, or the function a `via = path` beside it
/// names, and holds the map to the bound.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a map, so a property bound cannot apply to it",
    label = "not a map",
    note = "`min_properties` and `max_properties` apply to a `BTreeMap` or `HashMap`, and to an \
            `Option`, `Nullable`, `Box` or `Arc` of one",
    note = "or, on a `Schema` field whose serde form is a map, describe it as one with \
            `#[schema(as = BTreeMap<K, V>)]`, converting through `From<&{Self}>` or `via = path`"
)]
pub trait Properties {
    /// How many properties this object holds, or `None` where it is `null`.
    fn property_count(&self) -> Option<usize>;
}

/// A value whose items `items(...)` bounds, each where the document put it.
///
/// A sequence's item is reported at its index. A set's is reported at the
/// set, since its iteration order is not the order the document listed it in.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an array, so `items(...)` cannot apply to it",
    label = "not an array",
    note = "`items(...)` bounds each item of a sequence or set, and of an `Option`, `Nullable`, \
            `Box` or `Arc` of one; a map's values take `values(...)`"
)]
pub trait EachItem {
    /// The type of each item.
    type Item: ?Sized;

    /// Runs `check` on each item, with the pointer naming it; on none where
    /// this is `null`.
    fn each_item<F>(&self, at: Pointer<'_>, violations: &mut Violations, check: F)
    where
        F: FnMut(&Self::Item, Pointer<'_>, &mut Violations);
}

/// A value whose values `values(...)` bounds, each under its member name.
///
/// A value whose key type gives no member name through
/// [`MapKey::as_member`] is reported at the map, as its own schema's check
/// reports it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a map, so `values(...)` cannot apply to it",
    label = "not a map",
    note = "`values(...)` bounds each value of a `BTreeMap` or `HashMap`, and of an `Option`, \
            `Nullable`, `Box` or `Arc` of one; an array's items take `items(...)`"
)]
pub trait EachValue {
    /// The type of each value.
    type Value: ?Sized;

    /// Runs `check` on each value, with the pointer naming it; on none where
    /// this is `null`.
    fn each_value<F>(&self, at: Pointer<'_>, violations: &mut Violations, check: F)
    where
        F: FnMut(&Self::Value, Pointer<'_>, &mut Violations);
}

/// Emits [`Numeric`] for each primitive number.
macro_rules! numeric {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl Numeric for $ty {
                // A bound is an `f64`, so this compares at its precision; see
                // `Numeric` for the loss past 2^53.
                #[allow(clippy::cast_precision_loss, clippy::cast_lossless)]
                fn number(&self) -> Option<f64> {
                    Some(*self as f64)
                }
            }
        )+
    };
}

numeric!(i8, i16, i32, i64, u8, u16, u32, u64, f32, f64);

/// Emits [`Numeric`] for each `NonZero` width that has a schema, as the
/// integer it holds.
macro_rules! numeric_nonzero {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl Numeric for $ty {
                fn number(&self) -> Option<f64> {
                    self.get().number()
                }
            }
        )+
    };
}

numeric_nonzero!(
    std::num::NonZeroI8,
    std::num::NonZeroI16,
    std::num::NonZeroI32,
    std::num::NonZeroI64,
    std::num::NonZeroU8,
    std::num::NonZeroU16,
    std::num::NonZeroU32,
    std::num::NonZeroU64,
);

impl Textual for String {
    fn text(&self) -> Option<&str> {
        Some(self)
    }
}

/// Whether the items `iter` yields are pairwise distinct.
///
/// An item that does not compare equal to itself, such as a NaN or a value
/// holding one, equals nothing, so it is set aside before the sort rather
/// than sorted as equal to its neighbours, where it would hide a repeat.
fn distinct<'a, T: PartialOrd + 'a>(iter: impl Iterator<Item = &'a T>) -> bool {
    let mut items: Vec<&T> = iter
        .filter(|item| item.partial_cmp(item) == Some(std::cmp::Ordering::Equal))
        .collect();
    items.sort_unstable_by(|left, right| {
        left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal)
    });
    items.windows(2).all(|pair| pair[0] != pair[1])
}

/// Emits [`Items`] and [`UniqueItems`] for a sequence of `T`.
macro_rules! sequence {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl<T> Items for $ty {
                fn item_count(&self) -> Option<usize> {
                    Some(self.len())
                }
            }

            impl<T: PartialOrd> UniqueItems for $ty {
                fn has_unique_items(&self) -> Option<bool> {
                    Some(distinct(self.iter()))
                }
            }
        )+
    };
}

sequence!(Vec<T>, VecDeque<T>, [T]);

impl<T, const N: usize> Items for [T; N] {
    fn item_count(&self) -> Option<usize> {
        Some(N)
    }
}

impl<T: PartialOrd, const N: usize> UniqueItems for [T; N] {
    fn has_unique_items(&self) -> Option<bool> {
        Some(distinct(self.iter()))
    }
}

impl<T, S> Items for HashSet<T, S> {
    fn item_count(&self) -> Option<usize> {
        Some(self.len())
    }
}

impl<T, S> UniqueItems for HashSet<T, S> {
    fn has_unique_items(&self) -> Option<bool> {
        Some(true)
    }
}

impl<T> Items for BTreeSet<T> {
    fn item_count(&self) -> Option<usize> {
        Some(self.len())
    }
}

impl<T> UniqueItems for BTreeSet<T> {
    fn has_unique_items(&self) -> Option<bool> {
        Some(true)
    }
}

impl<K, V, S> Properties for HashMap<K, V, S> {
    fn property_count(&self) -> Option<usize> {
        Some(self.len())
    }
}

impl<K, V> Properties for BTreeMap<K, V> {
    fn property_count(&self) -> Option<usize> {
        Some(self.len())
    }
}

/// Emits [`EachItem`] for a sequence of `T`, each item at its index.
macro_rules! each_item_at_index {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl<T> EachItem for $ty {
                type Item = T;

                fn each_item<F>(&self, at: Pointer<'_>, violations: &mut Violations, mut check: F)
                where
                    F: FnMut(&T, Pointer<'_>, &mut Violations),
                {
                    for (index, item) in self.iter().enumerate() {
                        check(item, at.index(index), violations);
                    }
                }
            }
        )+
    };
}

each_item_at_index!(Vec<T>, VecDeque<T>, [T]);

impl<T, const N: usize> EachItem for [T; N] {
    type Item = T;

    fn each_item<F>(&self, at: Pointer<'_>, violations: &mut Violations, check: F)
    where
        F: FnMut(&T, Pointer<'_>, &mut Violations),
    {
        self.as_slice().each_item(at, violations, check);
    }
}

/// Emits [`EachItem`] for a set of `T`, each item at the set.
macro_rules! each_item_at_set {
    ($({$($generics:tt)*} $ty:ty),+ $(,)?) => {
        $(
            impl<$($generics)*> EachItem for $ty {
                type Item = T;

                fn each_item<F>(&self, at: Pointer<'_>, violations: &mut Violations, mut check: F)
                where
                    F: FnMut(&T, Pointer<'_>, &mut Violations),
                {
                    violations.within(at, |inner| {
                        for item in self {
                            check(item, Pointer::root(), inner);
                        }
                    });
                }
            }
        )+
    };
}

each_item_at_set!({T, S} HashSet<T, S>, {T} BTreeSet<T>);

/// Emits [`EachValue`] for a map from `K` to `V`, each value under its key.
macro_rules! each_value {
    ($({$($generics:tt)*} $ty:ty),+ $(,)?) => {
        $(
            impl<$($generics)*> EachValue for $ty {
                type Value = V;

                fn each_value<F>(&self, at: Pointer<'_>, violations: &mut Violations, mut check: F)
                where
                    F: FnMut(&V, Pointer<'_>, &mut Violations),
                {
                    for (key, value) in self {
                        match key.as_member() {
                            Some(name) => check(value, at.member(name), violations),
                            None => violations.within(at, |inner| {
                                check(value, Pointer::root(), inner);
                            }),
                        }
                    }
                }
            }
        )+
    };
}

each_value!({K: MapKey, V, S} HashMap<K, V, S>, {K: MapKey, V} BTreeMap<K, V>);

/// Emits each keyword trait for `Option` and `Nullable`, which hold no value
/// when absent or `null`, and for the wrappers with no wire form of their own.
macro_rules! through {
    ($($trait:ident :: $method:ident -> $output:ty),+ $(,)?) => {
        $(
            impl<T: $trait> $trait for Option<T> {
                fn $method(&self) -> Option<$output> {
                    self.as_ref().and_then(T::$method)
                }
            }

            impl<T: $trait> $trait for Nullable<T> {
                fn $method(&self) -> Option<$output> {
                    self.as_value().and_then(T::$method)
                }
            }

            impl<T: $trait + ?Sized> $trait for Box<T> {
                fn $method(&self) -> Option<$output> {
                    T::$method(self)
                }
            }

            impl<T: $trait + ?Sized> $trait for Arc<T> {
                fn $method(&self) -> Option<$output> {
                    T::$method(self)
                }
            }
        )+
    };
}

through!(
    Numeric::number -> f64,
    Items::item_count -> usize,
    UniqueItems::has_unique_items -> bool,
    Properties::property_count -> usize,
);

impl<T: Textual> Textual for Option<T> {
    fn text(&self) -> Option<&str> {
        self.as_ref().and_then(T::text)
    }
}

impl<T: Textual> Textual for Nullable<T> {
    fn text(&self) -> Option<&str> {
        self.as_value().and_then(T::text)
    }
}

impl<T: Textual + ?Sized> Textual for Box<T> {
    fn text(&self) -> Option<&str> {
        T::text(self)
    }
}

impl<T: Textual + ?Sized> Textual for Arc<T> {
    fn text(&self) -> Option<&str> {
        T::text(self)
    }
}

/// Emits [`EachItem`] and [`EachValue`] for `Option` and `Nullable`, which
/// hold nothing to walk when absent or `null`, and for the wrappers with no
/// wire form of their own.
macro_rules! each_through {
    ($($trait:ident :: $method:ident -> $output:ident),+ $(,)?) => {
        $(
            impl<T: $trait> $trait for Option<T> {
                type $output = T::$output;

                fn $method<F>(&self, at: Pointer<'_>, violations: &mut Violations, check: F)
                where
                    F: FnMut(&T::$output, Pointer<'_>, &mut Violations),
                {
                    if let Some(value) = self {
                        value.$method(at, violations, check);
                    }
                }
            }

            impl<T: $trait> $trait for Nullable<T> {
                type $output = T::$output;

                fn $method<F>(&self, at: Pointer<'_>, violations: &mut Violations, check: F)
                where
                    F: FnMut(&T::$output, Pointer<'_>, &mut Violations),
                {
                    if let Some(value) = self.as_value() {
                        value.$method(at, violations, check);
                    }
                }
            }

            impl<T: $trait + ?Sized> $trait for Box<T> {
                type $output = T::$output;

                fn $method<F>(&self, at: Pointer<'_>, violations: &mut Violations, check: F)
                where
                    F: FnMut(&T::$output, Pointer<'_>, &mut Violations),
                {
                    T::$method(self, at, violations, check);
                }
            }

            impl<T: $trait + ?Sized> $trait for Arc<T> {
                type $output = T::$output;

                fn $method<F>(&self, at: Pointer<'_>, violations: &mut Violations, check: F)
                where
                    F: FnMut(&T::$output, Pointer<'_>, &mut Violations),
                {
                    T::$method(self, at, violations, check);
                }
            }
        )+
    };
}

each_through!(EachItem::each_item -> Item, EachValue::each_value -> Value);
