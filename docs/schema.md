# Schemas

## The rule

A type describes itself. Nothing outside a type may say what a value *is*.

`format` is an identity claim — `uuid`, `date-time`, `decimal` each assert that a
string is a particular kind of thing. That claim follows from the Rust type or it
follows from nothing, so it belongs to the type's [`Schema`](../crates/kynos/src/schema/mod.rs)
implementation and to no other place. Annotating a `String` as a UUID is the
anti-pattern this document exists to close: it puts the claim somewhere the
compiler cannot check it and the type cannot honour it.

Field constraints are the opposite case and stay where they are. `minimum`,
`pattern`, `min_length` and their siblings are business rules about a particular
field, not statements about what the type is, so they are declared per field with
`#[schema(...)]`.

**Policy:**

- `format` is not part of the `#[schema(...)]` field grammar. Naming it is a
  compile error that names the remedy.
- A vendor or application format is expressed by a type — either one of the
  feature-gated types below, or a newtype with its own `Schema` implementation.
- A type whose emitted `format` does not match what serde actually reads and
  writes is a bug, not a convenience. The description follows the wire form.

## Where `format` values come from

Three vocabularies, and the distinction matters because their guarantees differ.

| Source | Members | Guarantee |
| --- | --- | --- |
| Defined by OAS itself | `int32`, `int64`, `float`, `double`, `password` | Named in the specification ([3.1.2 §Data Type Format](../references/3.1.2.md)) |
| The JSON Schema Validation vocabulary | `date-time`, `date`, `time`, `duration`, `uuid`, `uri`, `ipv4`, `ipv6`, `email`, `regex` and the rest of §7.3 | Non-validating annotations by default |
| The [OAI Format Registry](https://spec.openapis.org/registry/format/) | `date-time-local`, `time-local`, `decimal`, `decimal128`, `char`, `int8`–`int64`, `uint8`–`uint64`, `http-date`, `media-range`, … | "Support for any registered format is strictly OPTIONAL, and support for one registered format does not imply support for any others" |

Two consequences Kynos relies on:

- **Unrecognised formats degrade, they do not break.** "Tools that do not
  recognize a specific `format` MAY default back to the `type` alone, as if the
  `format` is not specified." So a registered-but-obscure format costs nothing,
  and emitting bounds *alongside* a width format means a tool that ignores
  `uint32` still receives the real constraint.
- **An unregistered format is legal.** The vocabulary is open. Kynos emits one
  exactly once, for `jiff::Zoned`, and says so below.

`binary`, `byte` and `base64url` are registered but **deprecated**. Kynos never
emits them; see [Binary content](#binary-content).

## The standard library

The mapping is the table under
[What the standard library gets](https://docs.rs/kynos/latest/kynos/schema/index.html#what-the-standard-library-gets)
in the `kynos::schema` rustdoc, beside the implementations it describes. A leaf
implementation returns its schema directly; a composite — `Vec<T>`, a map, a
tuple, a derived struct — reaches its members through
[`Registry::resolve`](../crates/kynos/src/schema/registry.rs), which registers a
named type once and hands back a `$ref`.

`i64` and `u64` carry no maximum because `i64::MAX` and `u64::MAX` are not
representable in an `f64`, and JSON Schema bounds are numbers. A rounded bound
would forbid values the type accepts or accept values it does not, so the width
is left to the format, which is the only honest thing the vocabulary can say.
`u64` keeps `minimum: 0` because that bound *is* exactly representable.

The unsigned widths are registered, so a `u32` is `uint32` and not a widened
`int64`.

A `NonZero` integer is its base integer's schema with zero excluded, since serde
writes it as that integer and refuses `0`. An unsigned one raises `minimum` to
1, which is exact at every width, so `NonZeroU64` still states no maximum. A
signed one keeps its base's range and adds `not: {const: 0}`: zero sits inside
the range, where no bound can remove it, and leaving it admitted would make the
schema accept a value the type refuses. The 128-bit and pointer-sized `NonZero`
forms have no implementation, for the reasons their bases have none.

## Behind a feature flag

A scalar type from outside `std` gets an implementation only when its crate is a
Kynos dependency, and each such crate arrives feature-gated and additive. The
umbrella flags exist so the shape of a concept is defined once, not once per
backend; enabling an umbrella without a backend is a compile error.

| Feature | Requires | Adds |
| --- | --- | --- |
| `uuid1` | — | `uuid` 1.x |
| `time` | one of the three below | *(shapes only)* |
| `time-chrono04` | `time` | `chrono` 0.4.x. Deprecated: chrono is unmaintained (RUSTSEC-2026-0543); use `time-jiff1` |
| `time-jiff02` | `time` | `jiff` 0.2.x |
| `time-jiff1` | `time` | `jiff` 1.x, whose `ZonedDateTime` is 0.2's `Zoned` renamed and takes its schema |
| `decimal` | one of the two below | *(shapes only)* |
| `decimal-rust1` | `decimal` | `rust_decimal` 1.x |
| `decimal-big04` | `decimal` | `bigdecimal` 0.4.x |

A backend's feature names the crate's major version, because Kynos implements
its traits on that crate's types and a type from another major is a different
type. The crate's next major arrives as a new feature beside the old one, so
both can be on while an application moves; the old one goes in a later breaking
release. See [`architecture.md`](architecture.md#what-an-upstream-fix-may-change).

Each type these features describe, and its schema, is the table under
[Behind a feature flag](https://docs.rs/kynos/latest/kynos/schema/index.html#behind-a-feature-flag)
in the `kynos::schema` rustdoc.

### Why the offset-less types are not `date-time`

RFC 3339's `date-time` and `full-time` both **require** a UTC offset, and
`chrono::NaiveDateTime` and `jiff::civil::DateTime` carry none. The registry's
`date-time-local` and `time-local` exist for exactly this case: "RFC 3339
date-time without the timezone component".

Claiming `date-time` for them would break both halves of the exchange, and the
request half is the serious one. `chrono::NaiveDateTime`'s `Deserialize` parses
through `FromStr`, which **rejects** a trailing `Z` or a numeric offset. A
description claiming `date-time` invites a consumer to send
`2026-03-15T14:00:00Z`, which the service then answers 400 for — a documented
input that cannot work.

Kynos cannot inject an offset on the type's behalf. `Schema` describes; it does
not serialize, and owning the serde implementation for a foreign type is not
available. Nor is `#[serde(with = ...)]` an answer: the derive rejects it,
because it decouples the wire form from the Rust type and so from the schema.

An offset-less type is not a deficient instant. It models civil time — an opening
hour, a birthday — which genuinely has no offset. The type that models an instant
is `DateTime<Utc>` or `jiff::Timestamp`, and those need none of this.

### `jiff::Zoned` and the one unregistered format

jiff 1 calls the type `ZonedDateTime`; it writes the same text and takes the
same schema.

`Zoned` serializes as RFC 9557 — `2024-06-19T15:22:00-04:00[America/New_York]`.
The bracketed IANA annotation makes the string a superset of RFC 3339 and
therefore not a valid `date-time`. The registry has no RFC 9557 entry.

It is emitted as `format: date-time-zoned` with a `pattern` constraining the
shape. The format name is ours until it is registered, which is a request worth
filing; until then a consumer that does not know it falls back to a constrained
string, which is correct rather than merely tolerable.

### Decimals are strings

Both backends serialize a decimal as a JSON **string** by default, and the schema
follows. This is not incidental: a JSON number round-trips through an `f64` in
most consumers, losing exactly the precision a decimal exists to keep. The
registry allows `decimal` on `string` or `number`; Kynos emits the string.

`rust_decimal`'s `serde-float` feature flips serialization to a number, and Cargo
feature unification means any crate in the graph enabling it flips it for
everyone — at which point the emitted `type: string` is wrong and nothing in the
type system notices. A unit test asserts the serialized form is a JSON string, so
that unification fails the build rather than silently invalidating descriptions.

`decimal128` means IEEE 754-2008 decimal128, which neither backend is. It is
reserved for a backend that implements it and is emitted by nothing today.

## Parameter values

A path variable, query parameter, header or cookie carries one value. The
parameter derives read a field with `FromStr`, write it with `Display` and
describe it by its `Schema`, so each field's type, or an `Option`'s inner type,
must implement `ParamValue`: the promise that the three agree on one value. An
object or an array would be spread over several by the location's `style`, and
one `FromStr` never reads that.

A query list is the one exception, spelled by the field rather than the value:
a `QueryParams` field typed `Vec<T>`, `T` a `ParamValue`, is one parameter of
many items, described as an array of `T` with `style: form`.

| Field | Wire form | `explode` |
| --- | --- | --- |
| `diet: Vec<Diet>` | `diet=vegan&diet=gluten-free` | `true` |
| `#[param(explode = false)] cuisine: Vec<Cuisine>` | `cuisine=thai,korean` | `false` |

- **No pair is the empty list.** RFC 6570 treats an empty list as undefined
  and writes nothing for it, so absence and emptiness are one state on the
  wire, and `Option<Vec<T>>` is refused: its `Some(vec![])` is a state no query
  string carries. A list is `required: false` unless its field says
  `#[schema(min_items = n)]` with `n` at least 1, which makes it
  `required: true` and refuses its absence as too few items.
- **A comma-delimited list is split before it is percent-decoded**, so an item
  holding a comma travels as `%2C` and round-trips; the encoder escapes it.
  `cuisine=` is one empty item, as RFC 6570 reads it.
- **A refused item is named by its index**: `item 1: ...` for an item that does
  not parse, and the JSON Pointer `/1` for one breaking its type's bounds.
- **A field that is one value is one pair.** A declared scalar named twice is
  refused, and so is a delimited list, rather than either value being kept.
  `explode` on a scalar field or a path parameter is refused at compile time,
  since OpenAPI gives it no effect there.

A query parameter may carry a default, written where the field is declared so
the decoder, the description and the handler share one value:

```rust,ignore
#[derive(QueryParams)]
struct Page {
    #[param(default = DEFAULT_LIMIT)]
    #[schema(minimum = 1, maximum = 200)]
    limit: u32,
}
```

- **An absent parameter binds the default**, and the field is the plain type:
  `limit: u32`, never `Option<u32>`, so a handler has no `unwrap_or` left to
  write. An `Option` beside `default` is refused, since it would never be
  `None`.
- **The description states it**: the parameter is `required: false`, and its
  schema's `default` is what the value's `Display` writes, typed as the schema
  types it (a number, a boolean, else a string).
- **A literal or a path**, such as `50`, `"en"`, `DEFAULT_LIMIT` or
  `Order::Asc`. A number, `bool` or `char` literal is typed by the field; a
  string literal or a path converts through the field type's `From`, so a
  `const` the handlers share may be narrower than the field.
- **A default breaking its bounds** is a `RouterError::ParameterDefault`
  violation located at each operation taking the group, so the router refuses
  to build rather than state a value the API refuses. It is checked when the
  router is built, not at compile time, because a bound or a default may be a
  `const` the derive cannot evaluate.
- **A list takes none.** No pair is the empty list, so a default would leave no
  query string able to send it; nor does a path parameter, which is always
  captured.

A query group shared by several operations, such as paging, is declared once
and flattened into each group that takes it:

```rust,ignore
#[derive(QueryParams)]
struct ListEntries {
    #[param(flatten)]
    page: Page,
    status: Option<EntryStatus>,
}
```

- **The flattened group does its own work.** It decodes from the same query
  string with its own defaults, bounds, repeated-pair refusal and rejection
  problem, describes its parameters in its field's place, and encodes its own
  pairs. A group may flatten one that flattens another.
- **`flatten` stands alone** on its field: a `rename`, `default`, `explode`,
  `#[schema(...)]` bound or `Option` there is refused, since the group's own
  fields say each of those.
- **A repeated name is a build error.** A name the flattened group shares with
  its parent, or with another flattened group, is a
  `RouterError::DuplicateQueryParameter` violation at each operation taking
  the parent. It is not caught at compile time because only the flattened
  group's own `parameters` knows its names, which keeps a hand-written group
  flattenable.

A group that also derives `Schema` and serde's `Deserialize`, so a
`QueryString<T>` reads it as a `Query<T>` does, says both keys to serde too, and
the `Schema` derive refuses either one serde is not told (rule 52):

```rust,ignore
#[derive(QueryParams, Schema, Deserialize)]
struct Page {
    #[param(default = DEFAULT_LIMIT)]
    #[serde(default = "default_limit")]
    limit: u32,
}

#[derive(QueryParams, Schema, Deserialize)]
struct ListEntries {
    #[param(flatten)]
    #[serde(flatten)]
    page: Page,
}
```

Without serde's keys, `QueryString<T>` would require `limit` and read `page` as
one nested member. Only the presence of serde's default is checked: it names a
function, which the derive cannot evaluate, so returning the same value as the
`#[param(default)]` is the application's to keep. The refusal turns on the group
implementing `DeserializeOwned`, which the derive cannot see, so the type checker
raises it: a group deriving `Schema` and no serde, which no `QueryString<T>`
reads, needs neither key, and a generic group is not checked. The keys checked
are the ones `#[derive(Deserialize)]` reads, so a group with a hand-written
`Deserialize` is refused with no key it could spell: derive `Deserialize`, or
drop `Schema`. One that also derives `Serialize` can spell them and so passes,
and its hand-written `Deserialize` must then honour them, unchecked.

| Implements `ParamValue` | Feature |
| --- | --- |
| `bool`, `char`, `String`, `i8`–`i64`, `u8`–`u64`, `f32`, `f64` | — |
| `NonZeroI8`–`NonZeroI64`, `NonZeroU8`–`NonZeroU64` | — |
| `Ipv4Addr`, `Ipv6Addr`, `IpAddr` | — |
| `uuid::Uuid` | `uuid1` |
| `chrono::NaiveDate`, `chrono::NaiveTime` | `time-chrono04` |
| every `jiff` type above | `time-jiff02`, `time-jiff1` |
| `rust_decimal::Decimal` | `decimal-rust1` |

Left out because `Display` writes something other than the format the schema
names: chrono's `NaiveDateTime` and `DateTime` put a space where RFC 3339 has a
`T`, and `DateTime<Utc>` appends ` UTC`; `BigDecimal` switches to an exponent,
`1E-19`, for a value far below one. A jiff type, or a newtype whose `Display`
writes RFC 3339, carries a date-time; `rust_decimal`, or a newtype whose
`Display` writes fixed-point digits, carries a decimal.

Some are kept in despite writing text the schema does not admit for some
values, which `FromStr` reads back — non-finite floats, out-of-range dates and
ISO 8601 durations; the
[`ParamValue`](https://docs.rs/kynos/latest/kynos/schema/trait.ParamValue.html)
rustdoc lists each. The dates and durations write what serde writes for a body,
so a parameter of one claims nothing its body's description does not; the
exclusions above are values the format can express that `Display` writes
otherwise. A newtype whose
`FromStr` refuses those values is the remedy.

Your own newtype or enum opts in with `impl ParamValue for UserId {}` once its
schema describes the one value its `Display` writes, or with
`#[derive(ParamValue)]`, which reads and writes a newtype through its field
and a field-less enum by its variant names. A type described with
`#[schema(string)]`, the string its own `FromStr` and `Display` carry, keeps
both under the derive, which adds the promise alone. A structured query, such
as a search filter, is a whole `QueryString` under `openapi32` instead.

Where such a type implements serde, each example it lists must also round-trip
serde as that string, even if the router only ever reads it as a parameter.
The check runs where the type's schema is described, which knows nothing of
where the type is used, and the one component it emits is the schema every
use names, a JSON body included. So there is no opt-out: serde that serves
another purpose, such as a storage form, moves to a separate type. Otherwise
carry serde through the text, with `#[serde(into = "String", try_from =
"String")]` or by hand through `collect_str` and `FromStr`.

The derived enum is also a `UnitEnum`, so a database column or a log field
reads the same names without restating them: `status.as_str()` is the
`&'static str` `Display` writes, and `Status::VARIANTS` lists every variant.
They sit on a trait rather than on the type, so an `as_str` the enum already
declares keeps compiling. The trait is not in the prelude, so it changes no
method call until you `use kynos::schema::UnitEnum`. Once imported, its
`as_str(&self)` beats an inherent by-value `as_str(self)` called through a
reference, and `T::VARIANTS` is ambiguous beside strum's `VariantNames`; call
it by path, `UnitEnum::as_str(&status)`, where a type has either. `as_str` is
not `const`.

## Binary content

Binary is fully in scope. What Kynos never emits is the OAS 3.0 spelling: "the
`format` keyword has no effect on the content-encoding of the schema in OAS 3.1.
Instead, JSON Schema's `contentEncoding` and `contentMediaType` keywords are
used."

`Binary<M>` emits one of three shapes, and which one applies is decided by
where the bytes sit rather than by the type.

| Case | Emitted |
| --- | --- |
| A raw binary message body | **no `type` at all** — raw binary is outside `type` |
| A raw binary body whose media type is already the Media Type Object key | the empty schema; `contentMediaType` would be redundant |
| Binary embedded in a text format — a JSON field, a form value | `type: string` with `contentEncoding: base64`, or `base64url` in a query string or `application/x-www-form-urlencoded` body, which avoids re-encoding |

Two further rules bind:

- `contentMediaType` **shall be ignored** where it contradicts a relevant Media
  Type or Encoding Object, so it is never emitted contradicting one.
- `maxLength` may bound a streaming payload — counted in octets for unencoded
  binary, in characters for encoded. This is where a body-size limit becomes
  visible in a schema.

`contentEncoding` is unrelated to HTTP's `Content-Encoding`, which is about
compression and is applied after all of this.

A `String` field that already carries encoded bytes, such as a file uploaded
as base64 inside a JSON body, says so on the field:

```rust,ignore
const MAX_TORRENT_FILE_BYTES: usize = 1_048_576;

#[derive(Schema, Deserialize)]
struct AddTorrent {
    #[schema(
        content_encoding = "base64",
        content_media_type = "application/x-bittorrent",
        max_length = MAX_TORRENT_FILE_BYTES.div_ceil(3) * 4
    )]
    metainfo: String,
}
```

Both keys are field annotations rather than type claims, since the same
`String` holds whatever its field says it does; they are accepted where the
field reaches `Textual`, as a length bound is, and refused elsewhere. The
`Schema` derive holds an encoding to those JSON Schema points to — `base16`,
`base32`, `base32hex`, `base64`, `base64url` and `quoted-printable` — and a
media type to RFC 9110's `media-type`, parameters included; the parameter
derives run none of its key grammar, so there either is emitted as written.
Neither is checked against the
value: draft 2020-12 makes both annotations, so a validator admits a string
that does not decode, and so does the derive's check. Decoding is the
handler's, and `max_length` beside them still bounds the encoded text.

## Merge patches

RFC 7396 reads a member three ways: left out leaves the target alone, `null`
removes it, and a value replaces it. `Option<T>` holds two of the three, so a
member a patch may clear is a
[`Nullable<T>`](../crates/kynos/src/schema/mod.rs): `Absent`, `Null` or
`Value(T)`. Its schema is `Option<T>`'s, `T` widened to admit `null`, which is
the same in `openapi31` and `openapi32`: both emit JSON Schema 2020-12's type
union, never 3.0's `nullable: true`. A `#[schema(...)]` bound applies to the
value alone.

The field still carries `#[serde(default)]`, and the `Schema` derive refuses
one that does not (rule 51). serde hands a missing member to its type through
the same `deserialize_option` call a present `null` makes, so no `Deserialize`
can tell the two apart: without the default a patch leaving the member out
would clear it. The default fills it with `Absent`, and keeps it out of
`required` as any defaulted field is.

`Nullable` has no `Serialize`: `Absent` has nothing to write, and a response
states every member it carries.

## Deliberately unmapped, and the remedy

A type that cannot produce a *constraining* schema has no implementation. There
is no degradation to `{}` behind your back — see
[`Unchecked`](../crates/kynos/src/schema/unchecked.rs) for saying so on purpose.
Each refused type, why, and what to use instead is the table under
[Types deliberately left without an implementation](https://docs.rs/kynos/latest/kynos/schema/index.html#types-deliberately-left-without-an-implementation)
in the `kynos::schema` rustdoc.

Each row has a `compile_fail` case under
[`tests/ui/schema/`](../crates/kynos/tests/ui/schema/) and a passing sibling that
differs in exactly the property under test; the count is asserted, so a row added
without a case fails the build.

## `Schema` is not a serde bound

`Schema` names no serde trait, and it should not. The two answer different
questions and are bounded separately at every use site:

| Half | Bound | Why |
| --- | --- | --- |
| what goes on the wire | `Serialize` / `DeserializeOwned` | `Json<T>: FromRequest`, `Json<T>: IntoResponse` |
| what the document claims | `Schema` | `Json<T>: Describe`, `Json<T>: Responses` |

`#[derive(Schema, Serialize, Deserialize)]` is therefore three answers to three
questions, not one repeated three times. It is common because most described
types are JSON bodies that genuinely round-trip both ways — not because the
derives are redundant.

Coupling them would be a real narrowing, and the examples already show what it
would break:

- `protobuf.rs` derives `prost::Message`, `ProtobufMessage` and `Schema` with no serde at all. A
  described type is not always a serde type.
- `payloads.rs` derives `Schema` and `MultipartForm` for a multipart body, and
  no serde derive: a multipart payload is decoded part by part rather than
  through a `Deserializer`, so what carries it is `FromPart`/`IntoPart`. Both
  derives still read serde's attributes (rule 49), so one `#[serde(default)]`
  says the same thing to the description and to the decoder.
- A response-only type would be forced to implement `Deserialize`, and a
  request-only type `Serialize`, each to satisfy a direction it never travels.

There is also a versioning cost: a serde supertrait would put a specific serde
major version in a framework trait bound, so a program could not describe a type
whose serde differed from the framework's.

The two are conjoined at exactly one place —
[`Representation`](../crates/kynos/src/response/negotiate/representation.rs),
where a negotiated alternative must both serialize and describe itself — and
even there the conjunction is written at the impl site rather than pushed into
the trait.

## Unions

A Rust enum is described as `oneOf`. Which shape the branches take follows
serde's tagging, because the description has to match what serde actually reads
and writes:

| serde | Emitted |
| --- | --- |
| every variant is a unit | `type: string` with an `enum` of the names, unless one is deprecated — see [Deprecation](#deprecation) |
| externally tagged, the default | `oneOf`; a unit variant is its own name as a `const` string, and anything else a one-property object keyed by the variant name and closed with `additionalProperties: false`, since serde reads it as exactly one entry. A variant's `alias` widens each name it carries — see [Aliases](#on-a-variant) |
| `#[serde(tag = "...")]` | `oneOf` of objects each carrying the tag as a `const` property beside the variant's own, plus a `discriminator`. A newtype variant has no properties to sit beside, so it becomes an `allOf` of a tag-only object and its payload — which must implement `Flatten`, for the reason a [flattened](#flattening) field's type must. A map payload has no route through `#[schema(open)]`, since serde refuses `flatten` on a newtype variant: write a struct variant holding the map as a flattened open field, which serializes the same way |
| `#[serde(tag = "...", content = "...")]` | the same, with the payload under the content property, which a unit variant omits |
| `#[serde(untagged)]` | **refused**, on the enum and on any variant serde reads or writes: an untagged variant goes on the wire as its bare payload, so a branch keyed by its name describes a value serde never writes. On a variant serde skips both ways it is in no schema, and is accepted |
| a `#[serde(other)]` variant serde reads | **refused**: it accepts every tag the enum does not name, and only 3.2's `defaultMapping`, which the derive does not emit, could say so. On a variant serde skips both ways it catches nothing, and is accepted |
| `#[serde(field_identifier)]` whose last variant is a newtype or carries `#[serde(other)]` | **refused**: serde reads every identifier the enum does not name as that variant, which no closed `oneOf` or `enum` states. Its identifier visitor reads no `skip`, so a skipped one is refused too |
| `#[serde(field_identifier)]` or `#[serde(variant_identifier)]` | every variant is described, whatever it skips: the identifier visitor reads every declared variant, and serde refuses to write the enum, so a skip leaves out no name serde accepts and `skip_deserializing` alone is not refused |

`discriminator` is emitted exactly when a tag is present, because that is when
there is a property every branch carries for a consumer to switch on.

### A tagged struct

serde writes a named struct's `#[serde(tag = "...")]` before its fields, as the
struct's serde name: its container `rename`, the serialize side where the rename
is split, otherwise its identifier. `rename_all` reaches only the fields. The
schema names the tag as one more required property whose `const` is that name,
the shape an internally tagged branch has, with no `discriminator`, since a
struct has no branches to tell apart.

serde never reads the tag back: an open struct ignores the key, so serde also
reads a document without it. The schema is deliberately narrower than that
read. It is true of every document serde writes, and a client following it
always sends the tag.

A `transparent` struct writes no tag and stays its field's schema, and serde
refuses the tag on a tuple or unit struct itself. Two shapes have no true
schema, and the derive refuses each:

- `deny_unknown_fields` beside the tag. serde refuses on read the tag it
  writes, so the closed struct refuses every document it writes.
- A named field serde writes or reads under the tag's own name, as its wire
  name or an `alias`. serde writes the key twice and reads the tag's value back
  as the field; it checks this for an enum's variants and not for a struct's.
  A field serde skips in the colliding direction is no conflict. A flattened
  field's own name is never written, so it is exempt, but the keys its type
  writes are not checked: the derive cannot see them at expansion time, the
  limit serde's own check of an enum's internal tag has too. A flattened type
  writing a key named as the tag gets a schema serde's document does not meet.

### The tag as a type

The derive also implements `schema::SerdeTagged` for every type whose schema
names a tag: an internally or adjacently tagged enum, and a tagged struct. It
carries what the schema's tag property holds, as constants — `TAG`, the member,
and `VARIANTS`, each value serde writes — and `variant(&self)`, the value one
value is written with, read by a `match` rather than by serializing it.

It exists so a bound can say "this type is tagged". A tag is otherwise
invisible to the type system, and serde writes a struct whose first field is
a string exactly as it writes a tag, so reading it from the wire cannot tell
the two apart. An externally tagged enum names its variant as a key rather
than a tag, so it has no `SerdeTagged`. A variant serde skips when serializing
is left out of `VARIANTS`, since no document carries it. The name carries
`Serde` because `middleware::cache::Tagged` is the unrelated `ETag` marker.

Under `openapi32`, `Event::tagged` is bounded on it, and the `TaggedEvent` it
makes has no name of its own to set. A stream of them is the one event stream
whose every name is known, so its `itemSchema` describes `event` as a required
`enum` of `VARIANTS`; a stream of `Event`s, which name themselves or not at
all, keeps a bare optional `string`.

### Why untagged is refused

`oneOf` without a discriminator is not a decoding rule. It says a payload
matches one of these shapes; it does not say *which*, and serde's answer —
first branch that deserializes, in declaration order — is not expressible in
JSON Schema. A generator reading it has to guess, and two generators may guess
differently while both honouring the description. That is a worse failure than
refusing, because it is silent.

So the refusal stands, and it is a claim about what is describable rather than
an unimplemented case.

### What to write instead

Add a tag. `#[serde(tag = "kind")]` costs one property on the wire and buys a
`discriminator`, which is the construct that makes the choice determinable
rather than guessable.

Where the payload genuinely is arbitrary — a proxy passthrough, a third party's
webhook envelope — that is what
[`Unchecked<T>`](../crates/kynos/src/schema/unchecked.rs) is for: it emits the
permissive schema with an annotation saying the shape is unspecified on
purpose, which is honest where an ambiguous `oneOf` is not.

`#[serde(untagged)]` on anything that is not an enum is serde's to refuse, and
it does. The derive stays quiet there rather than adding a second diagnostic
about enums to a struct.

## Deprecation

`#[deprecated]` — Rust's own attribute, not a Kynos one — becomes
`deprecated: true` wherever a description can carry it: on the type, on a field,
on an enum variant, and on a handler, where it marks the operation.

There is deliberately no `#[schema(deprecated)]` key. A second spelling would
let the two disagree, and the disagreement has a bad direction: a field marked
in the description but not in the compiler is a deprecation the people most able
to act on it are never warned about. Reading the language's attribute keeps one
fact in one place.

The `note` is not read. `#[deprecated(note = "...")]` addresses a Rust caller at
the call site, and `deprecated` in a description is a boolean; forwarding the
note would repeat advice about a Rust API to a consumer that has none.

`deprecated: false` is never emitted. The keyword defaults to false, so writing
it out states nothing and puts a word in every schema in the document.

### The one shape that has to change

An enum whose variants are all units is normally `type: string` with an `enum`
array of the names. That array is *one schema shared by every name*, so it has
nowhere to record that one of them is retired.

Deprecating a unit variant therefore drops the compact shape for the `oneOf` of
`const` branches, which describes exactly the same wire values and gives each
name a schema of its own to mark:

```json
{ "oneOf": [
    { "type": "string", "const": "Web" },
    { "type": "string", "const": "Fax", "deprecated": true }
] }
```

An enum with no deprecated variant is untouched. The alternative was emitting
nothing and leaving the description disagreeing with the type it came from,
which is the failure this codebase treats as worse than a verbose shape: nobody
can see it.

## Flattening

`#[serde(flatten)]` makes a field's members the *parent's* members, so the
parent cannot name them — it composes the field's schema into its own `allOf`
instead. That composition is only correct when the flattened schema names every
member it constrains, and `allOf` is why: `additionalProperties` is defined
against the `properties` and `patternProperties` of **its own** schema object,
and a branch of an `allOf` has neither, so the keyword reaches every member of
the instance including the ones the parent declared itself.

A map is the shape that hits it. It has no fixed member names to put in
`properties`, so its whole description *is* `additionalProperties` — and
flattening one used to emit an object requiring `id: u64` to be a string.

**So a flattened field's type must implement
[`Flatten`](https://docs.rs/kynos/latest/kynos/schema/flatten/trait.Flatten.html).**
The `Schema` derive asserts the bound once per flattened field, in a `const _`
witness spanned at the field's type, so the refusal lands where it was written.
The derive implements the marker for the shapes whose description is an object
naming its members: a struct with named fields, and an enum whose every `oneOf`
branch is such an object. It does not for a container carrying `#[schema(open)]`
or `#[serde(transparent)]`, an externally tagged enum, whose object branches
are [closed](#closed-objects) to all but the variant key, or an internally
tagged enum with a newtype variant, nor for a struct or an internally
tagged struct variant serde writes that holds a named field serde never reads,
whose schema leaves out a member serde writes. Nor does it for a shape that
[`deny_unknown_fields`](#closed-objects) closes, and a closed object also
bounds its flattened fields by the narrower `ClosedFlatten` described there. A
variant serde skips both ways counts toward none of these, and one serde reads
and never writes counts as any other. `Box<T>` and `Arc<T>` carry `T`'s answer
across,
`Problem` implements it so a problem document can carry extension members of
its own type, and the trait is unsealed so a hand-written `Schema` doing the
same can say so. The rule a flattened schema has to meet is that it marks every
member it contributes as evaluated, and constrains none it does not name.
`Problem`'s `additionalProperties: true` meets both from inside the `allOf`: it
reaches the parent's members and permits them. The five members it names it
does constrain, so a parent member may not reuse `type`, `title`, `status`,
`detail` or `instance`. A map's `additionalProperties` refuses the
parent's members, and `Unchecked`'s permissive schema marks none of its own
evaluated, so neither is flattenable.
serde offers nothing to read here: `flatten` never leaves `serde_derive` and
what enforces it is a runtime serializer, so the type-level surface has to be
Kynos's own.

### `#[schema(open)]`, when the object really is open

A flattened map is a real shape, and refusing it outright would remove it with
no way back. `#[schema(open)]` on the flattened field is the declaration that
the object admits members nothing names. It swaps the `Flatten` bound for
[`OpenMap`](https://docs.rs/kynos/latest/kynos/schema/flatten/trait.OpenMap.html)
and changes what is emitted: the flattened schema's `additionalProperties` is
hoisted onto the parent as `unevaluatedProperties`.

The hoist needs the map's own schema object in hand, which is what `OpenMap`
asks for. `HashMap` and `BTreeMap` implement it, as does a `Box` or `Arc` of
one. A named type — a newtype over a map, or a struct with an open field of its
own — resolves to a `$ref`: there is nothing to hoist, and the
`additionalProperties` of the schema it refers to would reach the parent's
properties from inside the `allOf`. So it is a compile error at the field.

```rust,ignore
#[derive(Schema, Serialize)]
struct Thing {
    id: u64,
    #[serde(flatten)]
    #[schema(open)]
    extra: BTreeMap<String, String>,
}
```

```json
{ "type": "object",
  "properties": { "id": { "type": "integer", "format": "uint64", "minimum": 0 } },
  "required": ["id"],
  "allOf": [{ "type": "object" }],
  "unevaluatedProperties": { "type": "string" } }
```

`unevaluatedProperties` rather than `additionalProperties` because it is the one
keyword that sees `properties` annotations *across* an `allOf`. Hoisting to
`additionalProperties` would be correct for a lone flattened map and wrong the
moment a second flattened field contributed properties through a `$ref`.

The attribute may appear once per object — there is one
`unevaluatedProperties` to supply — and only on a flattened field, since an
ordinary field is a single property whose own schema already states what it
admits. Both are compile errors.

`Unchecked` over a map — a `serde_json::Map`, or a type that implements `OpenMap`
itself — implements `OpenMap` too, and is the route for arbitrary JSON beside an
object's own members. Its schema is written in place with no
`additionalProperties`, so the hoist moves nothing and the object stays open.
A payload that is not a map, such as `Unchecked<u64>`, is refused: serde
flattens only structs and maps, and a struct is flattened as itself.
It does not implement `Flatten`: the permissive schema names none of the
members it contributes, so beside an open map they stay unevaluated and the
map's `unevaluatedProperties` refuses what serde writes.

Hoisting nothing is also why a named field serde writes and never reads,
`skip_deserializing` alone, may sit beside an open `Unchecked` and not beside
an open map of typed values. The schema leaves that field out, and only a
hoisted `unevaluatedProperties` that constrains something would refuse it. The
derive bounds an open field beside such a field by
[`AdmitsAny`](https://docs.rs/kynos/latest/kynos/schema/flatten/trait.AdmitsAny.html),
because whether the field's type hoists a constraint is visible to the
compiler and not to the derive. `Unchecked` implements it, and so does a
`HashMap` or `BTreeMap` whose values are `Unchecked`: its hoisted value schema
is the permissive one and refuses nothing. A map whose values are typed does
not, and neither does a named type, which is not an open map at all.

One thing is lost deliberately: a map whose key type constrains
`propertyNames` contributes no key constraint through an open flatten. Inside
the `allOf` branch `propertyNames` names the parent's own properties too, which
is the defect above in its other form, and `patternProperties` — which could
express it — is not emitted. The key constraint is dropped rather than moved, so
the description stays weaker than the type instead of contradicting it. The
`allOf` keeps what is left of the map's schema, `{ "type": "object" }`, which
asserts nothing the parent does not.

A flattened `Problem`, or any flattened type that carries one, beside an open
map leaves the map's values unchecked. `Problem`'s `additionalProperties: true`
reaches through the `$ref` of a derived type that flattens it and marks every
member evaluated, the map's included, so the hoisted `unevaluatedProperties`
has nothing left to constrain. The description admits more than the type
writes and never refuses what it writes. Refusing the pair would take a second
marker, one every derived type would carry and `Problem` would not, since the
derive sees a field's syntax rather than which type it holds. In an object
[`deny_unknown_fields`](#closed-objects) closes, the same keyword would leave
the closing `unevaluatedProperties: false` nothing to refuse, and there such a
marker exists: `Problem` does not implement `ClosedFlatten`, and neither does a
derived type that flattens it, so that object is refused.

## Closed objects

serde refuses a key that names no field it reads when the type carries
`#[serde(deny_unknown_fields)]`, so the derive closes each object that rule
reaches. That covers a struct, each struct variant's fields under every tagging,
and an adjacently tagged branch. An internally tagged unit or newtype variant
stays open, because serde ignores the keys beside its tag or hands them to the
payload.

An externally tagged branch that is an object is closed with or without the
attribute, because serde reads it as exactly one entry named after the variant
and refuses anything beside it. So an externally tagged enum never implements
`Flatten`, even though serde can flatten one by taking the entry named after a
variant: the enum has one schema, and that closed branch inside an outer
object's `allOf` would refuse the members the object declared itself. Tag the
enum, internally or adjacently, to flatten it.

An object that composes nothing is closed with `additionalProperties: false`,
which every consumer reads. An object that composes a flattened struct through
an `allOf` is closed with `unevaluatedProperties: false`. That keyword sees the
struct's `properties` across the `allOf` and its `$ref`, whereas
`additionalProperties` would refuse them. A closed shape does not implement
`Flatten`, for the reason an open container does not: its closing keyword would
sit inside the outer object's `allOf` and refuse the members that object
declared itself. serde's documentation lists the attribute as unsupported with
`flatten` for the same reason.

A flattened field of a closed object is held to a narrower bound than
`Flatten`. serde buffers the object's entries, hands each flattened field all
of them, and then refuses the first entry no field took, and only a type serde
reads through `deserialize_struct` takes one. An internally tagged enum reads
through `deserialize_any`, and a struct holding a flattened field serde reads
through `deserialize_map`; both borrow the entries and leave every one behind,
so serde refuses each document the type writes while the closed schema
accepts it. The derive therefore bounds each flattened field of a closed object
by
[`ClosedFlatten`](https://docs.rs/kynos/latest/kynos/schema/flatten/trait.ClosedFlatten.html),
which it implements beside `Flatten` for two shapes. One is a struct with no
flattened field serde reads, by serde's own test, so one it skips both ways
does not count and a flattened `PhantomData` does, and with no container
`#[serde(tag = "...")]`, which serde writes beside the fields and never takes
(see [A tagged struct](#a-tagged-struct) for the struct's own schema). The
other is an adjacently tagged enum, whose tag
and content keys serde names. An externally tagged enum, which serde would read
by its variant key, is not `Flatten` at all, so a closed object flattening one
reports both refusals, and the `ClosedFlatten` one says only that the type is
not known to be read by name. `Box<T>` and `Arc<T>` carry the
answer across, `Problem`, which serde never reads, does not implement it, and a
hand-written `Flatten` has to implement it too to be flattened into a closed
object. The field stays bounded by `Flatten` as well, so a type that is not
flattenable at all is refused with that reason too. An internally tagged
newtype variant's payload is bounded by `Flatten` alone, since its tag-only
object is never closed.

A closed object has no true schema in three cases, so the derive refuses each
one:

- A flattened `#[schema(open)]` map. serde refuses every unknown key before the
  map sees it, so it reads the map empty and writes members it would refuse.
- A named field serde writes and never reads, `skip_deserializing` alone. It is
  left out of the schema, and the closed object refuses what serde writes of it.
- A struct's own `#[serde(tag = "...")]`, unless the struct is `transparent`.
  serde writes the tag and refuses it on read ([A tagged struct](#a-tagged-struct)).

An `alias` is not among them, because the object names every alias
([Aliases](#aliases)).

## Aliases

serde reads a named field under its wire name or under any
`#[serde(alias = "...")]` it carries, and refuses a document naming two of them
as a duplicate field. So each name is a property under the field's schema, and
one `allOf` entry per aliased field bounds how many of its names appear:

- A required field is present under exactly one name: a `oneOf` of one
  `required` per name. It is not listed in the object's own `required`.
- An optional field is present under at most one: a `not` over a `required`
  naming both of each pair of names, inside an `anyOf` when there are several
  pairs.

An alias is the literal name serde reads, since `rename_all` does not reach it,
and one repeating a name already read adds nothing. A flattened struct's aliases
reach the object it is flattened into through its `$ref`, as its other
properties do. The `allOf` makes a closed object's closing keyword
`unevaluatedProperties`, which sees the object's own `properties` as
`additionalProperties` would.

A Parameter Object cannot express the `allOf` bounds above, so
`#[derive(QueryParams)]` refuses an aliased field at compile time, as do the
other parameter derives.

### On a variant

serde reads a variant under its wire name or any `alias` it carries, wherever
the name travels, read literally as a field's is. So every shape naming a
variant names each of them:

- The compact `enum` of an all-unit enum lists every name, each once.
- A tag property, internal or adjacent, and an externally tagged unit variant
  are an `enum` of the names in place of a `const`.
- An externally tagged object branch holds the payload under each name, bounded
  to exactly one by an `allOf` entry of a `oneOf` over `required`, as a required
  aliased field is, and so closed by `unevaluatedProperties`. It stays one
  branch, so the variant's prose and `#[deprecated]` stay in one place.

serde reads a name two variants claim as the first of them in declaration
order, and does not refuse the collision. So a name is described under the
first variant claiming it alone, never in two branches a `oneOf` would then
both match. Where the name is only a later variant's `alias`, that alias is
unreachable and dropped. Where it is a later variant's own name, serde writes
that variant under a name it reads back as the earlier one, and no schema is
true both ways: the enum is refused. A `#[serde(field_identifier)]` or
`#[serde(variant_identifier)]` enum is never written, so there the name is
described once, under the first variant, and the enum is accepted.

The `discriminator` maps no value, alias or not. Every branch is inline, which
implicit mapping does not consider and no `mapping` entry can name without
knowing where the schema lands in the document, so the tag property's `enum`
in each branch is what a consumer switches on.

## Naming an instantiation

A generic type's instantiation takes the name rule 46 mangles, `Page_User`. An
API whose clients already generate types from other names keeps them by naming
the instantiation:

```rust
kynos::name_instantiation! {
    /// One page of torrents, ordered by infohash.
    pub TorrentPage = Page<TorrentSummary>;
}

Router::new().name_instantiation::<TorrentPage>()
```

The alias is an ordinary type alias, so the code filling a `Page<T>` is shared
by every instantiation. Why an alias and a router call rather than a
transparent newtype or a name template:

- A `#[serde(transparent)]` newtype keeps its own name, but its member is
  resolved by reference: the document gains `TorrentPage: {$ref:
  Page_TorrentSummary}` and the mangled component too.
- A template on the generic type, `#[schema(name = "{T}Page")]`, can only
  produce names of one shape, and an existing API's names are rarely that.
- The registration is a trait implementation the router reads, rather than a
  global table filled before `main`, which would need a linker-section
  dependency and still could not reach a type the program never names. A
  generic implementation cannot consult a per-instantiation one without
  specialization, so the derive cannot see the name; the registry replaces it.

The replacement is keyed by the mangled name, so `Box<TorrentPage>` is renamed
too, while a name mangled *from* it, `Wrapper_Page_TorrentSummary`, is not: the
derive mangles without a registry. The implementation is a foreign trait on the
instantiation, so the orphan rule requires the generic type to be declared in
the crate naming it.

## The order components are emitted in

A description is emitted in **insertion order**, and insertion order is fixed by
the shape of the API rather than by anything that varies between runs. Nothing
sorts: [`Map<V>`](../crates/kynos-openapi/src/lib.rs) is an `IndexMap`
throughout the model, so what goes in first comes out first.

For `components/schemas` the order is **depth-first, post-order over the router
build**: a component is registered after the descent into its own fields
finishes, so everything a type refers to is emitted before the type that refers
to it. `Registry::resolve`
([`schema/registry.rs`](../crates/kynos/src/schema/registry.rs)) is where that
falls out — it reserves the name, descends, and only then registers. A type that
refers to itself resolves through the reserved name to a `$ref`, which is what
terminates the descent rather than looping.

Everything else follows the same rule one level up: `paths` in mount order,
`tags` in declaration order, an operation's `responses` in the order the handler
and the interceptors covering it declared them.

`components/responses` is the exception, because its names are minted rather
than declared, and a name has to survive remounting. A response two or more
operations declare under one status key with the same compact JSON, every
object's keys sorted, and its own media types, headers and links in the same
order, is
written there once
([`router/hoist.rs`](../crates/kynos/src/router/hoist.rs)), named for what it
carries: the one problem type it publishes other than `about:blank`, in
`PascalCase` from the type URI's last segment, then the schema component its
first declared media type names (directly, as an `allOf`'s first `$ref`, or as every
`oneOf` branch's), then the key: `OutOfStockProblemStatus409`,
`ProblemStatus500`, `ReadingStatus200`, `Status204`, `Default`. Content, not a
Rust type, because the type is gone by the time two operations' responses are
compared; not a reason phrase, which the `http` crate is free to reword; and
never a position, so adding a response or an operation renames nothing already
shared unless it derives the very same name. When it does, every response
deriving that name, like one whose name an application's component or `$ref`
already holds, takes `_` and eight hex digits of the 64-bit FNV-1a hash of its
compact JSON with every object's keys sorted, followed by its media types,
headers and links in declared order where that is not their sorted order,
`ProblemStatus500_1f0c9a2e`: a
fixed algorithm rather than the standard library's hasher, and sorted keys
rather than whatever order `serde_json/preserve_order` leaves a nested example
or extension in, so the suffix is the same in every build, and the colliding
responses are told apart by what they say rather than by the order they sort
in. Where the suffixed name is taken too, the response stays inline. Shared
responses are emitted in name order, after the application's own, so neither
the names nor their order depend on the order operations were mounted in.
Sameness is that same text, not equality: two responses differing in a
description, a header, a link, or the order of their own media types, headers
or links are not one response, and a `$ref` carries no siblings, so sharing
changes nothing an operation says. Media type order is meaning, since
negotiation sends the first one offered, and the response's own maps keep
their declared order in every build. Two differing only in the key order of
a nested free-form object (an example, a default, a `const`, an extension)
are one response in every build, the component written as the first in
document order declares it: keeping that order would key on the build, since
`serde_json/preserve_order` decides it, and neither OpenAPI version gives it a
meaning. Headers inside a
shared response are shared with it; a header is not hoisted on its own into
`components/headers`, since a `$ref` to one is no shorter than most headers it
would stand for.

**This is a guarantee, not an accident of the current implementation.** A
description that changes between two builds of the same code cannot be diffed in
review or pinned by a client generator, and a conformance-fixture corpus is only worth committing if regenerating it produces
the same file. The registry, the router and the validator each keep a `HashMap`;
each is indexed and none is iterated, and
[`tests/determinism.rs`](../crates/kynos/tests/determinism.rs) is what holds
that line — it emits one fixture description in three separate processes and
compares the bytes. A second *process* rather than a second call is the point:
each process re-runs the whole build — router, registry, validation — under a
fresh hash seed, so every collection upstream of the model is rebuilt and
re-walked. A second call would reuse the same maps and agree with itself.

## Enforcing field constraints

A `#[schema(...)]` bound is emitted as its keyword and generated as a check:
`#[derive(Schema)]` implements `Schema::check_constraints`, and every input
that decodes a `Schema` type runs it on the value it decoded. A broken bound
is refused with `errors` naming each member by JSON Pointer — the member's
position on the wire, under the name serde reads it by — keeping the first
failure at each.

| Input | Refusal | Pointer into |
| --- | --- | --- |
| `Json<T>`, `Form<T>` | 422 | the body |
| `Protobuf<T>` | 422 | the message, a member under its schema property's name |
| `MultipartForm<T>` | 422 | the form, a part under its field's name |
| `JsonLines<Records<T>>`, `JsonSeq<Records<T>>` | 422 per record, reading on | the record, under `/{index}` |
| `QueryString<T, Json>` | 400, `QueryRejection::Schema` | the decoded query string |
| `Query<T>`, `T` deriving `QueryParams` | 400, `QueryRejection::Schema`, the first parameter breaking one | the parameter's value |
| `Path<T>`, `T` deriving `PathParams` or one `ParamValue` | 400, `PathRejection::Schema`, the first parameter breaking one | the parameter's value |
| `Headers<T>`, `T` deriving `HeaderParams` | 400, `HeaderRejection::Schema`, the first header breaking one | the header's value |
| `Cookies<T>`, `T` deriving `CookieParams` | 400, `CookieRejection::Schema`, the first cookie breaking one | the cookie's value |

A query string or a parameter answers 400 rather than 422, since RFC 9110's
422 is about the request's content, and 400 is the status every parameter
location already declares. Each parameter derive writes a field's bounds into
its parameter's schema as the `Schema` derive writes them into a property,
beside a named type's `$ref`, and checks the value `FromStr` read against them
and against the bounds its type declares. A derived `HeaderParams` writes them
into its response headers too, but a header a handler sends is not checked, as
no response body is.

- **A numeric bound or a count may name a `const`**, or compute one, so the
  limit a handler enforces elsewhere is the one described rather than a copy:
  `max_items = MAX_BATCH`, `maximum = i32::MAX`,
  `max_length = LIMIT.div_ceil(3) * 4`. The derive evaluates it in a `const`
  item, which asserts a number finite and a count a whole number from 0 to
  `u64::MAX`, so a value out of range fails to compile as a literal does; a
  float count or a `bool` bound is a type error. Being an item, it cannot name
  `Self` or a generic parameter. `pattern` and the two `content_*` keys stay
  literals, since the derive checks their text while it expands.
- **A keyword applies to its own kind only**, as in JSON Schema: an absent
  `Option`, and a `Nullable` left out or sent as `null`, satisfies every
  bound. A bound on a type of another kind is a compile error through
  `Numeric`, `Textual`, `Items`, `UniqueItems`, `Properties`, `EachItem` or
  `EachValue`, since a check that can never fire is a silent weak schema. A
  derived newtype takes the kinds of its member, bar the last two.
- **A map is bounded by how many properties it holds**, through
  `min_properties` and `max_properties`, as an array is by `min_items` and
  `max_items`. Both are refused on a flattened field, whose members serde
  writes into the object carrying it, so the field's own schema bounds
  nothing on the wire.
- **`items(...)` and `values(...)` bound each item or value**, listing the
  same keys: `#[schema(max_items = 32, items(max_length = 128))]` on a
  `Vec<String>` bounds the list and each label in it, with no newtype per
  bound. The list lands under the field's `items` or `additionalProperties`,
  beside what the item type emits, and is checked on each item at its index
  and on each value under its key, a set's item and a value whose key gives
  no member name at the field. A list nests, `items(items(...))` for a
  `Vec<Vec<_>>`; it names at least one bound, and no `as`, `via` or `open`,
  which describe the field itself. `values(...)` is refused on a flattened
  field for the reason the property counts are.
- **A field described `as` another type is checked as that type.**
  `#[schema(as = T)]` on a field of type `F` is for an `F` whose own serde
  carries `T`'s form, such as bytes written as hex. The schema is `T`'s,
  under the field's bounds, so the check needs a `T`: it converts through
  `T: From<&F>`, a compile error where nothing implements it, and holds the
  result to the field's bounds and `T`'s own. The conversion is the author's
  claim that it gives what serde writes, as `as` is; skipping the check
  instead would describe bounds nothing enforces. Where the orphan rule
  forbids that impl, as for a foreign `F` described as `String`,
  `via = path` names the conversion instead: any `fn(&F) -> T`, such as
  `#[schema(as = String, via = InfoHash::to_hex)]`, under the same claim.
  `via` without `as`, or twice, is refused. A newtype over such a
  member takes no kind, since a kind lends its value by reference.
- **`content_encoding` and `content_media_type` are described and not
  checked**, as JSON Schema's annotations are; they hold the field to
  `Textual` and nothing else ([Binary content](#binary-content)).
- **Lengths count code points**, not bytes, as JSON Schema does.
- **`unique_items` sorts** through `PartialOrd`, so the check is `O(n log n)`
  rather than a pairwise scan a request could make quadratic. An item not
  equal to itself, a NaN a form can carry, equals nothing and is set aside
  before the sort, so it can neither repeat nor hide a repeat.
- **A set's member is reported at the set**, since its iteration order is not
  the document's; so is a map value whose key type does not say its member
  name through `MapKey::as_member`.
- **A map key is held to `MapKey::key_constraints`' lengths at the map**, the
  key in the detail, since a pointer to a key names its value. It is read
  through `as_member`, so a key type answering `None` has its bounds described
  and not checked. A map flattened under `#[schema(open)]` loses its
  `propertyNames` from the description and is still checked, so there the
  parser is stricter than the document, as the type already is.
- **A member read under an `alias` is reported at its object**, its names in
  the detail, since which name the document used is gone once serde reads it.
- **A member serde fills from a `default` is held to its bounds unless its
  filled value breaks the same ones.** The schema leaves it out of `required`,
  so a document without it is admitted; where the filled value itself breaks
  a bound, a value breaking exactly the same bounds cannot be told from one
  serde filled, and is admitted too, although the validator would refuse it
  if sent. A value breaking any other bound is refused. The filled
  value is computed only once a check fails, through `default = "path"`, or
  through `Default` where the derive can prove the type implements it; a
  generic parameter with no `Default` bound leaves it unknown, and the member
  is admitted.
- **`pattern` needs the `pattern` feature**, which compiles in the `regex`
  engine, and is refused without it rather than described unchecked. The
  pattern is ECMA-262, as JSON Schema reads it, and the derive translates it:
  `\d`, `\w` and `\b` stay ASCII, and `\s` and `.` take ECMA-262's space and
  line terminators. A construct the engine cannot run (lookaround,
  backreferences) or that the two dialects read apart (`(?i)`, `\A`,
  `(?P<name>`, `a**`, `^*`, `[]a]`, POSIX and nested classes, a property
  spelled loosely as `\p{greek}`, or a script written alone as `\p{Greek}`
  rather than `\p{Script=Greek}`) is a compile error. The engine is a
  finite automaton, so a request cannot make a pattern backtrack, and each
  field's pattern compiles once per process.
- **A map key's `pattern` is refused when the router is built** where a
  field's would be a compile error: `MapKey::key_constraints` is a value, so
  the compiler cannot read it. `kynos-openapi`'s `pattern` module is the one
  translator both sides call, and each distinct key pattern compiles once per
  process, cached under its source, while the router is built.

The check runs on the typed value, so no JSON Schema interpreter sits on the
request path, and a value inside every bound allocates nothing beyond what
a map's `MapKey::key_constraints` builds, once per map that has a key to
check, and what a `pattern` builds the first time it runs: its compiled
automaton, once per process, and the search cache the engine keeps per
thread that uses it.

## Rules

| # | Rule | Enforced by |
| --- | --- | --- |
| 1 | `format` is never a field annotation | the `#[schema(...)]` grammar rejects the key |
| 2 | An emitted `format` matches what serde reads and writes | per-type unit tests over the emitted schema |
| 3 | A scalar crate is named only under `schema/impls/` | the containment greps in [`nfr.md`](nfr.md#dependencies) |
| 4 | An umbrella feature without a backend does not compile | `compile_error!` in the crate root |
| 5 | No unconstrained schema is emitted silently | absence of `Schema`, and `Unchecked` for saying so deliberately |
| 6 | `Schema` names no serde trait | the trait's own declaration, and `protobuf.rs` compiling without serde |
| 7 | An enum is described as `oneOf`, and carries a `discriminator` exactly when serde gives it a tag | the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), and `schema_tagged_enum.rs` in the pass suite |
| 8 | An untagged enum, and an untagged variant serde reads or writes, is refused; an untagged struct is left to serde | the same ledger, and `tests/ui/macros/schema_untagged_enum.rs` and `schema_untagged_variant.rs` for the wording |
| 9 | In the derives and the route attributes, `deprecated` comes from Rust's `#[deprecated]` and nowhere else; a hand-built endpoint sets it through `EndpointBuilder::deprecated` | one helper in [`derive/common.rs`](../crates/kynos-macros/src/derive/common.rs), read by the `Schema` derive and the route attribute alike |
| 10 | A description never carries `deprecated: false` | the emitters write `Some(true)` or nothing |
| 11 | A description is the same bytes in every process that emits it | [`tests/determinism.rs`](../crates/kynos/tests/determinism.rs), emitting one fixture in three processes |
| 12 | A component is registered after everything it refers to | the same file, over a known nesting chain |
| 13 | A derived error response narrows `Problem.type` to a `const`, and a status several variants share to a `oneOf` of them | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted `Responses`; the shapes themselves in [`error/problem.rs`](../crates/kynos/src/error/problem.rs) |
| 14 | A status two contributors narrow publishes both; a contributor admitting every problem document publishes for both; a shape the rule cannot place changes nothing | [`tests/description.rs`](../crates/kynos/tests/description.rs) over the document and [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) over the wire; the rule itself in [`model/response/union.rs`](../crates/kynos-openapi/src/model/response/union.rs) |
| 15 | A flattened field's schema names every member it constrains, or the field says `#[schema(open)]` and its schema's `additionalProperties`, where it has one, becomes the parent's `unevaluatedProperties` | the `Flatten` bound the `Schema` derive asserts per flattened field, snapshotted in `tests/ui/macros/schema_flatten_map.rs` and `tests/ui/traits/flatten.rs`; the emitted shape and the value it accepts in [`tests/flatten.rs`](../crates/kynos/tests/flatten.rs), against the `jsonschema` validator |
| 16 | A guard's 403 narrows to `about:blank` and the URI its scope set named, never to either alone | [`tests/description.rs`](../crates/kynos/tests/description.rs) over the document and [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) over one refusal of each shape; the const in [`security/auth.rs`](../crates/kynos/src/security/auth.rs) and what reads it in [`error/rejection.rs`](../crates/kynos/src/error/rejection.rs) |
| 17 | A described field or variant whose wire form serde's `with`, `serialize_with` or `deserialize_with` decides is refused; every newtype-struct member counts as described, whatever serde skips, and so does every other unnamed member serde does not skip both ways; a flattened `PhantomData` serde reads is refused too, though it is in no schema under rule 31, since serde hands the function its flattening serializer and deserializer, which write and demand whatever members the function names; a named field serde never reads, an unnamed member serde skips both ways outside a newtype struct, or any field of a variant serde skips both ways is left alone, and so is `serialize_with` on a variant serde reads and never writes, on its fields, or on a named field serde reads and never writes; a `#[serde(transparent)]` struct is scanned only on the one field each direction picks, the direction's single candidate under rule 23, since serde derives no direction with several and calls a function on no other field: a field picked both ways for all three keys, one picked for writing alone for `with` and `serialize_with`, one picked for reading alone for `with` and `deserialize_with`, and no field where neither direction has a single candidate; `#[schema(as = T)]` lifts none of it, since its check converts through `From` and so vouches for nothing serde's function writes | the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); `a_transparent_struct_written_through_one_field_ignores_an_unread_override` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs), against serde's own derive; and `tests/ui/macros/schema_serialize_with.rs` for the wording |
| 18 | A `#[serde(other)]` catch-all on a variant serde reads is refused in every build, including one serde never writes; on a variant serde skips both ways it catches nothing and is left alone. A `#[serde(field_identifier)]` enum whose last variant is a newtype or carries `#[serde(other)]` is refused whatever that variant skips, since serde reads every identifier the enum does not name as it and its identifier visitor reads no `skip` | the same ledger, and `tests/ui/macros/schema_catch_all_variant.rs` and `schema_field_identifier_catch_all.rs` for the wording |
| 19 | `required` omits a field that is an `Option`, carries `#[serde(default)]`, or belongs to a struct carrying `#[serde(default)]`, and names every other described field that is neither flattened nor read under a distinct `alias`, including one serde reads and never writes; a flattened field is composed through `allOf` and never listed, and an aliased one is bounded under rule 34; in an object serde writes, `skip_serializing_if`, or `skip_serializing` alone, on a field serde reads is accepted only beside one of those, or on a flattened `#[schema(open)]` map under rule 20 | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema and a read of the same type |
| 20 | `skip_serializing_if`, or `skip_serializing` alone, on a non-`Option` field with no `#[serde(default)]` on the field or its struct is refused, since serde then omits the field on write and requires it on read; a field serde never reads and a flattened `PhantomData`, both in no schema, any field of a variant serde never writes, which serde only reads, and any field of a `#[serde(transparent)]` struct, which has no `required` list, are left alone; any other flattened field is decided by `#[schema(open)]` alone, since serde ignores any default on it, so an open map is exempt and every other described flattened field of an object serde writes is refused | the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); `an_open_map_that_skips_itself_when_empty_agrees_with_its_schema` in [`tests/flatten.rs`](../crates/kynos/tests/flatten.rs), against the `jsonschema` validator; and `tests/ui/macros/schema_skip_serializing_if_without_default.rs`, `tests/ui/macros/schema_skip_serializing_without_default.rs`, `tests/ui/macros/schema_skip_serializing_if_flattened_struct.rs` and `tests/ui/macros/schema_skip_serializing_if_flattened_map.rs` for the wording |
| 21 | A type carrying serde's container `into`, `from` or `try_from` is refused, struct or enum alike, since serde then writes or reads the type it names rather than the declared fields or variants; `remote` is left alone, since its fields mirror the type it names | the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), and `tests/ui/macros/schema_container_conversion.rs` for the wording |
| 22 | A `#[serde(transparent)]` struct, named or tuple, is described by the one field serde both writes and reads through, or by the single field of the one direction serde can derive for it, under that field's constraints, prose and `#[deprecated]`, with the struct's own prose and deprecation over them; it keeps its own component name, a generic one's under rule 46, and `skip_serializing_if` on its field is accepted, since serde writes the field regardless | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against the value serde writes; `tests/ui/pass/schema_transparent_phantom_tuple.rs`; and the acceptance rows in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs) |
| 23 | A `#[serde(transparent)]` struct serde writes through one field and reads through another is refused: serde writes through the field without `skip` or `skip_serializing` and reads through the field without `skip`, `skip_deserializing` or a field-level `default`, never a `PhantomData`, and the struct is refused only when each direction picks a single field and the two differ; where only one direction picks a single field, serde refuses the other derive itself and the struct is described by that field; a container `#[serde(default)]` changes neither, and a struct where neither direction picks a single field, a unit struct or an enum is left to serde, which refuses it | the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), and `tests/ui/macros/schema_transparent_without_one_field.rs` for the wording |
| 24 | A derived tuple struct or tuple variant is a closed array whose `prefixItems` are the members serde does not skip both ways, omitted when none are, with `minItems` their count up to the last one without a field `#[serde(default)]`, since serde fills a trailing run of defaulted members when the array ends early (wherever serde writes the tuple, a last member carrying `skip_serializing_if` carries a default, its own or its tuple struct's; in a variant serde never writes it need not, and counts under rule 27), and none under a container `#[serde(default)]`, which fills every missing trailing element; a newtype struct is its member's schema whatever serde skips; a newtype variant whose member serde skips both ways is the unit variant serde writes, under external and internal tagging and in the compact `enum`, and under adjacent tagging only when the member is an `Option`, being refused otherwise, since serde writes the tag alone and reads the variant only beside its content; its member bears no `Flatten` bound | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde writes and reads; the witness and `Flatten`-claim rows and the adjacent-tagging refusal's ledger row in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/macros/schema_adjacent_skipped_payload.rs` for the refusal's wording |
| 25 | `skip_serializing` or `skip_deserializing` alone on a member of a tuple struct, tuple variant or newtype variant is refused, and so is `skip_serializing_if` on a tuple member other than a last one under a `#[serde(default)]` on it or on its tuple struct, since serde would write one shape and read another; a newtype struct, a newtype variant's `skip_serializing_if`, a `#[serde(transparent)]` struct and a variant serde skips both ways are left alone, and inside a variant serde reads and never writes only a member's lone `skip_deserializing` is refused | the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), and `tests/ui/macros/schema_tuple_member_skipped_one_way.rs` and `tests/ui/macros/schema_tuple_member_skipped_if_not_last.rs` for the wording |
| 26 | An unnamed member that is described — a newtype struct's, or one a tuple struct, tuple variant or newtype variant does not skip both ways — carries its constraints, prose and `#[deprecated]` into its schema as a named field does, beside a `$ref` where its type names a component; a member serde skips both ways outside a newtype struct contributes nothing, whatever it declares | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against the value serde writes |
| 27 | A variant serde reads and never writes, `skip_serializing` alone, is described as serde reads it: its name in the compact `enum`, or its branch, under its prose and `#[deprecated]`, and it counts toward the `Flatten` claim and its bounds as any other variant does; a variant serde skips both ways, however it is spelt, is described nowhere; its tuple's `minItems` follows rule 24, so a trailing `skip_serializing_if` without `#[serde(default)]`, which only a variant serde never writes may carry, still counts. A `#[serde(field_identifier)]` or `#[serde(variant_identifier)]` enum is read through serde's identifier visitor, which reads no variant's `skip` keys, so every one of its variants is described whatever it skips | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde reads; the `Flatten`-claim, witness and acceptance rows in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs) |
| 28 | `#[serde(skip_deserializing)]` alone on a variant is refused, since serde writes the variant and refuses to read it back, so no closed `oneOf` or `enum` is true in both directions; in a `#[serde(field_identifier)]` or `#[serde(variant_identifier)]` enum serde reads the variant and never writes it, so it is described under rule 27 instead | the derive's ledger and `an_identifier_enums_skipped_variant_is_described` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), and `tests/ui/macros/schema_variant_skipped_on_read.rs` for the wording |
| 29 | A named field serde reads and never writes, `skip_serializing` alone, is a property under rule 19, required inside a variant serde never writes, and named beside an open map so its `unevaluatedProperties` does not reach it; a flattened open map carrying it still gives the object its `unevaluatedProperties`; a named field serde writes and never reads, `skip_deserializing` alone, is left out | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde writes and reads; the acceptance rows in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs) |
| 30 | `#[serde(skip_deserializing)]` alone on a named field is refused in an object serde writes that `deny_unknown_fields` closes under rule 32, and beside a described `#[schema(open)]` flattened field whose type does not implement `AdmitsAny`, which a map, whose value schema is hoisted, does not unless its values are `Unchecked`, since the closing keyword or the value schema a map hoists as `unevaluatedProperties` refuses the member serde writes and the schema leaves out; an open `Unchecked` map implements it and hoists nothing, and a `HashMap` or `BTreeMap` whose values are `Unchecked` implements it and hoists the permissive schema, so the field is admitted beside either; a struct, or an internally tagged enum with a struct variant serde writes, holding such a field does not claim `Flatten`; a field serde skips both ways, an open map serde never reads and a variant serde never writes are left alone | the derive's ledger, `AdmitsAny`-witness and `Flatten`-claim rows in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); `a_field_serde_never_reads_beside_an_open_unchecked_field_is_admitted` and `a_field_serde_never_reads_beside_an_open_map_of_unchecked_values_is_admitted` in [`tests/flatten.rs`](../crates/kynos/tests/flatten.rs), against the `jsonschema` validator; and `tests/ui/macros/schema_field_skipped_on_read_denying_unknown_fields.rs` for the wording of the closed object's refusal, and `tests/ui/macros/schema_field_skipped_on_read_beside_open_map.rs` for the `AdmitsAny` bound's |
| 31 | A `PhantomData` member serde does not skip is the `null` serde writes and reads for it, a property under rule 19 or a position under rule 24, without requiring `PhantomData<T>: Schema`; a flattened one, which serde neither writes into the object nor reads from it, is in no schema, and a transparent struct is never described by one | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against the value serde writes; `tests/ui/pass/schema_generic_with_phantom.rs` |
| 32 | Every object `#[serde(deny_unknown_fields)]` closes is closed in its schema, and so is an externally tagged object branch with or without it, as [Closed objects](#closed-objects) sets out; a `#[serde(transparent)]` struct stays open | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde reads; `a_closed_object_admits_what_a_flattened_struct_contributes_and_nothing_else` in [`tests/flatten.rs`](../crates/kynos/tests/flatten.rs), against the `jsonschema` validator; and the `Flatten`-claim and acceptance rows in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs) |
| 33 | In an object `deny_unknown_fields` closes, a described `#[schema(open)]` flattened field is refused, including inside a variant serde never writes, since serde reads the map empty | the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), and `tests/ui/macros/schema_open_map_denying_unknown_fields.rs` for the wording |
| 34 | A described named field serde reads under an `alias` is a property under each of its names, present under exactly one where it is required and at most one otherwise, as [Aliases](#aliases) sets out | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde reads; `a_flattened_structs_alias_is_read_through_the_closed_parent` and `a_flattened_structs_optional_alias_is_read_through_the_closed_parent` in [`tests/flatten.rs`](../crates/kynos/tests/flatten.rs), and `an_optional_field_under_three_names_is_present_under_at_most_one` in [`tests/aliases.rs`](../crates/kynos/tests/aliases.rs), against the `jsonschema` validator; and the acceptance rows in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs) |
| 35 | A described variant serde reads under an `alias` is named under each of its names wherever its name travels, and the `discriminator` maps no value, as [On a variant](#on-a-variant) sets out | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde reads; and `an_externally_tagged_branch_is_keyed_by_exactly_one_of_its_names` in [`tests/aliases.rs`](../crates/kynos/tests/aliases.rs), against the `jsonschema` validator |
| 36 | A name two described variants claim is named under the first alone, and a later variant whose own name is claimed is refused outside an identifier enum, as [On a variant](#on-a-variant) sets out; a variant serde skips both ways claims nothing, except in an identifier enum, whose visitor reads no `skip` | [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde reads; `a_name_an_earlier_variant_claims_is_read_through_that_variant_alone` in [`tests/aliases.rs`](../crates/kynos/tests/aliases.rs), against the `jsonschema` validator; the derive's ledger and acceptance rows, with `an_identifier_enums_shadowed_variant_is_accepted`, in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/macros/schema_variant_name_collision.rs` for the wording |
| 37 | A flattened field of an object rule 32 closes is bounded by `ClosedFlatten` beside `Flatten`, which the derive implements only for the shapes serde reads by name, as [Closed objects](#closed-objects) sets out; a `#[serde(transparent)]` struct closes no object, so its flattened field is bounded by `Flatten` alone | the `ClosedFlatten`-claim and witness rows in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); `a_type_serde_reads_by_name_can_be_flattened_into_a_closed_object` in [`schema/tests.rs`](../crates/kynos/src/schema/tests.rs) for the wrappers, and a `compile_fail` doctest on the trait for `Problem`; `a_closed_object_reads_a_flattened_adjacently_tagged_enum_as_serde_does` in [`tests/flatten.rs`](../crates/kynos/tests/flatten.rs), against the `jsonschema` validator and serde's read; and `tests/ui/macros/schema_flatten_internally_tagged_denying_unknown_fields.rs` and `tests/ui/macros/schema_flatten_nested_flatten_denying_unknown_fields.rs` for the wording, and `tests/ui/macros/schema_flatten_externally_tagged_denying_unknown_fields.rs` for the two refusals a type that is not `Flatten` gets there |
| 38 | A named struct's `#[serde(tag = "...")]` is a required property whose `const` is the struct's serde name, its container `rename`, the serialize side where the rename is split, otherwise its identifier without a raw identifier's `r#`, never through `rename_all`, with no `discriminator`; a flattened tagged struct's tag reaches the parent through its `$ref`; a `#[serde(transparent)]` struct writes no tag and is its field's schema; a tuple or unit struct is left to serde, which refuses the tag | `a_tagged_struct_names_its_tag_as_a_required_const`, `a_tagged_structs_tag_is_the_name_serde_writes` and `a_transparent_structs_tag_is_in_no_schema` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde writes and reads; `a_flattened_tagged_struct_holds_its_tag_through_the_parent` in [`tests/flatten.rs`](../crates/kynos/tests/flatten.rs), against the `jsonschema` validator; `a_tag_on_a_tuple_or_unit_struct_is_left_to_serde` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/pass/schema_tagged_struct.rs` |
| 39 | A tagged named struct is refused under `#[serde(deny_unknown_fields)]` unless it is `#[serde(transparent)]`, and so is one holding a named field serde writes or reads under the tag's own name, as its wire name or an `alias`; a field serde skips in the colliding direction or skips both ways is left alone, and so is a flattened field under its own name, though the keys its type writes are not checked, the limit serde's own check of an enum's internal tag has | the derive's ledger, `a_field_under_the_tags_name_is_refused_in_either_direction`, `a_tag_on_a_struct_with_a_true_schema_is_accepted` and `a_flattened_field_is_exempt_from_the_tag_whatever_its_type_writes` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), and `tests/ui/macros/schema_tagged_struct_denying_unknown_fields.rs` and `tests/ui/macros/schema_tagged_struct_field_named_as_tag.rs` for the wording |
| 40 | A parameter-derive field's type, or an `Option`'s inner type, implements `ParamValue`, which is implemented only for a type whose schema is one value that `Display` writes and `FromStr` reads, the exceptions [above](#parameter-values) aside: a non-finite float, a date outside RFC 3339's four-digit years, and a jiff duration outside RFC 3339's `duration` | the per-field bound in [`derive/params.rs`](../crates/kynos-macros/src/derive/params.rs), `tests/ui/macros/*_params_object_field.rs` for the wording, and in [`schema/tests.rs`](../crates/kynos/src/schema/tests.rs) the `every_shipped_scalar_is_a_parameter_value` witness and the per-backend cases that write each type's text and read it back, and beside `a_non_finite_float_writes_what_no_number_admits` the cases that pin each exception's text |
| 41 | A named field or variant is named as serde names it in each direction: its `rename`, each side where the rename is split, otherwise its identifier without a raw identifier's `r#` under `rename_all`; a split `rename` whose sides differ on a member serde both writes and reads is refused unless serde also reads the written side, as an `alias` of that member no earlier variant claims, and a member serde uses one way is named by that side, a variant serde only reads claiming the name it is read under, as every variant of a `#[serde(field_identifier)]` or `#[serde(variant_identifier)]` enum does, since serde never writes one, and a derived `ParamValue` writes it under that name too; a parameter derive names a raw identifier as the `Schema` derive does; `MultipartForm` refuses a split `rename` whose sides differ on any field, since a part carries one name both ways, and refuses an `alias` under rule 49 | `a_raw_identifier_is_named_as_serde_names_it`, `a_raw_identifier_parameter_is_named_as_serde_names_it`, `a_split_rename_is_described_under_the_side_serde_uses`, `a_split_rename_whose_written_side_is_an_alias_is_described_under_both`, `a_one_sided_rename_leaves_the_other_side_to_rename_all` and `an_identifier_enums_split_rename_is_described_under_the_side_serde_reads` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde writes and reads; the derive's ledger, `a_split_rename_is_refused_on_every_member_serde_writes_and_reads`, `a_split_rename_one_schema_is_true_of_is_accepted`, `a_read_only_variant_is_shadowed_by_the_side_serde_reads`, `an_identifier_enums_split_rename_is_named_by_the_side_serde_reads` and `a_field_under_the_tags_name_is_refused_in_either_direction` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), and its `multipart` ledger case with `a_rename_giving_one_part_name_is_accepted`; and `tests/ui/macros/schema_split_rename.rs` and `tests/ui/macros/multipart_split_rename.rs` for the wording |
| 42 | `rename_all` is applied as serde applies it: to a field's identifier read as snake_case (`apply_to_field`), and to a variant's split before each uppercase letter (`apply_to_variant`), with ASCII case mapping; the parameter derives and `MultipartForm` name fields by the same rule | `rename_all_names_every_member_as_serde_does` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs), against serde's own output for all eight styles |
| 43 | A container `rename_all(serialize = ..., deserialize = ...)` whose two sides agree is read as that one style, and every key after it in the same `#[serde(...)]` is still read; one whose sides differ, or which names one side only, is refused, since the style reaches every member serde both writes and reads, except on a `#[serde(field_identifier)]` or `#[serde(variant_identifier)]` enum, which serde only reads and whose variants are named by its deserialize side; the parameter derives refuse the split form whatever its sides, and `MultipartForm` refuses one whose sides differ as this derive does, since a part carries one name in both directions | `a_split_rename_all_whose_sides_agree_is_read` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over the emitted schema against what serde writes and reads; the `Schema` and `MultipartForm` ledgers, `a_split_rename_all_naming_one_side_is_refused` and `a_rename_giving_one_part_name_is_accepted` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); `a_split_rename_all_is_refused_even_where_its_sides_agree` in [`derive/common/tests.rs`](../crates/kynos-macros/src/derive/common/tests.rs); and `tests/ui/macros/schema_split_rename_all.rs` and `tests/ui/macros/multipart_split_rename_all.rs` for the wording |
| 44 | A struct variant's field is named by its `rename`, else the variant's own `rename_all`, else the enum's `rename_all_fields`, else its identifier, and never by the enum's `rename_all`, which names variants alone, under every tagging and at every site that names it: the branch, the names serde reads it by, and the split-`rename` check; where a struct variant serde both writes and reads names its fields two ways once each side its own `rename_all` leaves takes the enum's `rename_all_fields`, as serde fills it, the split rule is refused as a container one is, the enum's `rename_all_fields` where the variant leaves it a side and the variant's own otherwise, so a split `rename_all_fields` is judged per variant by the sides that variant resolves; one whose sides agree is read as that one style, a variant serde only reads names its fields by the deserialize side of its own rule, else of `rename_all_fields`, and a unit or tuple variant's own split `rename_all` names no field and is accepted, as serde accepts it | `a_struct_variants_fields_are_named_as_serde_names_them` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs), over external, internal and adjacent tagging against what serde writes, `a_split_field_rule_whose_sides_agree_is_read` there for a split `rename_all_fields` and variant `rename_all` whose sides agree, and `a_read_only_variants_fields_are_named_as_serde_reads_them` there against what serde reads; `a_split_rename_is_judged_by_the_variants_field_rule`, `a_split_field_rule_whose_sides_differ_is_refused`, `a_split_field_rule_no_field_is_named_both_ways_by_is_accepted`, `a_one_sided_variant_rule_completed_by_rename_all_fields_is_accepted` and `a_split_rename_all_fields_is_judged_by_the_sides_each_variant_resolves` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs) |
| 45 | Every `#[schema(...)]` bound a described member or a map key declares is enforced on the decoded value by each input [Enforcing field constraints](#enforcing-field-constraints) lists, at the member's JSON Pointer, and agrees with the emitted keyword on what it admits but for a value breaking the same bounds a defaulted member's filled value breaks; a key `pattern` no check could enforce refuses the router as `Error::KeyPattern` | [`tests/constraints.rs`](../crates/kynos/tests/constraints.rs), against a draft 2020-12 validator over the emitted schema for the JSON inputs; the locations no derived type reaches in [`schema/tests.rs`](../crates/kynos/src/schema/tests.rs); a pattern's translation against what ECMA-262 says of each construct the dialects read apart, and each of its refusals, in `kynos-openapi`'s [`pattern/tests.rs`](../crates/kynos-openapi/src/pattern/tests.rs); the derive's ledger for the refusal, and `tests/ui/macros/schema_pattern_lookaround.rs` for its wording; a key pattern's refusal, with and without the feature, in [`schema/registry/tests.rs`](../crates/kynos/src/schema/registry/tests.rs), and through a router in `tests/constraints.rs`; and each parameter location's, described and refused, in `a_query_parameter_carries_its_fields_bounds`, `a_path_parameter_carries_its_fields_bounds`, `a_header_carries_its_fields_bounds_in_either_direction`, `a_cookie_carries_its_fields_bounds_and_refuses_a_value_breaking_one` and the `…_that_breaks_a_bound_is_refused_naming_…` tests in [`tests/derives.rs`](../crates/kynos/tests/derives.rs) |
| 46 | A generic type's instantiation, unless rule 50 names it, is named by its identifier joined by `_` to each type argument's component name and each const argument's value in declaration order, `Page<User>` as `Page_User` and `Batch<User, 2>` as `Batch_User_2`, and has no component name and is inlined where a type argument has none, as `Page<u64>`; named instantiations referring to each other are `$ref`s to each other; the derive cannot see which, so a generic type naming itself, by its identifier or as `Self`, in a member its schema describes is refused at compile time; an inlined type reaching itself with no named type between, as inlined instantiations referring to each other do, panics naming the type when the document is built rather than overflowing the stack | `a_generic_instantiation_is_named_from_its_arguments`, `a_const_argument_names_its_instantiation_by_its_value` and `named_instantiations_reaching_each_other_refer_to_each_other` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs) and the mangling's unit test in [`schema/tests.rs`](../crates/kynos/src/schema/tests.rs); the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs), `tests/ui/macros/schema_recursive_generic.rs` for the wording and `schema_recursive_concrete.rs` in the pass suite; [`registry/tests.rs`](../crates/kynos/src/schema/registry/tests.rs) for the panic |
| 47 | A described field carrying `#[schema(as = T)]` is described as `T` and checked through `T: From<&F>`, or through the `fn(&F) -> T` its `via = path` names, as [Enforcing field constraints](#enforcing-field-constraints) sets out; the parameter derives ignore both, `as` twice on one field, or on a flattened field, an internally tagged newtype variant's payload or a `PhantomData`, is refused, and so is `via` twice or without `as` | `a_newtype_member_is_described_as_the_type_it_names` and `a_named_field_is_described_as_the_type_it_names` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs); `a_field_described_as_another_type_is_held_to_what_that_type_states`, `a_field_converted_through_a_named_function_is_held_to_what_its_type_states` and `a_member_described_as_another_type_lends_no_kind` in [`tests/constraints.rs`](../crates/kynos/tests/constraints.rs), against the `jsonschema` validator; the derive's ledger and `a_generic_type_is_judged_by_what_its_members_are_described_as` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/macros/schema_as_without_conversion.rs` for the missing conversion's wording and `tests/ui/macros/schema_via_misplaced.rs` for `via`'s refusals |
| 48 | A field's `content_encoding` and `content_media_type` are its `contentEncoding` and `contentMediaType`, accepted only where the field reaches `Textual`, held to their grammars by the `Schema` derive and asserted by nothing, as [Binary content](#binary-content) sets out | `a_content_annotation_is_described_and_asserted_by_neither_side` in [`tests/constraints.rs`](../crates/kynos/tests/constraints.rs), against the `jsonschema` validator; the derive's ledger and `a_content_annotation_is_held_to_its_grammar` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/macros/schema_content_encoding_on_bytes.rs`, `schema_content_encoding_unknown.rs` and `schema_content_media_type_malformed.rs` for the wording |
| 49 | `MultipartForm` requires exactly the parts the `Schema` derive's `required` names, reading serde's attributes whether or not serde is derived: a field's `default`, bare or naming a function, makes its part optional and fills the field when it is left out, an `Option` without one is `None`, and a `Vec` must carry one, since an empty list is written as no part; under `deny_unknown_fields`, which closes the description under rule 32, a part no field declares is a 422 keyed by the name it was sent under, and otherwise it is ignored; a container `default`, which fills from a whole `Default` the decoder never builds, a container `tag`, described as a required property no part carries, a container `transparent`, described as the one field's schema while that field is still read as a part, and a field's `alias`, `flatten` and every `skip` key, which the description honours and a part cannot, are refused | `a_part_the_description_leaves_optional_may_be_left_out`, `an_empty_list_is_written_as_no_part_and_read_back_empty` and `a_closed_form_refuses_a_part_it_does_not_declare` in [`tests/extractors.rs`](../crates/kynos/tests/extractors.rs), against the emitted schema; the `multipart` ledger, `every_skip_is_refused` and `a_defaulted_field_is_accepted` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/macros/multipart_container_default.rs`, `multipart_tag.rs`, `multipart_transparent.rs`, `multipart_alias.rs`, `multipart_skip.rs`, `multipart_flatten.rs` and `multipart_vec_without_default.rs` for the wording |
| 50 | An instantiation `name_instantiation!` names and `Router::name_instantiation` registers, from any router nested or merged into the described one, is published under the alias's identifier wherever its mangled name would have been, wrappers sharing that name included, with the alias's doc comment as its `description` in place of the generic type's own; one instantiation named twice is a conflicting implementation at compile time, and two names for one mangled name, a name for an instantiation with none, and a `NAME` that is no component name each refuse the router as `Error::InstantiationName`; the macro refuses an alias with generic parameters, any attribute but a doc comment, and an identifier outside ASCII | the naming, the refusals and the build failure in [`registry/tests.rs`](../crates/kynos/src/schema/registry/tests.rs); `a_named_instantiation_declared_on_a_nested_router_names_its_component` in [`tests/description.rs`](../crates/kynos/tests/description.rs); the `name_instantiation` ledger and expansion in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); `tests/ui/macros/name_instantiation_refusals.rs` and `tests/ui/traits/named_instantiation.rs` for the wording and `name_instantiation.rs` in the pass suite |
| 51 | A `Nullable` named field serde reads, of a struct or an enum's struct variant, recognised by its type's last path segment as an `Option` is, carries `#[serde(default)]`, bare or naming a function, on the field or its struct, and is refused otherwise, as [Merge patches](#merge-patches) sets out; a `#[serde(transparent)]` struct's member, a positional member, a `flatten`ed member, which the `Flatten` bound refuses instead, and one `skip` or `skip_deserializing` leaves unread are left alone, since serde never reads any of them as a missing member; the default keeps it out of `required` under rule 19 | the `Nullable` row of the field ledger, `an_undefaulted_nullable_is_refused_wherever_serde_reads_it_missing` and `a_nullable_serde_never_reads_as_a_missing_null_is_accepted` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); `a_nullable_member_is_optional_and_bounded_by_its_value` in [`tests/derives.rs`](../crates/kynos/tests/derives.rs); the `merge_patch` module of [`schema/tests.rs`](../crates/kynos/src/schema/tests.rs) for what serde reads with and without the default; and `tests/ui/macros/schema_nullable_without_default.rs` for the wording, with `schema_nullable_with_default.rs` in the pass suite |
| 52 | A named field of a non-generic type deriving `Schema` and implementing `DeserializeOwned` that carries `#[param(flatten)]` also carries `#[serde(flatten)]`, and one carrying `#[param(default = ...)]` also carries serde's `default`, bare or naming a function, on the field or its struct, and each is refused by the type checker otherwise, as [Parameter values](#parameter-values) sets out, since `Query<T>` and the `QueryString<T>` the schema describes would read the group differently; a group with no `DeserializeOwned`, which no `QueryString<T>` reads, is not refused, one whose `Deserialize` is hand-written is, since the keys checked are the ones `#[derive(Deserialize)]` reads, unless it also derives `Serialize`, which lets it spell them and pass with its hand-written `Deserialize` left to honour them unchecked, and whether serde's default returns the same value is not checked | `a_param_serde_is_not_told_is_probed` and `a_param_serde_is_also_told_is_not_probed` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/macros/schema_query_params_unspelt_to_serde.rs` for the wording, with `schema_query_params_spelt_to_serde.rs` and `schema_query_params_without_serde.rs` in the pass suite |
| 53 | A field's `min_properties` and `max_properties` are its `minProperties` and `maxProperties`, accepted only where the field reaches `Properties` and enforced as rule 45 sets out, and refused on a flattened field | `a_map_is_held_to_how_many_properties_it_holds` in [`tests/constraints.rs`](../crates/kynos/tests/constraints.rs), against the `jsonschema` validator; the derive's ledger in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/macros/schema_property_bound_on_an_array.rs` and `schema_object_bound_on_a_flattened_field.rs` for the wording, with `schema_field_constraints.rs` in the pass suite |
| 54 | A field's `items(...)` and `values(...)` hold each item of an array, and each value of a map, to the constraints they list, emitted under `items` and `additionalProperties` and enforced as rule 45 sets out, at each item's index and under each value's key; they nest, are accepted only where the field reaches `EachItem` or `EachValue` and each item or value the kind its bounds need, and are refused empty, holding `as`, `via` or `open`, or, for `values(...)`, on a flattened field | `each_item_and_value_is_held_to_the_bounds_listed_for_it`, `an_item_bound_is_described_under_items_and_a_value_bound_under_additional_properties` and, under `pattern`, `each_item_and_value_is_held_to_the_pattern_listed_for_it` in [`tests/constraints.rs`](../crates/kynos/tests/constraints.rs), against the `jsonschema` validator; the derive's ledger and `a_constraint_refuses_a_qualified_or_repeated_key` in [`derive/tests.rs`](../crates/kynos-macros/src/derive/tests.rs); and `tests/ui/macros/schema_item_bound_on_a_string.rs` and `schema_each_refusals.rs` for the wording, with `schema_field_constraints.rs` in the pass suite |

## Rationale

### Why the width formats and the bounds are both emitted

They answer different readers. `uint32` tells a code generator which integer type
to declare; `minimum`/`maximum` tell a validator what to accept. Format support
is optional and generators disagree about which they honour, so emitting only one
loses information for half the ecosystem. Emitting both costs two keywords.

### Why an unregistered format is preferable to no format

The alternative for `jiff::Zoned` was a bare pattern. A pattern constrains but
does not *name*, and a consumer reading a pattern has to reverse-engineer the
intent that `date-time-zoned` states outright. Since the specification requires
unknown formats to degrade to the type alone, the pattern is still there for
anyone who ignores the name — the format is strictly additional information.

### Why two decimal backends rather than one

They are not competitors. `rust_decimal` is a fixed 96-bit mantissa with a scale
ceiling of 28, which is the right shape for money and the wrong shape for
arbitrary precision; `bigdecimal` is the reverse. Shipping one would be choosing
the user's problem for them, and both emit the same `format`, so the umbrella
carries no per-backend divergence.
