//! Describing Rust types as JSON Schema.
//!
//! # No silent weak schemas
//!
//! A type that cannot produce a *constraining* schema has no [`Schema`]
//! implementation. There is no degradation to `{}` or `true` behind your back.
//!
//! ```compile_fail
//! fn describable<T: kynos::schema::Schema>() {}
//!
//! // `serde_json::Value` has no `Schema` implementation, so a handler taking
//! // `Json<Value>` does not typecheck.
//! describable::<serde_json::Value>();
//! ```
//!
//! If a payload really is unconstrained, say so in the type:
//!
//! ```
//! fn describable<T: kynos::schema::Schema>() {}
//!
//! describable::<kynos::schema::unchecked::Unchecked<serde_json::Value>>();
//! ```
//!
//! [`Unchecked`](unchecked::Unchecked) emits the permissive schema, annotates it in the emitted
//! document, and makes `Router::validate` report a warning. Weakness is
//! allowed; *silent* weakness is not.
//!
//! # What the standard library gets
//!
//! | Rust | Schema |
//! | --- | --- |
//! | `bool` | `boolean` |
//! | `String`, `str` | `string` |
//! | `char` | `string`/`char`, with `minLength` and `maxLength` of 1 |
//! | `i8`–`i32` | `integer`/`int8`–`int32`, with the type's exact range |
//! | `u8`–`u32` | `integer`/`uint8`–`uint32`, with the type's exact range |
//! | `i64`, `u64` | `integer`/`int64`, `uint64`; of their bounds only `u64`'s `minimum: 0` survives an `f64`, so it is the only one stated |
//! | `NonZeroU8`–`NonZeroU64` | the base integer's schema, with `minimum: 1` |
//! | `NonZeroI8`–`NonZeroI64` | the base integer's schema, with `not: {const: 0}`, since zero sits inside the range where no bound removes it |
//! | `f32`, `f64` | `number`/`float`, `number`/`double` |
//! | `Option<T>` | `T`, widened to admit `null` |
//! | [`Nullable<T>`](Nullable) | `T`, widened to admit `null`, and never `required` |
//! | `Box<T>`, `Arc<T>`, `&T`, `Cow<'_, T>` | `T`, under `T`'s own component name |
//! | `Vec<T>`, `VecDeque<T>`, `[T]` | `array` with `items` |
//! | `[T; N]` | `array` of exactly `N` |
//! | `HashSet<T>`, `BTreeSet<T>` | `array` with `uniqueItems` |
//! | `HashMap<K, V>`, `BTreeMap<K, V>` | `object`; `K: MapKey` supplies `propertyNames` |
//! | tuples up to twelve | `array` with `prefixItems`, closed by `items: false` and bounded by `minItems` |
//! | `()` | `null` |
//! | `Ipv4Addr`, `Ipv6Addr`, `IpAddr` | `string`/`ipv4`, `string`/`ipv6`, `anyOf` the two |
//!
//! Each `format` above is either defined by OpenAPI itself or registered in the
//! OAI Format Registry, where support is optional. A tool that does not
//! recognise a format falls back to the `type` alone. For `int8`–`int32` and
//! `uint8`–`uint32` the implied bounds are emitted beside the format as
//! keywords, so that tool still receives them; `int64` carries none and
//! `uint64` only `minimum: 0`, as the table states. These tables are the
//! mapping; `docs/schema.md` records where each format comes from and why each
//! row reads as it does.
//!
//! # Behind a feature flag
//!
//! A scalar type from outside `std` gets an implementation once its crate is a
//! Kynos dependency. Each arrives additive and off by default, and names the
//! crate's major version, so the crate's next major arrives as a feature beside
//! it rather than in its place.
//!
//! | Rust | Schema | Feature |
//! | --- | --- | --- |
//! | `uuid::Uuid` | `string`/`uuid` | `uuid1` |
//! | `chrono::NaiveDate` | `string`/`date` | `time-chrono04` |
//! | `chrono::NaiveTime` | `string`/`time-local` | `time-chrono04` |
//! | `chrono::NaiveDateTime` | `string`/`date-time-local` | `time-chrono04` |
//! | `chrono::DateTime<Utc>`, `<FixedOffset>` | `string`/`date-time` | `time-chrono04` |
//! | `jiff::civil::Date` | `string`/`date` | `time-jiff02`, `time-jiff1` |
//! | `jiff::civil::Time` | `string`/`time-local` | `time-jiff02`, `time-jiff1` |
//! | `jiff::civil::DateTime` | `string`/`date-time-local` | `time-jiff02`, `time-jiff1` |
//! | `jiff::Timestamp` | `string`/`date-time` | `time-jiff02`, `time-jiff1` |
//! | `jiff::Zoned` (jiff 1's `ZonedDateTime`) | `string`/`date-time-zoned`, with a pattern | `time-jiff02`, `time-jiff1` |
//! | `jiff::Span`, `jiff::SignedDuration` | `string`/`duration` | `time-jiff02`, `time-jiff1` |
//! | `rust_decimal::Decimal` | `string`/`decimal` | `decimal-rust1` |
//! | `bigdecimal::BigDecimal` | `string`/`decimal` | `decimal-big04` |
//!
//! `time-jiff02` and `time-jiff1` implement the same types for jiff 0.2 and
//! jiff 1, onto the same shapes, and may be enabled together.
//!
//! `time-chrono04` is deprecated: chrono is unmaintained (RUSTSEC-2026-0543).
//! Its types keep their implementations, but each one a route attribute or
//! derive is handed warns, and the feature may be removed in any future 0.x
//! minor. `time-jiff1` maps onto the same shapes, so moving changes no schema.
//!
//! `time` is an umbrella carrying the shapes a backend maps onto; it names no
//! crate and does not compile alone.
//!
//! The offset-less types take `date-time-local` and `time-local` because RFC
//! 3339's `date-time` and `time` require an offset. `jiff::Zoned` writes RFC
//! 9557, which no registered format covers, so it carries a pattern and a
//! Kynos-named format. A decimal is a *string* carrying `decimal`, since a JSON
//! number round-trips through an `f64` in most consumers. `docs/schema.md`
//! gives the reasoning for each.
//!
//! # Types deliberately left without an implementation
//!
//! | Rejected | Why | Use instead |
//! | --- | --- | --- |
//! | `serde_json::Value`, `Map`, `RawValue` | the schema would be `true` | a derived type, or [`Unchecked`](unchecked::Unchecked) |
//! | `HashMap<String, Value>` | `additionalProperties: true` | `HashMap<String, T> where T: Schema` |
//! | `usize`, `isize` | the width depends on the build target, and a wire contract must not depend on where it was compiled | `u32`/`u64`/`i32`/`i64`, which name their width |
//! | `u128`, `i128` | outside JSON's safe integer range, and no registered format covers them | a newtype over `String` carrying its own [`Schema`], or `u64` |
//! | `SystemTime`, `Instant`, `Duration` | serde emits a seconds/nanos pair nobody wants as a contract | `chrono::DateTime<Utc>` or `jiff::Timestamp`; `jiff::Span` for a duration |
//! | `chrono::TimeDelta` | serializes as a `[seconds, nanos]` array, the shape `Duration` is refused for | `jiff::Span`, or a newtype emitting `string`/`duration` |
//! | `chrono::DateTime<Local>` | the offset comes from the process environment, so the contract would depend on where the server runs | `DateTime<Utc>`, or `DateTime<FixedOffset>` to keep an offset |
//! | `PathBuf`, `OsString` | platform-dependent, not guaranteed to be UTF-8 | `String`, which claims nothing beyond being text |
//! | `Box<dyn Trait>` | no schema exists | a closed enum deriving [`Schema`] |
//!
//! # How this module is laid out
//!
//! [`Schema`] lives here, with [`SerdeTagged`] for a type serde writes under a
//! tag of its own; [`registry`] collects what a description refers to,
//! [`unchecked`] is the explicit escape from constraint, [`constraints`] holds
//! what a derive attaches to a field, and [`flatten`] holds the markers that
//! say how a type composes when `#[serde(flatten)]` makes its members another
//! object's.

pub mod constraints;
pub mod flatten;
pub mod registry;
pub mod unchecked;

// Implementations only, so nothing here for a canonical path to point at.
mod impls;

use kynos_openapi::{ComponentName, Schema as OpenApiSchema};

use crate::schema::{
    constraints::{ConstraintProblem, Pointer, Violations},
    registry::Registry,
};

/// A type that can describe itself as a JSON Schema.
///
/// Normally derived. Implement it by hand only for a newtype over something
/// that already implements it, or for a type whose wire form is not the one
/// serde would produce.
///
/// # What an implementation returns
///
/// The schema *body*, never a `$ref` to itself. Naming, deduplication and
/// cycle-breaking belong to [`Registry::resolve`], so an implementation reaches
/// its field types through `registry.resolve::<T>()` rather than `T::schema`.
///
/// The one exception is a wrapper with no wire form of its own — `Box<T>`,
/// `Arc<T>`, `&T`, `Cow<'_, T>` — which *is* `T` and delegates to `T::schema` directly; `resolve`
/// there would return a `$ref` to the component being defined.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot describe itself as a schema",
    label = "not describable",
    note = "derive it with `#[derive(kynos::Schema)]`",
    note = "some types are refused on purpose — `serde_json::Value`, `usize`, `SystemTime` and \
            friends. Wrap one in `kynos::schema::unchecked::Unchecked` to say the payload really \
            is unconstrained"
)]
pub trait Schema {
    /// The RFC 9457 problem a value of this type answers with when it breaks a
    /// bound [`check_constraints`](Self::check_constraints) reports, or `None`
    /// for an `about:blank` one.
    ///
    /// Read by the extractor that decoded the value — a body extractor's `T`, a
    /// `QueryString`'s `T`, a derived parameter group, else the type of its
    /// field —
    /// into both the rejection it sends and the response its operation
    /// declares, so an application publishing its own problem catalogue keeps
    /// Kynos enforcing what the document declares. The problem names its
    /// `type`, and may name its `title`, a 422 for a parameter as for a body,
    /// and a `detail` naming the first failure; see [`ConstraintProblem`]. A
    /// body that does not decode into the type at all is still `about:blank`,
    /// since no bound was consulted.
    ///
    /// Only the decoded type's own answer counts: a member whose type names
    /// another one breaks a bound under the type holding it. `Option`,
    /// `Nullable`, `Box`, `Arc`, `&T` and `Cow` are their `T` and answer as it
    /// does.
    ///
    /// `#[derive(Schema)]` sets it with `#[schema(constraint_problem = ...)]`
    /// on the type.
    ///
    /// ```
    /// use kynos::{
    ///     openapi::Schema as OpenApiSchema,
    ///     schema::{Schema, constraints::ConstraintProblem, registry::Registry},
    /// };
    ///
    /// struct Limit(u32);
    ///
    /// impl Schema for Limit {
    ///     const CONSTRAINT_PROBLEM: Option<ConstraintProblem> = Some(
    ///         ConstraintProblem::of_type("https://errors.example.com/validation-failed")
    ///             .unprocessable(),
    ///     );
    ///
    ///     fn schema(registry: &mut Registry) -> OpenApiSchema {
    ///         u32::schema(registry)
    ///     }
    /// }
    /// ```
    const CONSTRAINT_PROBLEM: Option<ConstraintProblem> = None;

    /// Produces the schema body for this type.
    ///
    /// Field and element types go through [`Registry::resolve`]; see the trait
    /// documentation for why.
    fn schema(registry: &mut Registry) -> OpenApiSchema;

    /// The component name this type is registered under, if it has one.
    ///
    /// Anonymous types — tuples, `Option<T>`, `Vec<T>` — return `None` and are
    /// inlined. Named structs and enums return a name and are `$ref`'d; a
    /// generic one takes the name [`instantiation_name`] mangles for each
    /// instantiation, which a [`NamedInstantiation`] replaces.
    #[must_use]
    fn name() -> Option<ComponentName> {
        None
    }

    /// Reports each bound this value breaks, locating it under `at`.
    ///
    /// The runtime half of the `#[schema(...)]` constraints a derived field
    /// carries: `#[derive(Schema)]` generates it to check each field against
    /// its own bounds and to descend into each field's value. An extractor runs
    /// it on the value it decoded and refuses when anything was reported: a body
    /// extractor with a 422, and `QueryString` and the parameter derives with a
    /// 400, or the 422 the type's [`CONSTRAINT_PROBLEM`](Self::CONSTRAINT_PROBLEM)
    /// asks for. [`constraints`] says which bounds are enforced.
    ///
    /// The default reports nothing, which is right for a type with no bounds
    /// and no members. A container implements it to descend into its members;
    /// a hand implementation for a newtype delegates to its member.
    // An empty body, since cargo-mutants' `()` replacement of a `let _` body
    // would be an equivalent mutant.
    #[expect(
        unused_variables,
        reason = "the names are what rustdoc shows an implementor"
    )]
    fn check_constraints(&self, at: Pointer<'_>, violations: &mut Violations) {}
}

/// A type serde writes under a tag of its own: an internally or adjacently
/// tagged enum, or a named struct carrying `#[serde(tag = "...")]`.
///
/// `#[derive(Schema)]` implements it for every such type, from the same
/// reading of its serde attributes that names the tag in its schema, so the
/// two cannot disagree. A type serde writes untagged has no implementation,
/// and a bound on this trait refuses it at compile time.
///
/// ```
/// # #[cfg(feature = "macros")]
/// # {
/// use kynos::schema::SerdeTagged;
///
/// #[derive(kynos::Schema, serde::Serialize)]
/// #[serde(tag = "kind", rename_all = "snake_case")]
/// enum ServerEvent {
///     Tick { fingerprint: String },
///     ShuttingDown,
/// }
///
/// assert_eq!(ServerEvent::TAG, "kind");
/// assert_eq!(ServerEvent::VARIANTS, ["tick", "shutting_down"]);
/// assert_eq!(ServerEvent::ShuttingDown.variant(), "shutting_down");
/// # }
/// ```
///
/// A tagged struct is its own single variant, under its serde name.
///
/// Implement it by hand only beside a hand-written [`Schema`] for a type
/// serde tags; the names are then yours to keep equal to what serde writes.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not written under a serde tag",
    label = "untagged",
    note = "tag it with `#[serde(tag = \"...\")]` and derive `kynos::Schema`, which implements \
            `SerdeTagged` for an internally or adjacently tagged enum and a tagged named struct"
)]
pub trait SerdeTagged {
    /// The member serde writes the tag as: the value of `#[serde(tag = "...")]`.
    const TAG: &'static str;

    /// Every value serde writes the tag with, one per variant serde writes, in
    /// declaration order and renamed as serde renames them.
    ///
    /// A variant serde skips when serializing is not among them.
    const VARIANTS: &'static [&'static str];

    /// The value serde writes this value's tag with.
    ///
    /// One of [`VARIANTS`](Self::VARIANTS), save for a variant serde skips when
    /// serializing, which serde refuses to write at all.
    fn variant(&self) -> &'static str;
}

/// The component name of one instantiation of a generic type: `base`, then each
/// type argument's own component name in declaration order, joined by `_`.
///
/// `None` where any argument has no name, so the instantiation is inlined:
/// `Page<User>` is `Page_User`, while `Page<u64>` and `Page<Vec<User>>` have no
/// name to give their argument. `#[derive(Schema)]` names every generic type
/// this way, passing a const argument as its value's name, so `Batch<User, 2>`
/// is `Batch_User_2`, and a hand implementation over a generic type may do the
/// same. Two types mangling to one name are caught as a
/// [`SchemaConflict`](registry::SchemaConflict) when their schemas differ.
///
/// ```
/// use kynos::{openapi::ComponentName, schema::instantiation_name};
///
/// let user = ComponentName::new("User").ok();
/// let named = instantiation_name("Page", &[user.clone()]);
/// assert_eq!(named.as_ref().map(ComponentName::as_str), Some("Page_User"));
/// assert_eq!(instantiation_name("Page", &[user, None]), None);
/// ```
#[must_use]
pub fn instantiation_name(
    base: &str,
    arguments: &[Option<ComponentName>],
) -> Option<ComponentName> {
    let mut mangled = String::from(base);
    for argument in arguments {
        mangled.push('_');
        mangled.push_str(argument.as_ref()?.as_str());
    }
    ComponentName::sanitized(&mangled).ok()
}

/// One instantiation of a generic type, published under a component name of
/// its own in place of the one [`instantiation_name`] mangles.
///
/// Declared with `kynos::name_instantiation!`, which writes the type alias and
/// this implementation from one line, and registered with
/// [`Router::name_instantiation`](crate::router::Router::name_instantiation):
///
/// ```
/// # #[cfg(feature = "macros")]
/// # {
/// #[derive(kynos::Schema, serde::Serialize)]
/// struct Page<T> {
///     items: Vec<T>,
///     next_cursor: Option<String>,
/// }
///
/// #[derive(kynos::Schema, serde::Serialize)]
/// struct TorrentSummary {
///     name: String,
/// }
///
/// kynos::name_instantiation! {
///     /// One page of torrents, ordered by infohash.
///     pub TorrentPage = Page<TorrentSummary>;
/// }
///
/// let router = kynos::Router::<()>::new().name_instantiation::<TorrentPage>();
/// # let _ = router;
/// # }
/// ```
///
/// Every `$ref` the registry would have written to `Page_TorrentSummary`
/// then names `TorrentPage`, and no `Page_TorrentSummary` component exists.
/// The replacement is keyed by that mangled name, so `Box<TorrentPage>` and
/// `Arc<TorrentPage>` are renamed with it. A name mangled *from* it is not:
/// `Wrapper<TorrentPage>` is still `Wrapper_Page_TorrentSummary`, since the
/// derive reads its arguments' names without a registry.
///
/// One implementation per type is all coherence allows, so one instantiation
/// cannot be given two names in one program; two types sharing a mangled name
/// can, and that is refused when the document is built, as is a type with no
/// component name to replace and a [`NAME`](Self::NAME) that is not one.
///
/// Implementing a foreign trait for an instantiation is subject to the orphan
/// rule: the generic type must be declared in the crate naming its
/// instantiation.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a named instantiation",
    label = "no component name of its own",
    note = "declare one with `kynos::name_instantiation!(Name = {Self});`"
)]
pub trait NamedInstantiation: Schema {
    /// The component name the instantiation is published under.
    ///
    /// `name_instantiation!` takes it from the alias's identifier.
    const NAME: &'static str;

    /// The component's `description`, in place of the generic type's own.
    ///
    /// `name_instantiation!` takes it from the alias's doc comment, and leaves
    /// the generic type's own prose where the alias has none.
    const DESCRIPTION: Option<&'static str> = None;
}

/// A type usable as a JSON object key.
///
/// JSON object keys are strings, so a map's `propertyNames` is built as a
/// *string* schema plus whatever [`key_constraints`](Self::key_constraints)
/// returns; string-ness holds by construction.
///
/// ```no_run
/// # use kynos::schema::{MapKey, Schema, constraints::Constraints};
/// # struct Sku;
/// # impl Schema for Sku {
/// #     fn schema(_: &mut kynos::schema::registry::Registry) -> kynos::openapi::Schema {
/// #         todo!()
/// #     }
/// # }
/// impl MapKey for Sku {
///     fn key_constraints() -> Constraints {
///         Constraints::new().pattern("^[A-Z]{3}-[0-9]{4}$")
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a JSON object key",
    label = "not a map key",
    note = "JSON object keys are strings; implement `kynos::schema::MapKey` for a string-shaped \
            newtype, or key the map by `String`"
)]
pub trait MapKey: Schema {
    /// What a key must satisfy beyond being a string.
    ///
    /// Nothing, by default, so a map keyed by a plain [`String`] emits no
    /// `propertyNames`.
    ///
    /// A map's [`check_constraints`](Schema::check_constraints) holds each key
    /// to the `min_length`, `max_length` and `pattern` set here, reporting a
    /// key that breaks one at the map. It reads the key through
    /// [`as_member`](Self::as_member), so a key type returning `None` there has
    /// these described and not checked. `format` is an annotation. `pattern`
    /// is ECMA-262, as a field's is; one no check could enforce, or any
    /// without the `pattern` feature, refuses the router with
    /// [`Error::KeyPattern`](crate::Error::KeyPattern) when it is built.
    // Its one mutant is `Default::default()`, which this is.
    #[cfg_attr(test, mutants::skip)]
    #[must_use]
    fn key_constraints() -> constraints::Constraints {
        constraints::Constraints::default()
    }

    /// This key as the member name it is written under, where it is one
    /// without being formatted.
    ///
    /// Read to check the key against [`key_constraints`](Self::key_constraints)
    /// and to locate a violation inside the map's value. `None`, the default,
    /// leaves the key unchecked and costs the value a precise location: a
    /// violation inside it is then reported at the map itself, naming where
    /// inside the value it was. A key type that declares a length bound
    /// returns `Some` here for it to be enforced.
    fn as_member(&self) -> Option<&str> {
        None
    }
}

impl MapKey for String {
    fn as_member(&self) -> Option<&str> {
        Some(self)
    }
}

/// A value one parameter carries: a path variable, a query parameter, a header
/// or a cookie.
///
/// A parameter is text. The parameter derives read a field with
/// [`FromStr`](std::str::FromStr), write it with [`Display`](std::fmt::Display),
/// and describe it by its [`Schema`], so implementing this promises that the
/// three agree on one value: `Display` writes what the schema describes,
/// `FromStr` reads it back, and the schema is not an object or an array, which
/// the compiler cannot check.
///
/// Implemented for the scalars Kynos describes whose `Display` writes the form
/// their schema names, with accepted exceptions where `Display` writes text the
/// schema does not admit and `FromStr` reads it back, so a field accepts it:
///
/// - a non-finite `f32` or `f64` writes `NaN`, `inf` or `-inf`, which no
///   `number` admits;
/// - a chrono `NaiveDate` outside the years 0000–9999 writes a sign, as in
///   `+10000-01-01` or `-0001-01-01`, and a jiff `civil::Date`,
///   `civil::DateTime`, `Timestamp` or `Zoned` before year 0 writes a sign and
///   six digits, as in `-000001-01-01`, which neither RFC 3339 nor `Zoned`'s
///   pattern admits;
/// - jiff's `Span` and `SignedDuration` write ISO 8601 durations, which RFC
///   3339's `duration` only partly admits: a leading `-` (`-PT1H`), fractional
///   seconds (`PT0.5S`), a skipped unit (`PT1H30S`) and weeks with days
///   (`P1W2D`) fall outside it.
///
/// The dates and durations write the text serde writes for a body; a newtype
/// whose `FromStr` refuses them is the remedy where that matters. An
/// `Option<T>` field is the derive's business: it makes the parameter optional,
/// bounds `T`, and describes the parameter by `T`'s schema, which admits no
/// `null` that a parameter could not carry.
///
/// ```compile_fail
/// # use std::{fmt, str::FromStr};
/// fn param_value<T: kynos::schema::ParamValue>() {}
///
/// // An object, whatever its `FromStr` and `Display` say.
/// #[derive(kynos::Schema)]
/// struct Point {
///     x: i32,
///     y: i32,
/// }
/// # impl FromStr for Point {
/// #     type Err = fmt::Error;
/// #     fn from_str(_: &str) -> Result<Self, Self::Err> { Err(fmt::Error) }
/// # }
/// # impl fmt::Display for Point {
/// #     fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
/// #         write!(f, "{},{}", self.x, self.y)
/// #     }
/// # }
///
/// param_value::<Point>();
/// ```
///
/// A newtype or an enum whose schema is one value opts in:
///
/// ```
/// use std::{fmt, num::ParseIntError, str::FromStr};
///
/// use kynos::schema::{ParamValue, Schema, registry::Registry};
///
/// struct UserId(u64);
///
/// impl Schema for UserId {
///     fn schema(registry: &mut Registry) -> kynos::openapi::Schema {
///         u64::schema(registry)
///     }
/// }
///
/// impl FromStr for UserId {
///     type Err = ParseIntError;
///
///     fn from_str(raw: &str) -> Result<Self, Self::Err> {
///         raw.parse().map(Self)
///     }
/// }
///
/// impl fmt::Display for UserId {
///     fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
///         self.0.fmt(f)
///     }
/// }
///
/// impl ParamValue for UserId {}
///
/// #[derive(kynos::PathParams)]
/// struct UserPath {
///     id: UserId,
/// }
/// ```
///
/// `#[derive(kynos::ParamValue)]` writes the two delegating impls and the
/// marker for a newtype, bounding its field by `ParamValue`; its `Schema` is
/// still yours:
///
/// ```
/// #[derive(kynos::Schema, kynos::ParamValue)]
/// struct PageLimit(#[schema(maximum = 1000)] u32);
///
/// assert_eq!(PageLimit(50).to_string(), "50");
/// assert!(matches!("50".parse(), Ok(PageLimit(50))));
/// ```
///
/// A field-less enum derives all three from the names its `Schema` derive
/// publishes, so the parameter's `enum` and its decoder cannot disagree, and
/// other text is refused with [`UnknownVariant`]:
///
/// ```
/// #[derive(serde::Serialize, serde::Deserialize, kynos::Schema, kynos::ParamValue)]
/// #[serde(rename_all = "snake_case")]
/// enum Phase {
///     Checking,
///     AwaitingMetadata,
/// }
///
/// assert_eq!(Phase::AwaitingMetadata.to_string(), "awaiting_metadata");
/// assert!(matches!("checking".parse(), Ok(Phase::Checking)));
/// let refused = "seeding".parse::<Phase>().err().map(|error| error.to_string());
/// let expected = "expected one of `checking`, `awaiting_metadata`";
/// assert_eq!(refused.as_deref(), Some(expected));
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a value one parameter carries",
    label = "not one parameter value",
    note = "a parameter field is read with `FromStr`, written with `Display` and described by \
            its `Schema`, so that schema must describe one value, not an object or an array; \
            derive or implement `kynos::schema::ParamValue` for a newtype or enum whose schema \
            does",
    note = "for a structured query such as a search filter, take the whole query string as \
            `kynos::extract::params::querystring::QueryString` under `openapi32`"
)]
pub trait ParamValue:
    Schema + std::str::FromStr<Err: std::fmt::Display> + std::fmt::Display
{
}

/// The `FromStr` error of an enum deriving [`ParamValue`]: text naming none of
/// its variants.
///
/// Carries the names the enum reads, in declaration order, and not the text
/// refused, which a parameter rejection already reports beside the parameter's
/// name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownVariant {
    expected: &'static [&'static str],
}

impl UnknownVariant {
    /// The error refusing text that is none of `expected`.
    #[must_use]
    pub const fn new(expected: &'static [&'static str]) -> Self {
        Self { expected }
    }

    /// Every name the enum reads, in declaration order.
    #[must_use]
    pub const fn expected(&self) -> &'static [&'static str] {
        self.expected
    }
}

impl std::fmt::Display for UnknownVariant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.expected {
            [] => f.write_str("expected no value"),
            [only] => write!(f, "expected `{only}`"),
            [first, rest @ ..] => {
                write!(f, "expected one of `{first}`")?;
                rest.iter().try_for_each(|name| write!(f, ", `{name}`"))
            }
        }
    }
}

impl std::error::Error for UnknownVariant {}

/// A field-less enum, each variant named by one `&'static str`.
///
/// `#[derive(kynos::ParamValue)]` implements it for an enum from the names its
/// `Schema` derive publishes, so a column, a log field or a lookup reads the
/// wire name without restating it or allocating:
///
/// ```
/// # #[cfg(feature = "macros")]
/// # {
/// use kynos::schema::UnitEnum;
///
/// #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
/// #[derive(kynos::Schema, kynos::ParamValue)]
/// #[serde(rename_all = "lowercase")]
/// enum ReportStatus {
///     Open,
///     Dismissed,
/// }
///
/// assert_eq!(ReportStatus::Open.as_str(), "open");
/// assert_eq!(ReportStatus::VARIANTS, [ReportStatus::Open, ReportStatus::Dismissed]);
/// let names: Vec<_> = ReportStatus::VARIANTS.iter().map(UnitEnum::as_str).collect();
/// assert_eq!(names, ["open", "dismissed"]);
/// # }
/// ```
///
/// A trait rather than inherent items, so a type's own `as_str` or `VARIANTS`
/// still compiles, and generic code can range over any such enum. Reading a
/// name back is `FromStr`, which the derive also implements.
///
/// It is not in `kynos::prelude`; import it where you call it. Once it is in
/// scope its `as_str(&self)` wins a method call through a reference over an
/// inherent by-value `fn as_str(self)`, and `T::VARIANTS` is ambiguous beside
/// another imported trait declaring `VARIANTS`, such as strum's
/// `VariantNames`. Where a type has either, call the trait by its path:
/// `UnitEnum::as_str(&value)`, `<T as UnitEnum>::VARIANTS`.
///
/// Implement it by hand only beside a hand-written `Display`; the names are
/// then yours to keep equal to what it writes.
pub trait UnitEnum: Sized + 'static {
    /// Every variant, in declaration order: the values themselves, where
    /// [`SerdeTagged::VARIANTS`], whose variants may hold data, lists names.
    const VARIANTS: &'static [Self];

    /// The variant's name: the text its `Display` writes.
    fn as_str(&self) -> &'static str;
}

/// A member of a JSON Merge Patch (RFC 7396): left out, sent as `null`, or
/// sent with a value.
///
/// RFC 7396 §2 reads the three apart: a member left out leaves the target
/// alone, `null` removes it, and a value replaces it. `Option<T>` cannot hold
/// all three, so a clearable member is a `Nullable<T>`:
///
/// ```
/// # #[cfg(feature = "macros")]
/// # {
/// use kynos::schema::Nullable;
///
/// #[derive(kynos::Schema, serde::Deserialize)]
/// struct EntryPatch {
///     #[serde(default)]
///     #[schema(max_length = 10_000)]
///     notes: Nullable<String>,
/// }
///
/// let mut notes = Some("draft".to_owned());
///
/// let patch: EntryPatch = serde_json::from_str("{}").unwrap();
/// patch.notes.apply_to(&mut notes);
/// assert_eq!(notes.as_deref(), Some("draft"));
///
/// let patch: EntryPatch = serde_json::from_str(r#"{"notes": null}"#).unwrap();
/// patch.notes.apply_to(&mut notes);
/// assert_eq!(notes, None);
/// # }
/// ```
///
/// Its schema is `T`'s, widened to admit `null`, as `Option<T>`'s is, and a
/// `#[schema(...)]` bound applies to the value alone.
///
/// serde reads a member left out as [`Absent`](Self::Absent) only under
/// `#[serde(default)]`, on the field or its struct: without one, serde hands
/// the missing member to the type as `null`, which would clear it. A
/// `Nullable` field serde reads without a default is therefore refused by
/// `#[derive(Schema)]`, and with one it is never `required`. The derive
/// recognises the type by its last path segment, so an alias of it is not
/// recognised. A `Nullable` member serde reads with no derive in between, such
/// as a hand-written `Deserialize`, owes the same default.
///
/// It is read and never written: it has no `Serialize`, since `Absent` has no
/// value to write and a response states each member it carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Nullable<T> {
    /// Left out of the patch: the target member is left alone.
    #[default]
    Absent,
    /// Sent as `null`: the target member is removed.
    Null,
    /// Sent with a value: the target member is replaced.
    Value(T),
}

impl<T> Nullable<T> {
    /// Whether the member was left out.
    #[must_use]
    pub const fn is_absent(&self) -> bool {
        matches!(self, Self::Absent)
    }

    /// Whether the member was sent as `null`.
    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// The value sent, or `None` where the member was left out or `null`.
    #[must_use]
    pub const fn as_value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Absent | Self::Null => None,
        }
    }

    /// Borrows the value, keeping which of the three this is.
    #[must_use]
    pub const fn as_ref(&self) -> Nullable<&T> {
        match self {
            Self::Absent => Nullable::Absent,
            Self::Null => Nullable::Null,
            Self::Value(value) => Nullable::Value(value),
        }
    }

    /// Maps the value, keeping which of the three this is.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Nullable<U> {
        match self {
            Self::Absent => Nullable::Absent,
            Self::Null => Nullable::Null,
            Self::Value(value) => Nullable::Value(f(value)),
        }
    }

    /// Applies the member to `target` as RFC 7396 does: left out leaves it
    /// alone, `null` clears it, and a value replaces it.
    pub fn apply_to(self, target: &mut Option<T>) {
        match self {
            Self::Absent => {}
            Self::Null => *target = None,
            Self::Value(value) => *target = Some(value),
        }
    }
}

/// `null` is [`Null`](Nullable::Null) and anything else `T`'s value. A member
/// left out reaches this as `null` too, unless `#[serde(default)]` fills it
/// with [`Absent`](Nullable::Absent) first.
impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Nullable<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(deserializer).map(|value| value.map_or(Self::Null, Self::Value))
    }
}

/// Whether `schema`'s `type` names `null`, whatever its other keywords say.
pub(crate) fn type_admits_null(schema: &OpenApiSchema) -> bool {
    use kynos_openapi::model::schema::types::{SchemaType, TypeSet};

    schema
        .as_object()
        .and_then(|object| object.ty.as_ref())
        .is_some_and(|ty| match ty {
            TypeSet::One(one) => *one == SchemaType::Null,
            TypeSet::Many(many) => many.contains(&SchemaType::Null),
        })
}

#[cfg(test)]
mod tests;
