//! Procedural macros for the Kynos REST API framework.
//!
//! Nothing here is meant to be used directly: every macro is re-exported from
//! `kynos`, and each one's documentation lives on its entry point in this file.
//!
//! The route attributes carry only what the types cannot: the method, the
//! path, and prose. Parameters come from the handler's arguments and responses
//! from its return type; the attribute checks at compile time that a path
//! template's variables match the handler's path parameters.
//!
//! The examples here are `ignore`d because every expansion names `::kynos`,
//! which this crate cannot depend on; `crates/kynos/tests/derives.rs` and the
//! framework's examples compile them.

// docs.rs badges each feature-gated item.
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "assets")]
mod assets;
mod chrono;
mod derive;
mod doc;
mod route;

use proc_macro::TokenStream;

/// Declares a `GET` operation.
///
/// ```ignore
/// /// Fetch a single user.
/// ///
/// /// The first line becomes the operation's summary, the rest its description.
/// #[kynos::get("/users/{id}", catch_panics)]
/// async fn get_user(Path(id): Path<UserId>) -> Result<Json<User>, ApiError> {
///     todo!()
/// }
/// ```
///
/// `catch_panics` installs a compile-time-selected recovery boundary for this
/// operation and contributes its 500 response. It is a compile-time error to
/// use it when the final binary is built with `panic = "abort"`.
///
/// Accepts `operation_id = "..."` and `tag = SomeTag` after the path. The tag
/// becomes `EndpointMeta::TAGS` and may be named once; `Router::tag`,
/// `Group::tag` and `EndpointBuilder::tag` add the rest. Without
/// `operation_id` the handler's name is the `operationId`, which
/// `Router::operation_id_case` may recase; a written one is published as
/// written.
///
/// `head` describes the `HEAD` this `GET` already answers (RFC 9110 section
/// 9.3.2) as an operation of its own, so a generated client can call it
/// without a second handler: the `GET`'s operation with no response carrying
/// content or range handling, its headers kept, run by this handler, as
/// `EndpointBuilder::describe_head` says. A bare `head` names it
/// after the handler, `get_file` describing `head_file` and any other name `n`
/// describing `head_n`; beside an explicit `operation_id` it must be named,
/// with `head = "headFile"`. Only `GET` takes it, and a path that also declares
/// a `#[kynos::head]` operation refuses to build.
///
/// ```ignore
/// /// Download one file.
/// #[kynos::get("/files/{id}", head)]
/// async fn get_file(Path(id): Path<FileId>, conditions: Conditions) -> Delivery<OctetStream> {
///     todo!()
/// }
/// ```
#[proc_macro_attribute]
pub fn get(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("GET", attribute, item)
}

/// Declares a `POST` operation. See [`macro@get`] for the syntax.
#[proc_macro_attribute]
pub fn post(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("POST", attribute, item)
}

/// Declares a `PUT` operation. See [`macro@get`] for the syntax.
#[proc_macro_attribute]
pub fn put(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("PUT", attribute, item)
}

/// Declares a `PATCH` operation. See [`macro@get`] for the syntax.
#[proc_macro_attribute]
pub fn patch(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("PATCH", attribute, item)
}

/// Declares a `DELETE` operation. See [`macro@get`] for the syntax.
#[proc_macro_attribute]
pub fn delete(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("DELETE", attribute, item)
}

/// Declares a `HEAD` operation. See [`macro@get`] for the syntax.
///
/// Rarely needed: a `HEAD` is answered from the corresponding `GET` unless one
/// is declared, per RFC 9110, and the `GET`'s `head` argument describes that
/// one (see [`macro@get`]). Declare it only when the `HEAD` should run a
/// handler of its own.
#[proc_macro_attribute]
pub fn head(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("HEAD", attribute, item)
}

/// Declares an `OPTIONS` operation. See [`macro@get`] for the syntax.
///
/// CORS preflight needs none: where a `Cors` interceptor covers a path, the
/// router answers preflights itself. Declare this only for an `OPTIONS` that is
/// part of the API's own contract; it then *suppresses* the synthesized
/// preflight on that path and owns answering preflights there.
#[proc_macro_attribute]
pub fn options(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("OPTIONS", attribute, item)
}

/// Declares a `TRACE` operation. See [`macro@get`] for the syntax.
#[proc_macro_attribute]
pub fn trace(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("TRACE", attribute, item)
}

/// Declares a `QUERY` operation. See [`macro@get`] for the syntax.
///
/// Requires the `openapi32` feature: `QUERY` has no Path Item field before
/// OpenAPI 3.2.
///
/// RFC 10008 makes the request content and its media type the query, so the
/// handler takes a required body, such as `Json<T>`: building a router refuses
/// a `QUERY` operation whose `requestBody` is absent or optional, which an
/// `Option` body would make it. A request naming no media type is a 400
/// before the handler runs.
///
/// ```ignore
/// #[kynos::query("/users")]
/// async fn search(Json(filter): Json<UserFilter>) -> Json<Vec<User>> {
///     todo!()
/// }
/// ```
#[cfg(feature = "openapi32")]
#[proc_macro_attribute]
pub fn query(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand("QUERY", attribute, item)
}

/// Declares an operation whose method is an argument rather than the
/// attribute's name.
///
/// Every method it accepts also has a per-method attribute such as
/// [`get`](macro@get), which is the usual spelling.
///
/// ```ignore
/// #[kynos::operation(method = "GET", path = "/files/{id}")]
/// async fn file(Path(id): Path<FileId>) -> Result<Json<File>, ApiError> {
///     todo!()
/// }
/// ```
///
/// `method` is one the router can mount: one of the eight OpenAPI 3.1 names,
/// or `QUERY` under the `openapi32` feature, spelled exactly so, since method
/// names are case-sensitive. Any other method is a compile error; a method
/// outside these has no Path Item field and nothing to route it to.
#[proc_macro_attribute]
pub fn operation(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::expand_generic(attribute, item)
}

/// Declares that an operation takes no guard on purpose.
///
/// A group whose operations take a guard refuses to build around one that
/// takes none, since a forgotten guard argument compiles and is served to
/// anyone. An operation meant to be reached without a credential, such as the
/// one issuing it, says so here:
///
/// ```ignore
/// /// Exchange a password for a session token.
/// #[kynos::post("/sessions")]
/// #[kynos::public]
/// async fn create_session(Json(login): Json<Login>) -> Result<Json<Session>, LoginError> {
///     todo!()
/// }
/// ```
///
/// It goes beside a route attribute, above or below it, and takes no
/// arguments. It changes nothing on the wire or in the description, and on a
/// handler taking a guard it is a compile error, since `MaybeAuth` is how a
/// guarded operation admits anonymous callers. `EndpointBuilder::public` is
/// the builder's spelling.
#[proc_macro_attribute]
pub fn public(attribute: TokenStream, item: TokenStream) -> TokenStream {
    route::attrs::expand_public(&attribute.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Collects operations for mounting.
///
/// Operations sharing a path are merged into one Path Item, so `routes![list,
/// create]` on `/users` produces a single entry with `get` and `post`.
///
/// ```ignore
/// Router::new().mount(routes![users::list, users::create, users::get]);
/// ```
///
/// It takes any number of operations, so one list holds a whole service's.
///
/// `.intercept(..)` after an operation scopes an interceptor to that operation
/// alone, as `EndpointBuilder::intercept` does: the first call is the
/// outermost, and every enclosing scope wraps it. One resource's operations
/// can then differ in limits and still be mounted together, and a `Group`
/// they are mounted into keeps the same type whatever they hold.
///
/// ```ignore
/// routes![users::list, users::create.intercept(BodySize::new(64 * 1024))]
/// ```
///
/// No other builder method is accepted; what else describes an operation is
/// the route attribute's to declare.
///
/// It expands to a tuple, whose type no function can name. A module that hands
/// its operations out collects them with `Endpoints::from_routes`, which keeps
/// the interceptors each one carries in its type:
///
/// ```ignore
/// pub fn routes() -> Endpoints<App, kynos::stack![BodySize]> {
///     Endpoints::from_routes(routes![users::list, users::create.intercept(BodySize::new(64 * 1024))])
/// }
/// ```
#[proc_macro]
pub fn routes(input: TokenStream) -> TokenStream {
    route::routes::expand_routes(input)
}

/// A path template validated at compile time.
///
/// ```ignore
/// let template = path!("/users/{id}");
/// ```
///
/// Rejects a template that does not start with `/`, has unbalanced braces,
/// repeats a variable, or carries a query string — none of which are legal as
/// a Paths key.
#[proc_macro]
pub fn path(input: TokenStream) -> TokenStream {
    route::path::expand_path(input)
}

/// Compiles a directory into the binary as a described asset set.
///
/// ```ignore
/// kynos::assets! {
///     /// The built single-page app.
///     pub struct Site;
///     dir = "dist",
///     exclude = [".map"],
///     warn_over = "4MiB",
/// }
/// ```
///
/// `dir` resolves against `CARGO_MANIFEST_DIR`. Every file becomes an
/// `include_bytes!`, so changing one rebuilds the crate; *adding* or *removing*
/// one does not, which a `cargo::rerun-if-changed` line in `build.rs` closes.
///
/// A file whose name no path template can express is a compile error naming it.
/// Dotfiles and symlinks are skipped, keeping `.git` out of the binary and the
/// set inside its own directory.
///
/// An embedded set past 2 MiB emits a compiler warning at the `dir` literal
/// (an error under `-D warnings`). Raise the threshold with
/// `warn_over = "8MiB"`, or turn it off with `warn_over = "none"`.
#[cfg(feature = "assets")]
#[proc_macro]
pub fn assets(item: TokenStream) -> TokenStream {
    derive::run(item, assets::expand_inner)
}

/// Describes a type as JSON Schema.
///
/// Reads the serde attributes already on the type — `rename_all`,
/// `rename_all_fields`, `skip`, `flatten`, `alias`, `tag`, `content`,
/// `transparent`, `deny_unknown_fields` — so the schema and the wire form come
/// from one declaration. A named field or variant is named as serde names it:
/// its `rename`, each side where the rename is split, otherwise its identifier
/// without a raw identifier's `r#` under `rename_all`, whose split form is read
/// where its two sides agree. A struct variant's field takes the variant's own
/// `rename_all` there, else the enum's `rename_all_fields`, and never the
/// enum's `rename_all`, which names variants alone. A named
/// field serde reads under an `alias` is a property under each name it reads,
/// present under exactly one where it is required and under at most one
/// otherwise, since serde refuses a document naming two. A
/// variant serde reads under an `alias` is named under each name it reads: in
/// the `enum` of an all-unit enum, in the `enum` a tag or an externally tagged
/// unit variant then is in place of a `const`, and as a property of an
/// externally tagged object branch, present under exactly one. A name two
/// variants claim is named under the first alone, the one serde reads it as.
/// Under `deny_unknown_fields`, every object serde then refuses unknown keys in is
/// closed: a struct, each struct variant's fields, and an adjacently tagged
/// branch. The derive uses `additionalProperties: false`, or
/// `unevaluatedProperties: false` where the object carries an `allOf`, which a
/// flattened field composes members through and an aliased field bounds its
/// names in. An externally tagged branch that is an object admits
/// only its variant key, with or without the attribute, since serde reads it as
/// exactly one entry. A shape that closes does not implement `Flatten`, and
/// neither does any externally tagged enum. A flattened field of an object the
/// attribute closes is also bounded by the narrower `ClosedFlatten`, below. A
/// field is left out of `required` when it is an `Option`, carries
/// `#[serde(default)]`, or belongs to a struct carrying
/// `#[serde(default)]`, because the wire form then allows it to be absent both
/// ways. A named field serde reads and never writes, `skip_serializing` alone,
/// is described under that same rule, and one serde writes and never reads,
/// `skip_deserializing` alone, is left out. In an object serde writes,
/// `skip_serializing_if` on a field serde reads is accepted only alongside an
/// `Option` or a `#[serde(default)]`, or on a flattened `#[schema(open)]` map,
/// which serde reads absent as empty and `required` never lists. A field of a
/// variant serde never writes, `skip_serializing` on the variant, is only read,
/// so it may carry `skip_serializing_if` without any of them. A `transparent`
/// struct is described by the one field serde writes and reads through, or the
/// single field of the one direction serde can derive for it,
/// keeps its own component name, as a newtype does, and carries that field's
/// constraints. A named struct's `tag` is one more required property, whose
/// `const` is the struct's serde name: its container `rename`, the serialize
/// side where the rename is split, otherwise its identifier, which `rename_all`
/// does not reach. It carries no `discriminator`, a struct having no branches
/// to tell apart, and a `transparent` struct writes no tag. A type whose
/// schema names a tag, an internally or adjacently tagged enum or a tagged
/// named struct, also implements
/// [`SerdeTagged`](https://docs.rs/kynos/latest/kynos/schema/trait.SerdeTagged.html),
/// carrying the same names. A tuple is the
/// array of the members serde does not skip both ways, and a newtype variant
/// whose member serde skips is the unit variant serde writes, provided serde
/// also reads it back. A newtype, and each
/// described member of a tuple, tuple variant or newtype variant, carries its
/// constraints, prose and `#[deprecated]` as a named field does. A variant
/// serde skips both ways is described nowhere, and one serde reads and never
/// writes is described as serde reads it, under its prose and `#[deprecated]`.
/// A `#[serde(field_identifier)]` or `#[serde(variant_identifier)]` enum's
/// variants are all described whatever they skip, since serde's identifier
/// visitor reads every declared variant.
/// A tagged enum left with no variant to describe is a compile error, since
/// its `oneOf` would hold no branch; without a tag it is the empty `enum`,
/// which no value satisfies.
///
/// Constraints go on fields, named or unnamed, and the grammar is exactly the
/// keys of
/// [`Constraints`](https://docs.rs/kynos/latest/kynos/schema/constraints/struct.Constraints.html):
/// `minimum`, `maximum`, `exclusive_minimum`, `exclusive_maximum`,
/// `multiple_of`, `min_length`, `max_length`, `pattern`, `min_items`,
/// `max_items`, the `unique_items` flag, `min_properties`, `max_properties`,
/// `content_encoding` and `content_media_type`. Bar the last two, they become
/// JSON Schema assertions *and* the parser's checks: the derive generates
/// `Schema::check_constraints`, which every input decoding a `Schema` type
/// runs on the value it decoded, refusing a broken bound by naming the member
/// by JSON Pointer — `docs/schema.md` lists the inputs and their statuses. A
/// member serde also reads under an `alias` is named by the object holding
/// it, and a member serde fills from a `default` is admitted with a broken
/// bound only where the value it would be filled with breaks the same bounds.
/// A bound on a type of another kind — `max_length` on a number — is a compile
/// error, and a derived newtype takes its member's kinds, so
/// `#[schema(max_length = 8)] label: Label` bounds the string `Label` wraps.
///
/// `items(...)` and `values(...)` list the same constraints for each item of
/// an array or each value of a map, so
/// `#[schema(max_items = 32, items(max_length = 128))] labels: Vec<String>`
/// bounds the list and every label in it without a newtype. They are emitted
/// under `items` and `additionalProperties`, and checked on each item at its
/// index and on each value under its key; they nest, and a flattened field
/// takes neither `values(...)` nor a property count, since the object it is
/// written into is its parent's.
///
/// A numeric bound or a count takes a literal or a `const` expression of a
/// primitive number, such as `max_items = MAX_BATCH` or `maximum = i32::MAX`,
/// so a limit enforced elsewhere is described as itself rather than as a copy.
/// The expression is evaluated in a `const` item, where a NaN or infinite
/// bound, or a count below 0 or past `u64::MAX`, fails to compile; being an
/// item, it cannot name `Self` or a generic parameter.
///
/// `format` is **not** among them: it follows from the type, so a `String`
/// annotated as a UUID is a compile error naming the remedy — `uuid::Uuid`,
/// one of the date, time or decimal types behind their features, or a newtype
/// with its own `Schema`.
///
/// `pattern` needs `kynos`'s `pattern` feature, which compiles in the regular
/// expression engine that enforces it, and is refused without it. It is an
/// ECMA-262 regular expression, as JSON Schema reads it, unanchored unless it
/// says otherwise. The derive translates it to the engine's dialect, keeping
/// `\d`, `\w` and `\b` ASCII as ECMA-262 does, and refuses at compile time a
/// pattern the engine cannot run — a lookaround or a backreference — or one
/// the two dialects read apart, such as `(?i)` or `\A`.
///
/// `content_encoding` and `content_media_type` describe a string carrying
/// encoded content, such as a file sent as base64 inside a JSON body, as
/// `contentEncoding` and `contentMediaType`. JSON Schema makes both
/// annotations, so nothing checks the value against them; they are held to a
/// `Textual` field as a length bound is. The encoding is one of `base16`,
/// `base32`, `base32hex`, `base64`, `base64url` and `quoted-printable`, and
/// the media type is an RFC 9110 `media-type`; anything else is refused.
///
/// ```ignore
/// #[derive(kynos::Schema, serde::Deserialize)]
/// struct AddTorrent {
///     #[schema(content_encoding = "base64", content_media_type = "application/x-bittorrent")]
///     metainfo: String,
/// }
/// ```
///
/// `open`, `as` and `via` are the members of `#[schema(...)]` that are not
/// constraints. `open` goes on a `#[serde(flatten)]` field to say that the
/// object admits members nothing names. The
/// field's type must implement
/// [`OpenMap`](https://docs.rs/kynos/latest/kynos/schema/flatten/trait.OpenMap.html)
/// — a `HashMap`, a `BTreeMap` or an `Unchecked` over a map, not a type that
/// refers to one — and a key type's `propertyNames` does not survive it.
///
/// `as = T` describes a field of type `F` as `T`, for an `F` whose own
/// `Serialize` and `Deserialize` carry `T`'s form: its schema is `T`'s, under
/// the field's bounds, and its check converts the value through
/// `T: From<&F>`, then holds that `T` to the field's bounds and to `T`'s own.
/// Where the orphan rule forbids that impl, as for a foreign `F` described as
/// `String`, `via = path` names any function `fn(&F) -> T` to convert through
/// instead; `via` is refused without an `as` and twice on one field.
/// Whether the field is required is still `F`'s. A newtype over such a member
/// takes no kind from it, and `as` is refused on a flattened field, on an
/// internally tagged newtype variant's payload, on a `PhantomData` and twice
/// on one field. The parameter derives describe a
/// field by its own type, the one `FromStr` reads, and ignore both keys.
///
/// ```ignore
/// /// Twenty bytes, which serde writes as forty hex digits.
/// struct InfoHash([u8; 20]);
///
/// impl From<&InfoHash> for String {
///     fn from(hash: &InfoHash) -> Self {
///         hash.0.iter().map(|byte| format!("{byte:02x}")).collect()
///     }
/// }
///
/// #[derive(kynos::Schema)]
/// struct InfoHashHex(#[schema(as = String, min_length = 40, max_length = 40)] InfoHash);
/// ```
///
/// A broken bound answers with an `about:blank` problem unless the type names
/// its own with `#[schema(constraint_problem = ...)]` on the type itself,
/// which sets `Schema::CONSTRAINT_PROBLEM`: the type a body, a `QueryString`
/// or a parameter field decodes into answers with it — its `type`, and the
/// title, status and detail it names. The value is any expression of type
/// `kynos::schema::constraints::ConstraintProblem`, typically a `const` from
/// the application's problem catalogue. It is taken once. Beside `string`,
/// below, it is the only key a type's `#[schema(...)]` takes; any other bound
/// written on the type is refused, since it goes on the field whose value it
/// holds.
///
/// ```ignore
/// mod problems {
///     use kynos::schema::constraints::{ConstraintDetail, ConstraintProblem};
///
///     pub const VALIDATION_FAILED: ConstraintProblem =
///         ConstraintProblem::of_type("https://errors.example.com/validation-failed")
///             .titled("The request is invalid")
///             .unprocessable()
///             .with_detail(ConstraintDetail::FirstFailure);
/// }
///
/// #[derive(kynos::Schema, serde::Deserialize)]
/// #[schema(constraint_problem = problems::VALIDATION_FAILED)]
/// struct NewTorrent {
///     #[schema(max_length = 2048)]
///     magnet: String,
/// }
/// ```
///
/// `#[schema(string)]` on the type describes it as the one string its
/// `Display` writes and its `FromStr` reads, such as an identifier wrapping a
/// structured value: `type: string` under the type's prose and component name,
/// whatever it declares. It requires both traits, reported at the key. Beside
/// it, the type's `#[schema(...)]` takes the text's `min_length`, `max_length`,
/// `pattern`, `content_encoding` and `content_media_type`, under the field
/// grammar's rules, and `examples("...", ...)`. The bounds are described and
/// checked on the text `Display` writes for the decoded value, so a `FromStr`
/// that normalizes is bounded on what it normalizes to. An example `FromStr`
/// refuses, or whose value breaks the bounds, is a `StringExample` violation
/// located at it, so the router refuses to build rather than mislead a reader.
/// `format = "..."` names the format the text is in, such as `uuid`: refused on
/// a field, whose type makes that claim, it is the type's own claim here,
/// which its `FromStr` enforces, and any non-empty name is taken, as JSON
/// Schema allows a format it does not define. No member is
/// described, so a member's `#[schema(...)]`, a type or const parameter, and a
/// derived kind are not either.
///
/// ```ignore
/// /// A title reference, `<provider>:<id>`.
/// #[derive(kynos::Schema, kynos::ParamValue, serde::Serialize, serde::Deserialize)]
/// #[schema(string, min_length = 3, examples("tmdb:550"))]
/// #[serde(into = "String", try_from = "String")]
/// struct TitleRef(MediaId); // with `FromStr`, `Display` and both conversions
/// ```
///
/// serde must carry the type as that string. A `#[serde(...)]` attribute
/// anywhere on the type belongs to a serde derive, which writes the
/// declaration unless the type converts through the text, so it is refused
/// unless the type carries `into = "String"` and `from` or `try_from =
/// "String"`; `transparent`, and a conversion through any other type, are
/// refused outright. `Serialize` and `Deserialize` written by hand, through
/// `serializer.collect_str(self)` and `FromStr`, need no attribute. A serde
/// derive carrying no attribute at all is invisible to this derive, since Rust
/// hands a derive its item without the `#[derive(...)]` attributes before it,
/// and writes a newtype as its member and any other struct as an object. So
/// each example is also put through the type's own serde where it has it:
/// `Serialize` must write the value `FromStr` reads as the JSON string its
/// `Display` writes, and `Deserialize` must read the example as a JSON
/// string, or the example is a `StringExample` violation. A type listing no
/// example has nothing to put through serde, so list one. A parameter group's
/// derive refuses `string`.
///
/// A concrete type takes its identifier as its component name, and a field
/// referring back to it is a `$ref`. A generic type's instantiation takes its
/// identifier joined by `_` to each type argument's component name and each
/// const argument's value, so `Page<User>` is `Page_User` and `Batch<User, 2>`
/// is `Batch_User_2`, and is inlined where a type argument has none, as
/// `Page<u64>`'s does; see `kynos::schema::instantiation_name`. Which one the
/// derive cannot see, so a generic type naming itself — by its identifier or
/// as `Self` — in a member its schema describes is a compile error: inlined,
/// its description would never end. Make the recursive type concrete,
/// or implement `Schema` by hand returning a `name()`. Named instantiations
/// reaching each other are `$ref`s to each other; inlined ones are past what
/// the derive sees, and building the document panics naming the type rather
/// than overflowing the stack.
///
/// # Rejected, because serde and the schema would disagree
///
/// - `#[serde(with = ...)]`, `serialize_with`, `deserialize_with` on a field or
///   a variant the schema describes, whose wire form then no longer follows
///   from the Rust type. Give the
///   value a newtype whose own `Serialize`, `Deserialize` and `Schema` agree on
///   that form instead. Exempt, being in no schema, are a named field serde
///   never reads, a variant serde skips both ways and its fields, and a member
///   of a tuple struct, tuple variant or newtype variant serde skips both ways;
///   a newtype struct's member never is, since serde writes it through the
///   function whatever it skips. A flattened `PhantomData` serde reads is in no
///   schema and still refused, since serde hands the function the parent object
///   to write members into and read members from. Where serde never writes (a
///   variant carrying `skip_serializing`, its fields, and a named field carrying
///   `skip_serializing` alone) only `with` and `deserialize_with` are refused. A
///   `transparent` struct is checked only on the field serde picks in each
///   direction: `with` and `serialize_with` on the one field it writes through,
///   `with` and `deserialize_with` on the one field it reads through, and
///   nothing for a direction with no single candidate, since serde then refuses
///   that direction's derive. `#[schema(as = T)]` does not lift the refusal:
///   its check converts through `From`, which says nothing of what serde's
///   function writes.
/// - `#[serde(untagged)]` enums. `anyOf` with no discriminator is ambiguous to
///   decode, and the tie-break is inexpressible. Use an internally or
///   adjacently tagged enum, which becomes a `discriminator`. The same holds for
///   one untagged variant serde reads or writes: it goes on the wire as its bare
///   payload, tried only after every tagged variant fails. On a variant serde
///   skips both ways it is in no schema, and is accepted.
/// - `#[serde(flatten)]` onto a field whose schema names none of its members,
///   which a map's does not: composed into the parent's `allOf`, the map's
///   *value* schema would apply to the properties the parent declared itself.
///   Refused by a
///   [`Flatten`](https://docs.rs/kynos/latest/kynos/schema/flatten/trait.Flatten.html)
///   bound the expansion asserts per flattened field. `#[schema(open)]` on that
///   field keeps the map, whose values become the parent's
///   `unevaluatedProperties`. The same bound holds the
///   payload of an internally tagged enum's newtype variant, which is composed
///   beside the tag in an `allOf` the same way.
/// - A `#[serde(other)]` catch-all on a variant serde reads, which only 3.2's
///   `defaultMapping` could describe and the derive does not emit. On a variant
///   serde skips both ways it catches nothing, and is accepted. A
///   `#[serde(field_identifier)]` enum whose last variant is a newtype or
///   carries `#[serde(other)]` is refused whatever that variant skips, since
///   serde reads every identifier the enum does not name as it.
/// - `skip_serializing_if` on a non-`Option` field with no `#[serde(default)]`
///   on the field or its struct, and `#[serde(skip_serializing)]` alone on such
///   a field. serde may leave the field out of what it writes but still
///   requires it on read, so no `required` list is true in both directions.
///   Add `#[serde(default)]` beside it or on the struct. Exempt are a field
///   serde never reads and a flattened `PhantomData`, both in no schema, any
///   field of a variant serde never writes, which serde only reads, and any
///   field of a `transparent` struct, which has no `required` list. Any other
///   flattened field is decided by `#[schema(open)]` alone, since serde
///   ignores any default on it: an open map is exempt, and anything else is
///   refused.
/// - `#[serde(into = ...)]`, `from` or `try_from` on the type itself, struct or
///   enum. serde then writes or reads the type they name, which the declared
///   fields or variants no longer predict. Implement `Schema` by hand, describing
///   the type serde converts through, or add `#[schema(string)]` where that
///   type is `String`. `#[serde(remote = ...)]` is accepted, since its fields
///   mirror the type it names.
/// - `#[serde(transparent)]` on a struct serde writes through one field and
///   reads through another. serde writes through the field without `skip` or
///   `skip_serializing` and reads through the field without `skip`,
///   `skip_deserializing` or a field-level `default`; where each direction picks
///   a single field, the two must be the same. A struct where only one direction
///   picks a single field is described by it, since serde refuses the other
///   derive itself. Mark every other field `#[serde(skip)]`.
/// - `#[serde(skip_serializing)]` or `skip_deserializing` alone on a member of a
///   tuple struct, a tuple variant or a newtype variant, or `skip_serializing_if`
///   on a tuple member other than the last one under a `#[serde(default)]` on it
///   or its struct. A position, or a variant's payload, is there or not as a
///   whole, so serde would write one shape and read another. `#[serde(skip)]`
///   leaves the member out both ways; a newtype struct is exempt, since serde
///   ignores all three there, and so are a newtype variant's
///   `skip_serializing_if` and a `transparent` struct, which is not an array.
///   Inside a variant serde never writes, `skip_serializing` on the variant,
///   serde only reads the members, so there only a lone `skip_deserializing`
///   is refused; a variant serde skips both ways is in no schema.
/// - `#[serde(skip)]` on the only member of an adjacently tagged newtype variant,
///   unless that member is an `Option`. serde writes the variant as its tag
///   alone but reads it only with its content, so no one schema is true of
///   both. Make the member an `Option`, or skip the whole variant.
/// - `#[serde(skip_deserializing)]` alone on a variant. serde writes the variant
///   and refuses to read it back, so a closed `oneOf` or `enum` listing it
///   describes a request serde refuses, and one leaving it out describes a
///   response serde writes. `#[serde(skip)]` leaves the variant out both ways.
///   `skip_serializing` alone on a variant is accepted, since every variant serde
///   writes is one it reads. In a `#[serde(field_identifier)]` or
///   `#[serde(variant_identifier)]` enum it is accepted and the variant
///   described, since serde reads every variant of one and never writes it.
/// - `#[serde(skip_deserializing)]` without `skip_serializing` on a named field
///   of an object that `deny_unknown_fields` closes, or beside a
///   `#[schema(open)]` flattened field whose type does not implement
///   [`AdmitsAny`](https://docs.rs/kynos/latest/kynos/schema/flatten/trait.AdmitsAny.html),
///   which a map, whose value schema is hoisted, does not unless its values are
///   `Unchecked`, and an `Unchecked` map does. serde writes the field and never
///   reads it, so the schema leaves it out, and the object then refuses what
///   serde writes of it: through being closed, or through the value schema a
///   map hoists as `unevaluatedProperties`. `#[serde(skip)]` leaves the field
///   out both ways. For the same reason a
///   struct, or an internally tagged enum whose struct variant serde writes,
///   holding such a field does not implement `Flatten`.
/// - A flattened `#[schema(open)]` field beside `#[serde(deny_unknown_fields)]`.
///   serde refuses every key the object's fields do not name before the map
///   sees it, so it reads the map empty and writes members it would refuse to
///   read back. Drop one of the two.
/// - A flattened internally tagged enum, or a flattened struct holding a
///   flattened field serde reads or carrying a container `#[serde(tag)]`, in
///   an object `deny_unknown_fields` closes. serde never marks such a type's
///   keys as taken, so the object refuses every document the type writes.
///   Refused by a
///   [`ClosedFlatten`](https://docs.rs/kynos/latest/kynos/schema/flatten/trait.ClosedFlatten.html)
///   bound the expansion asserts per flattened field of a closed object beside
///   `Flatten`, which the derive implements for a struct with no flattened
///   field serde reads and no container tag, and for an adjacently tagged
///   enum. Flatten one of those instead, or drop `deny_unknown_fields`.
/// - A variant whose own name, after `rename` and `rename_all`, an earlier
///   variant also reads, by its own name or an `alias`. serde reads a name as
///   the first variant claiming it, so the later variant goes on the wire under
///   a name that reads back as the earlier one. An `alias` an earlier variant
///   already claims is accepted and named under that variant alone, since serde
///   never reads it as the later one. So is a `field_identifier` or
///   `variant_identifier` enum's later variant, since serde never writes it.
/// - A container `tag` on a struct carrying `deny_unknown_fields`. serde writes
///   the tag beside the fields and never reads it back as one of them, so the
///   closed struct refuses every document it writes. Drop
///   `deny_unknown_fields`, or drop the tag and declare it as a field. A
///   `transparent` struct writes no tag, and is accepted.
/// - A named field serde writes or reads under the name of its struct's own
///   container `tag`, as its wire name or an `alias`. serde writes the key
///   twice and reads the tag's value back as the field. Rename the field or the
///   tag, or skip the field both ways; one serde skips in the direction it
///   would collide in is accepted. A flattened field's own name is never
///   written, so it is accepted too, but the keys its type writes are not
///   checked: one named as the tag gets a schema serde's document does not
///   meet.
/// - A split `rename(serialize = ..., deserialize = ...)` whose two sides differ
///   on a named field or a variant serde both writes and reads, unless serde
///   also reads the written side as an `alias` of that member. Otherwise serde
///   writes the member under a name it never reads back, so no one schema is
///   true in both directions. Give both sides one name. A member serde uses
///   one way is named by that side: a field it skips in either direction, any
///   field of a variant it never writes, and a variant it only reads, as is
///   every variant of a `field_identifier` or `variant_identifier` enum.
/// - A split container `rename_all(serialize = ..., deserialize = ...)` whose
///   two sides differ, or which names one side only. A struct variant serde
///   both writes and reads is judged the same way by the sides it resolves,
///   each side its own `rename_all` leaves taking the enum's
///   `rename_all_fields`, as serde fills it: where those sides differ, the
///   enum's `rename_all_fields` is refused if the variant leaves it a side, and
///   the variant's own `rename_all` otherwise. A split `rename_all_fields` is
///   so judged per variant, and is accepted where every such variant resolves
///   both sides to one style. The style names a member serde both writes and
///   reads, so no one schema is true in both directions. Say which with the
///   same key's single form: `rename_all = "..."` for a container's or a
///   variant's `rename_all`, and `rename_all_fields = "..."` for an enum's
///   `rename_all_fields`. Sides that agree are read as that one style. A
///   variant serde only reads names its fields by the deserialize side of its
///   own rule, else of `rename_all_fields`; one it skips both ways is in no
///   schema, and a unit or tuple variant's own rule names no field. A
///   `field_identifier` or `variant_identifier` enum's container rule is not
///   refused: serde only reads the enum, so its deserialize side names every
///   variant.
/// - A parameter group's `#[param(flatten)]` on a field serde reads nested,
///   lacking serde's own `flatten`, and its `#[param(default = ...)]` on a
///   field serde requires, lacking serde's own `default` on the field or its
///   struct, where the group implements `DeserializeOwned`: `Query<T>` would
///   read the group one way and `QueryString<T>`, which this derive
///   describes, another. Say each to serde too; serde's default names a
///   function, so returning the same value is the application's to keep. A
///   group with no serde, which no `QueryString<T>` reads, and a generic one
///   are not refused.
#[proc_macro_derive(Schema, attributes(schema))]
pub fn derive_schema(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::schema::expand_inner)
}

/// Names one instantiation of a generic `Schema` type, in place of the
/// component name its arguments mangle.
///
/// ```ignore
/// #[derive(Schema, Serialize)]
/// pub struct Page<T> {
///     pub items: Vec<T>,
///     pub next_cursor: Option<String>,
/// }
///
/// kynos::name_instantiation! {
///     /// One page of torrents, ordered by infohash.
///     pub TorrentPage = Page<TorrentSummary>;
///     pub PlanPage = Page<Plan>;
/// }
///
/// Router::new()
///     .name_instantiation::<TorrentPage>()
///     .name_instantiation::<PlanPage>()
/// ```
///
/// Each entry is a type alias, written as declared, and an implementation of
/// `kynos::schema::NamedInstantiation` for it: `Page<TorrentSummary>` is then
/// published as `TorrentPage`, not `Page_TorrentSummary`, wherever it is used,
/// once `Router::name_instantiation` registers it. The alias's doc comment
/// becomes the component's `description`, in place of the generic type's own.
///
/// Refuses an alias with generic parameters, which names no one instantiation;
/// any attribute but a doc comment; and an identifier outside ASCII, which no
/// component name can spell. Naming one instantiation twice is the
/// conflicting-implementation error coherence raises.
#[proc_macro]
pub fn name_instantiation(item: TokenStream) -> TokenStream {
    derive::run(item, derive::schema::instantiation::expand_inner)
}

/// Maps an error type to RFC 9457 problem details.
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, ApiError)]
/// #[problem(base = "https://errors.example.com/")]
/// enum StoreError {
///     #[error("no user with id {id}")]
///     #[problem(status = 404, title = "User not found")]
///     NotFound {
///         #[problem(extension)]
///         id: UserId,
///         trace: String,
///     },
///
///     #[error("that email is already registered")]
///     #[problem(status = 409)]
///     EmailTaken,
/// }
/// ```
///
/// `status` is required on every variant and must be between 400 and 599. A
/// struct declares its one status on the type instead; `base` always belongs on
/// the type, since it is the prefix every variant's type URI shares. It is a
/// string literal or, where several types share one prefix, a path to a
/// `const` of type `&str`: `#[problem(base = crate::PROBLEM_BASE)]`. A crate
/// publishing under one prefix declares it once with `kynos::problem_base!`,
/// and each type opts in with `#[problem(base = default)]`, which is a compile
/// error at `default` in a crate declaring none. A type without `base` stays
/// at `about:blank`.
///
/// Under `base`, a variant, or a struct, publishes its kebab-cased name, a raw
/// identifier's `r#` dropped, or the `slug` it names, so two failures can share
/// one type URI without either restating the prefix:
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, ApiError)]
/// #[error("this post was removed")]
/// #[problem(base = PROBLEM_BASE, slug = "removed", status = 409, title = "Removed")]
/// struct RemovedConflict;
/// ```
///
/// A `slug` is joined verbatim, as `kynos::problem_type!` joins one, so it is
/// written in URI path characters, percent-encoded, as `/`-separated segments
/// none of which is empty or a dot segment, since `base` carries the separator
/// and a client resolving `.` or `..` reads another URI. Beside `type`, which names
/// the whole URI, on an enum rather than its variants, or on a type with no
/// `base` to hang it under, it is a compile error rather than dropped. The
/// kebab-cased name is held to the same rule, so a non-ASCII name needs a
/// `slug`.
///
/// The error's `Display` supplies each problem's `detail`, so `thiserror`'s `#[error("...")]` is the sentence an API consumer receives.
/// A type declaring a failure of its own without a `Display` is rejected at
/// the derive; one whose every variant is transparent reads none.
///
/// With the `trace` feature, a failure declaring a 5xx is logged as it is
/// turned into a response: one `ERROR` event on the `kynos::error` target with
/// its `status`, `problem_type` and, where the type is a `std::error::Error`,
/// its `source()` chain, which `detail` never carries. A 4xx logs nothing. A
/// transparent variant logs nothing itself: its held error is logged only
/// where it is a derived `ApiError`, so a built-in refusal or a hand-written
/// `ShortCircuit` held that way is sent unlogged.
///
/// A field is published as an extension member only when it says
/// `#[problem(extension)]`, so error-site context stays off the wire by
/// default. Its type is sent through `Serialize` and declared by its `Schema`,
/// which follows the same serde attributes, so the two cannot drift; it is
/// required on its failure's branch. An `Option<T>` member is sent only when
/// it holds a value, so it is declared by `T` and optional. A field named, raw
/// prefix aside, like a member RFC 9457 defines is refused. A member whose
/// `Serialize` fails answers 500 in place of its problem, as a JSON body that
/// cannot be serialized does.
///
/// A member whose value the failure itself determines is not a field: the
/// variant, or a struct, names it as `extension(name = value)`, the value a
/// literal or the path to a `const` whose type is `Serialize`:
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, ApiError)]
/// enum SessionRejection {
///     #[error("no such upload session")]
///     #[problem(status = 404, extension(code = "error.upload.session_not_found"))]
///     SessionNotFound,
/// }
/// ```
///
/// It is sent on every occurrence, and declared as a JSON Schema `const` of
/// that value, required; failures sharing one type URI declare the values
/// they send as one `enum`. A name RFC 9457 defines, or one a field of the
/// same failure is published under, is refused.
///
/// A header only one failure sends lives on that failure: one field of a
/// variant, or of a struct, may say `#[problem(headers)]`, its type a header
/// group deriving `HeaderParams`:
///
/// ```ignore
/// #[derive(HeaderParams)]
/// struct RetryAfter {
///     #[header(rename = "Retry-After")]
///     retry_after: u64,
/// }
///
/// #[derive(Debug, thiserror::Error, ApiError)]
/// enum CreateSessionError {
///     #[error("too many sessions")]
///     #[problem(status = 429)]
///     Throttled {
///         #[problem(headers)]
///         retry: RetryAfter,
///     },
///
///     #[error("that session already exists")]
///     #[problem(status = 409)]
///     Exists,
/// }
/// ```
///
/// The group is written onto that failure's response and declared under its
/// status alone, required only where every failure answering with that status
/// sends it. `WithHeaders` stays for a group every status sends.
///
/// `Retry-After` is the delay itself: one field may say
/// `#[problem(retry_after)]`, its type a `Duration`, or an `Option<Duration>`
/// sent only when it holds one:
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, ApiError)]
/// enum LoginError {
///     #[error("{detail}")]
///     #[problem(status = 429, title = "Too many login attempts")]
///     Throttled {
///         detail: &'static str,
///         #[problem(retry_after)]
///         wait: Duration,
///     },
/// }
/// ```
///
/// It is sent and declared as `kynos::http::retry_after::RetryAfter` is, as
/// Kynos's own 429s and 503s send it: whole seconds rounded up, described as a
/// string. It joins the failure's `headers` group, which may then not name
/// `Retry-After` itself.
///
/// A variant holding one field of another `ApiError` type may answer as that
/// error instead of declaring a status, so failures many operations share are
/// declared once. `thiserror`'s `#[error(transparent)]` already says the
/// variant is what it holds, so it makes the variant transparent here too, as
/// `#[problem(transparent)]` does where no `#[error(transparent)]` is written:
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, ApiError)]
/// enum PauseError {
///     #[error(transparent)]
///     Lookup(#[from] LookupError),
///
///     #[error("the torrent is already paused")]
///     #[problem(status = 409)]
///     AlreadyPaused,
/// }
/// ```
///
/// A transparent variant's problem is the held error's, `detail` and
/// extension members included, its response is, header groups included, and
/// that type's statuses and responses join the enum's; a status both declare
/// is described once, naming every type that reaches it. It declares no
/// `status`, `title` or `type` of its own, publishes no `extension`, sends no
/// `headers` or `retry_after` of its own, and its field's type cannot name the
/// enum's generic
/// parameters, since the statuses are a `const`.
///
/// A status opts an `#[error(transparent)]` variant out: one declaring
/// `#[problem(status = ...)]` is a failure of its own, whose `detail` is its
/// field's `Display`, and may hold any error. A `title`, `type` or
/// `extension(...)` beside `#[error(transparent)]` without a status is
/// refused, since the held error's would replace it. A held type that is no
/// `ApiError` is reported as such, naming both ways out.
///
/// An enum of held errors alone says `#[problem(transparent)]` once, on the
/// enum, and needs no `thiserror`: every variant is transparent, and the
/// derive implements `Display` delegating to the error each holds, and
/// `std::error::Error` whose `source` is that error's own, as `thiserror`'s
/// `#[error(transparent)]` would:
///
/// ```ignore
/// #[derive(Debug, ApiError)]
/// #[problem(transparent)]
/// enum AddItemError {
///     ListNotFound(ListNotFound),
///     Internal(Internal),
/// }
/// ```
///
/// The enum must then be `Debug` and each held error an `Error`; one that is
/// not, such as a refusal Kynos ships, is held by a variant marked
/// `transparent` instead. A variant saying `transparent` again or taking a
/// `variant_of`, and an `#[error(...)]`, which would implement `Display` and
/// `Error` a second time, are refused; an `Error` written by hand beside it
/// conflicts with the derive's. A struct has no variant to hand over, so takes
/// no `transparent`.
///
/// `from` beside a variant's `transparent`, or on a variant `#[error(transparent)]`
/// makes transparent, generates `From` the error it holds, so `?` carries that
/// error in; beside `transparent` on the enum, every variant's:
///
/// ```ignore
/// #[derive(Debug, ApiError)]
/// #[problem(transparent, from)]
/// enum AddItemError {
///     ListNotFound(ListNotFound),
///     Internal(Internal),
/// }
/// ```
///
/// It is refused on a variant that is not transparent, on an enum that is not
/// transparent whole, beside `thiserror`'s `#[from]`, which implements the
/// same `From`, and on two variants holding one type.
///
/// `include` marks the variant holding a shared `ApiError` enum, the failures
/// several operations answer with alike. It is transparent, and generates
/// `From` every error converting into the shared enum, so `?` carries in that
/// enum and each error its own `From`s build it from:
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, ApiError)]
/// enum ServerError {
///     #[error("the server failed")]
///     #[problem(status = 500)]
///     Internal,
///
///     #[error("the store is unreachable")]
///     #[problem(status = 503)]
///     Unavailable,
/// }
///
/// impl From<DbErr> for ServerError { /* ... */ }
///
/// #[derive(Debug, thiserror::Error, ApiError)]
/// enum RegisterError {
///     #[error("the name is taken")]
///     #[problem(status = 409)]
///     Conflict,
///
///     #[error(transparent)]
///     #[problem(include)]
///     Server(ServerError),
/// }
/// ```
///
/// A derive cannot add a variant, so the variant is written out, and matches
/// as `RegisterError::Server(ServerError::Unavailable)`. An enum includes one
/// shared enum, since two such `From`s overlap; `from` beside it, on it or on
/// its transparent enum, and `thiserror`'s `#[from]` on its field are refused,
/// as is a `from` variant holding the same type. A `From` of another type
/// beside it compiles where that type does not convert into the shared enum
/// and no other crate could make it: where the type is the crate's own, or the
/// shared enum is and no `include` nested in it holds a foreign type. A
/// `subset_of` listing the shared enum beside the enum including it, and a
/// `variant_of` the shared enum beside its `include`, overlap it too.
///
/// A status's description joins the `title` of every variant answering with
/// it, in declaration order. An enum writes its own with `describe`, which
/// leaves each variant's `title` on the wire and on its branch of the schema:
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, ApiError)]
/// #[problem(describe(403 = "The request's origin is not allowed"))]
/// enum OriginRejected {
///     #[error("cross-origin request rejected")]
///     #[problem(status = 403, title = "Cross-origin request rejected")]
///     CrossOrigin,
///
///     #[error("malformed Origin header")]
///     #[problem(status = 403, title = "Malformed Origin header")]
///     Malformed,
/// }
/// ```
///
/// It is what the whole enum says of the status, so it replaces what a
/// transparent variant's held error would join to it, and may describe a
/// status only that error answers with; a subset of the enum is described by
/// it too. Each status is written once and says something, and one no variant
/// answers with is refused, at the derive or, where only a held error could
/// answer with it, in a `const`. A struct has no `describe`: its `title` is its
/// status's description. Where another type on the same operation answers with
/// the status too, the two descriptions join, each saying what its own
/// failures mean.
///
/// An operation that fails only some of a derived enum's ways returns a
/// subset of it, so it declares no status it cannot send:
///
/// ```ignore
/// #[derive(Debug, ApiError)]
/// #[problem(subset_of = ChunkRejection)]
/// enum HeadRejection {
///     NotFound { id: ChunkId },
///     Unavailable(RetryAfter),
/// }
/// ```
///
/// Each variant names a variant of the wider enum and its fields, and the
/// derive generates `From<HeadRejection> for ChunkRejection` moving them
/// across, so a name, field or type the wider enum does not have is a compile
/// error. The subset answers by that conversion: its problem, `detail` from the
/// wider `Display`, and headers are the wider variant's, so no
/// `#[problem(...)]` is written below it and `subset_of` stands alone. It
/// declares only its variants' statuses, each described as the wider enum
/// describes the variants it keeps. The wider enum is a derived `ApiError`
/// enum, a subset included, and cannot name the subset's generic parameters.
///
/// A helper's failure shared by several operations' enums is a subset of
/// each: `#[problem(subset_of = (PutEntryError, LogPlaysError))]` generates
/// `From` into every enum listed, each once. It answers and is described as
/// the first, and each variant must answer with the same statuses in every
/// enum listed, which a `const` asserts, so where it is converted to cannot
/// change what it declares.
///
/// One variant shared with a wider enum, in an enum that also fails its own
/// ways, says `#[problem(variant_of = Wide::Variant)]`:
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, ApiError)]
/// enum UnfencedLookup {
///     #[error(transparent)]
///     Lookup(#[from] Lookup),
///
///     #[error("{detail}")]
///     #[problem(variant_of = ProfileProblem::ProfileUnavailable)]
///     ProfileUnavailable { detail: String, profile_status: ProfileStatus },
/// }
///
/// let narrowed = UnfencedLookup::try_from(ProfileProblem::vpn_down())?;
/// ```
///
/// The variant answers as the wider variant does, by building it from its
/// fields, matched by name or position, so its status, `type`, `title`,
/// `detail` (the wider `Display`), extension members and headers are that
/// variant's, and it is described as the wider enum describes it. It declares
/// nothing of its own, no `#[problem(...)]` sits on its fields, and the wider
/// enum is a derived `ApiError` enum that cannot name this one's generic
/// parameters. The derive generates `TryFrom<Wide> for Self`, with
/// `Error = Wide`, over every variant taken from `Wide` this way, handing any
/// other wider value back unchanged; two variants taking one wider variant
/// are refused.
///
/// The type URI each failure carries is published, so nothing retypes it. A
/// struct naming one, through `type` or `base`, implements
/// `kynos::error::problem::ProblemType` with it, for a test and an
/// interceptor's refusal alike:
///
/// ```ignore
/// assert_eq!(body["type"], QuotaExceeded::TYPE_URI.unwrap());
/// let limit = BodySize::new(MAX_BYTES).problem_type::<PayloadTooLarge>();
/// ```
///
/// A struct naming none sends `about:blank` and implements no `ProblemType`.
/// An enum has `const fn type_uri(&self) -> Option<&'static str>`: the
/// variant's URI, `about:blank` for one naming none, `None` for a transparent
/// variant, whose held error names it, and the wider variant's for a subset
/// or a `variant_of` variant. The derive owns both, so the URI has one
/// source: a hand-written `ProblemType` on a struct naming a `type` or
/// `base` conflicts with the derived impl, and an inherent `type_uri` on a
/// derived enum with the derived method. Delete the impl, or rename the
/// method.
///
/// Also emits the `IntoResponse` and `Responses` implementations, so the
/// statuses the error produces and the description advertises cannot diverge.
/// It is the only supported way to implement `IntoProblem`.
#[proc_macro_derive(ApiError, attributes(problem))]
pub fn derive_api_error(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::api_error::expand_inner)
}

/// Declares a closed set of responses, one variant per status.
///
/// ```ignore
/// #[derive(Reply)]
/// enum CreateReply {
///     #[reply(status = 201, description = "the user as stored")]
///     Created(User),
///
///     #[reply(status = 200, description = "an identical user already existed")]
///     AlreadyExists(User),
/// }
/// ```
///
/// For an operation with more than one success shape.
///
/// `status` is required on every variant and must be between 200 and 599: a 1xx
/// is an interim response, and a handler returns the final one. No two variants
/// may declare the same status, since the description keys a reply's variants
/// by status alone; [`ApiError`](macro@ApiError) allows it, its `detail`
/// telling two occurrences apart.
///
/// A variant's fields are its response body, so a variant holds either nothing,
/// for the empty body, or exactly one type describing the body. A variant at
/// 204, 205 or 304 holds nothing, since RFC 9110 gives those responses no
/// content.
///
/// A variant marked `response` holds a response instead of a body, for a
/// status that sends fields beside its content:
///
/// ```ignore
/// #[derive(Reply)]
/// enum PutReply {
///     #[reply(status = 201, response)]
///     Created(Created<Json<Entry>>),
///
///     #[reply(status = 200, description = "the entry was replaced")]
///     Replaced(Entry),
/// }
/// ```
///
/// The held type implements `IntoResponse` and `Responses`, as `Created<T>` and
/// `WithHeaders<T, H>` do, and is written as it writes itself under the
/// variant's status. A 4xx or 5xx it answers with is sent unchanged, and is
/// described under its own status; where a variant declares that status too,
/// its entry joins that variant's, so the status describes both. Its
/// entry at the variant's status, else its 200, describes the variant, with the
/// headers it declares; a `description` or doc comment replaces the one that
/// entry carries.
#[proc_macro_derive(Reply, attributes(reply))]
pub fn derive_reply(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::reply::expand_inner)
}

/// Makes a field-less enum or a newtype a `kynos::schema::ParamValue`,
/// emitting its `Display` and `FromStr`: an enum's from the variant names the
/// [`Schema`](macro@Schema) derive publishes, with its `UnitEnum` listing
/// them, and a newtype's through its field.
///
/// ```ignore
/// #[derive(Serialize, Deserialize, Schema, ParamValue)]
/// #[serde(rename_all = "snake_case")]
/// enum Phase {
///     Checking,
///     #[serde(alias = "metadata")]
///     AwaitingMetadata,
/// }
/// ```
///
/// `Display` writes the name serde writes, `awaiting_metadata`, and `FromStr`
/// reads every name serde reads, aliases included, which is the schema's
/// `enum`; any other text is refused with `kynos::schema::UnknownVariant`,
/// listing them. Names are matched exactly, as serde matches them. A
/// `#[serde(field_identifier)]` or `#[serde(variant_identifier)]` enum, which
/// serde never writes, `Display`s each variant under the name serde reads it
/// by, the deserialize side of a split `rename` or `rename_all`.
///
/// The enum is also a `kynos::schema::UnitEnum`, imported by that path since
/// `kynos::prelude` leaves it out: `as_str()` returns the `&'static str`
/// `Display` writes, and `Phase::VARIANTS` lists every variant in declaration
/// order. A trait rather than inherent items, so an `as_str` or `VARIANTS` the
/// enum declares itself still compiles, and code that does not import the
/// trait resolves exactly as before.
///
/// Every serde attribute the `Schema` derive refuses is refused here too, so
/// the names a decoder reads are never ones that derive would not publish.
///
/// A newtype's text form is its field's, as serde writes it: on a one-field
/// tuple struct, or a one-field struct under `#[serde(transparent)]`,
/// `Display` and `FromStr` delegate to the field, whose type must itself be a
/// `kynos::schema::ParamValue`, and `FromStr::Err` is the field's. Its
/// `Schema` stays yours to derive or write, so a bound it declares on the
/// field is described and checked as any other:
///
/// ```ignore
/// #[derive(Clone, Copy, Schema, ParamValue)]
/// struct PageLimit(#[schema(maximum = 1000)] u32);
/// ```
///
/// A type carrying `#[schema(string)]` keeps the `FromStr` and `Display` it
/// already implements, which its `Schema` derive requires, so only the
/// `ParamValue` impl is emitted, whatever it declares, and none of the
/// refusals below applies: its text is its own.
///
/// # Rejected, because a parameter is one value
///
/// - a struct with named fields, which serde writes as an object, unless it
///   holds one under `#[serde(transparent)]`;
/// - a tuple struct holding several fields or none, a unit struct and a union;
/// - a newtype whose field's type is not a `ParamValue` itself.
///
/// # Rejected, because a parameter is one bare name
///
/// - an enum with no variant;
/// - a variant carrying data, `A {}` and `A()` included, which serde writes as
///   an object;
/// - `#[serde(tag = "...")]`, which writes each variant as an object;
/// - `#[serde(skip)]` or `#[serde(skip_serializing)]` on a variant, which
///   leaves `Display` nothing to write.
#[proc_macro_derive(ParamValue)]
pub fn derive_param_value(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::param_value::expand_inner)
}

/// Declares a group of path parameters.
///
/// Wire names must match the route template's variables in declaration order;
/// the route attribute emits a const assertion comparing the two lists. A
/// field's wire name is its `#[param(rename)]`, else serde's `rename`, else
/// its identifier under the struct's `rename_all`, cased as the
/// [`Schema`](macro@Schema) derive cases a property, so a field no Kynos
/// attribute renames carries the name that derive would give its property.
/// Each field's type is a `kynos::schema::ParamValue`, and never an `Option`:
/// a path variable is always captured, and an absent value would render as an
/// empty segment the route does not match.
///
/// The helper attribute is `#[param]` because `#[path]` is a built-in
/// attribute.
///
/// A field's `#[schema(...)]` bounds are written into its parameter's schema
/// and checked on the decoded value, as [`QueryParams`](macro@QueryParams)
/// does: one it breaks is refused as `PathRejection::Schema`.
///
/// # Rejected, because a parameter has one name
///
/// - `#[serde(alias = "...")]` on any field: serde would read the field under
///   a second name, and a Parameter Object carries one.
/// - serde's split `rename(serialize = ..., deserialize = ...)` on a field the
///   Kynos attribute does not name, and `rename_all(serialize = ...,
///   deserialize = ...)` on the struct.
#[proc_macro_derive(PathParams, attributes(param, schema))]
pub fn derive_path_params(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::path_params::expand_inner)
}

/// Declares a group of query parameters.
///
/// Each field is one parameter, decoded from its value through `FromStr`, so
/// its type, or an `Option`'s inner type, must be a
/// `kynos::schema::ParamValue`: a field whose schema is an object is refused,
/// since the default `form` style with `explode` would describe it as `x=1&y=2`
/// while the decoder reads one `name=` pair. For a structured query,
/// `kynos::extract::params::querystring::QueryString<T, M>` describes the whole
/// query string under `openapi32`.
///
/// A field typed `Vec<T>`, recognised syntactically as `Option` is, is the one
/// parameter of several values, each `T` a `ParamValue`: described as an array
/// of `T` with `style: form`, read from every pair naming it
/// (`tag=a&tag=b`, `explode: true`), or under `#[param(explode = false)]` from
/// one pair whose items are split at each literal comma before they are
/// percent-decoded (`tag=a,b`), so an item holding `%2C` keeps its comma. No
/// pair is the empty list, which RFC 6570 writes as nothing, so a list is
/// `required: false` unless its `#[schema(min_items = ...)]` is at least 1, and
/// an `Option<Vec<T>>`, whose `Some(vec![])` no query string carries, is
/// refused. An item that does not decode is refused naming its index, as
/// `item 1: ...`, and one breaking its type's bounds at the pointer `/1`; the
/// field's own bounds are the array's, such as `max_items`.
///
/// ```ignore
/// #[derive(kynos::QueryParams)]
/// struct Search {
///     /// `?diet=vegan&diet=gluten-free`
///     diet: Vec<Diet>,
///     /// `?cuisine=thai,korean`
///     #[param(explode = false)]
///     cuisine: Vec<Cuisine>,
/// }
/// ```
///
/// A field one value under `#[param(default = ...)]` binds that value when no
/// pair names it, so it is the plain type rather than an `Option`, and is
/// described `required: false` with the value as its schema's `default`,
/// written by its `Display` and typed as the schema types it. The value is a
/// literal, typed by the field, or a path such as a `const` or a unit
/// variant; a string literal or a path converts through the field type's
/// `From`. A default breaking the field's bounds, or its type's, is a
/// `RouterError::ParameterDefault` violation when the router is built. It is
/// refused on an `Option`, which would never be `None`, and on a list, whose
/// absence is already its emptiness.
///
/// ```ignore
/// const DEFAULT_LIMIT: u32 = 50;
///
/// #[derive(kynos::QueryParams)]
/// struct Page {
///     /// Absent: 50.
///     #[param(default = DEFAULT_LIMIT)]
///     #[schema(minimum = 1, maximum = 200)]
///     limit: u32,
///     #[param(default = false)]
///     deleted: bool,
/// }
/// ```
///
/// A field under `#[param(flatten)]` holds another query group, whose
/// parameters become this group's in the field's place: decoded from the same
/// query string by that group's own `DecodeQuery`, with its own defaults,
/// bounds, refusals and rejection problem, described by its own
/// `QueryParams::parameters` and written by its own `EncodeQuery`. A
/// flattened group may flatten others, and a group may be generic over the
/// group it flattens; each impl is bounded on the field's type implementing
/// the trait it delegates to. `flatten` stands alone: another `#[param]` key,
/// a `#[schema(...)]` bound or an `Option` around the group is refused, since
/// the group's own fields say each parameter's name, default, carriage and
/// bounds. A name a flattened group shares with this group, or with another
/// group it flattens, is a `RouterError::DuplicateQueryParameter` violation
/// when the router is built, since only the flattened group knows its names.
///
/// ```ignore
/// #[derive(kynos::QueryParams)]
/// struct ListEntries {
///     #[param(flatten)]
///     page: Page,
///     status: Option<EntryStatus>,
/// }
/// ```
///
/// A group that also derives [`Schema`](macro@Schema) and serde's
/// `Deserialize`, to be read as a `QueryString<T>` too, says each of these to
/// serde as well: the `Schema` derive refuses a `default` whose field serde
/// would require, and a `flatten` serde would read nested, so the two
/// extractors cannot read one group differently.
///
/// A field's wire name is its `#[param(rename)]`, else serde's `rename`, else
/// its identifier under the struct's `rename_all`, cased as the
/// [`Schema`](macro@Schema) derive cases a property, so a field no Kynos
/// attribute renames carries the name the `Schema` derive gives its property.
/// The `Schema` derive never reads `#[param(rename)]`, so a field that
/// attribute renames is a parameter under one name and a property under
/// another.
///
/// The helper attribute is `#[param]`, shared with
/// [`PathParams`](macro@PathParams), because `query` is already the `QUERY`
/// route attribute under `openapi32`.
///
/// A declared parameter whose percent-decoded value is not UTF-8 is refused
/// with the group's `QueryRejection`, naming it, as a value that fails to parse
/// is; a parameter the group does not declare is ignored, whatever its octets.
/// A declared parameter named by more than one pair is refused the same way,
/// a delimited list included, since a field carries one value and keeping
/// either would guess at which.
///
/// The parameter derives read `#[schema(...)]` as the [`Schema`](macro@Schema)
/// derive does, and register it themselves, so a group carries bounds with
/// no `Schema` derive beside it; a malformed one is refused as that derive
/// refuses it.
///
/// A field's `#[schema(...)]` bounds are written into its parameter's schema,
/// beside a named type's `$ref`, and checked on the value `FromStr` read, with
/// the bounds its type declares: one it breaks is refused as
/// `QueryRejection::Schema`, naming the parameter. The refusal answers with
/// the problem the group's own `#[schema(constraint_problem = ...)]` names,
/// for every field it holds, else with the one the field's type names. The
/// `Schema` derive reads the same attribute, so a group deriving both answers
/// through `Query` as through `QueryString`. A group needs no `Schema` of its
/// own, as no other parameter group does:
///
/// ```ignore
/// #[derive(kynos::QueryParams)]
/// #[schema(constraint_problem = problems::VALIDATION_FAILED)]
/// struct Page {
///     #[schema(minimum = 1, maximum = 1000)]
///     limit: Option<u32>,
/// }
/// ```
///
/// # Rejected, because a parameter has one name
///
/// - `#[serde(alias = "...")]` on any field: serde would read the field under
///   a second name, and a Parameter Object carries one.
/// - serde's split `rename(serialize = ..., deserialize = ...)` on a field the
///   Kynos attribute does not name, and `rename_all(serialize = ...,
///   deserialize = ...)` on the struct.
#[proc_macro_derive(QueryParams, attributes(param, schema))]
pub fn derive_query_params(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::query_params::expand_inner)
}

/// Declares a group of request or response headers.
///
/// Rejects `Accept`, `Content-Type` and `Authorization`. The specification says
/// a parameter definition for those is ignored; `Content-Type` is likewise
/// derived from a response's content map. Repeated fields such as `Set-Cookie`
/// remain separate header values rather than being comma joined. The
/// diagnostic names the right tool for each reserved field. Each field's type,
/// or an `Option`'s inner type, is a `kynos::schema::ParamValue`, in either
/// direction.
///
/// A field's wire name is its `#[header(rename)]`, else serde's `rename`, else
/// its identifier under the struct's `rename_all`, cased as the
/// [`Schema`](macro@Schema) derive cases a property, so `rename_all =
/// "kebab-case"` names `x_request_id` as `x-request-id`. The reserved names
/// are checked against that final name.
///
/// The helper attribute is `#[header]`; [`PathParams`](macro@PathParams) and
/// [`QueryParams`](macro@QueryParams) use `#[param]`.
///
/// A field's `#[schema(...)]` bounds are written into its parameter's schema
/// and its response header's, and checked on a decoded request value, as
/// [`QueryParams`](macro@QueryParams) does: one it breaks is refused as
/// `HeaderRejection::Schema`. A header a handler sends is not checked.
///
/// # Fixed values
///
/// A header that only ever carries one value is a `()` field naming it, or an
/// `Option<()>` field where the header may be absent:
///
/// ```ignore
/// #[derive(HeaderParams)]
/// struct Hardened {
///     #[header(rename = "X-Content-Type-Options", value = "nosniff")]
///     nosniff: (),
/// }
/// ```
///
/// `value` is a string literal, or a path to a `&str` constant the application
/// already defines, so the value is stated once:
///
/// ```ignore
/// pub const API_VERSION: &str = "2026-11-01";
///
/// #[derive(HeaderParams)]
/// struct Versioned {
///     #[header(rename = "X-Api-Version", value = API_VERSION)]
///     version: (),
/// }
/// ```
///
/// It is written as that value, read only where a request carries exactly that
/// value, octet for octet, else refused as `HeaderRejection::Invalid`, and
/// described as a string whose `const` is that value. The value is printable
/// ASCII with no leading or trailing whitespace: a literal is checked at the
/// derive, and a constant by a `const` assertion the derive emits, a compile
/// error at the path either way. Any other expression, a `()` field without a
/// `value`, a `value` on any other type, and a `#[schema(...)]` bound beside
/// one are refused.
///
/// # Undescribed groups
///
/// A group that is a transport concern rather than an API input says
/// `#[header(described = false)]` on the struct, which sets
/// `HeaderParams::DESCRIBED` to `false`:
///
/// ```ignore
/// #[derive(HeaderParams)]
/// #[header(described = false)]
/// struct Provenance {
///     #[header(rename = "Origin")]
///     origin: Option<String>,
///     #[header(rename = "Referer")]
///     referer: Option<String>,
/// }
/// ```
///
/// Its fields are decoded, encoded and checked against other groups' names as
/// before; only the description leaves them out. `described` is the one key
/// the struct takes, a `true` or `false` literal written once.
///
/// # Rejected, because a parameter has one name
///
/// - `#[serde(alias = "...")]` on any field: serde would read the field under
///   a second name, and a Parameter Object carries one.
/// - serde's split `rename(serialize = ..., deserialize = ...)` on a field the
///   Kynos attribute does not name, and `rename_all(serialize = ...,
///   deserialize = ...)` on the struct.
#[proc_macro_derive(HeaderParams, attributes(header, schema))]
pub fn derive_headers(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::headers::expand_inner)
}

/// Declares a group of request cookies.
///
/// Each field's type, or an `Option`'s inner type, is a
/// `kynos::schema::ParamValue`. A field's wire name is its
/// `#[cookie(rename)]`, else serde's `rename`, else its identifier under the
/// struct's `rename_all`, cased as the [`Schema`](macro@Schema) derive cases a
/// property.
///
/// The helper attribute is `#[cookie]`, as
/// [`HeaderParams`](macro@HeaderParams)'s is `#[header]`.
///
/// A field's `#[schema(...)]` bounds are written into its parameter's schema
/// and checked on the decoded value, as [`QueryParams`](macro@QueryParams)
/// does: one it breaks is refused as `CookieRejection::Schema`.
///
/// # Values are read as sent
///
/// A field receives the cookie's value with no percent-decoding:
/// `greeting=Hello%2C%20world%21` reads as `Hello%2C%20world%21`. A parameter
/// states no style unless its field asks with `#[cookie(style = "cookie")]`,
/// the style that applies and removes no encoding, and the only one this
/// derive accepts; without it, the `form` default a reader assumes describes a
/// percent-encoded value this derive does not decode.
///
/// Asking is opt-in because the `cookie` style is OpenAPI 3.2's alone: it
/// requires `openapi32`, and a description using it is emitted as 3.2, so a
/// derive stating it unasked would move the version of every program whose
/// dependency graph happens to enable that feature.
///
/// # Rejected, because a parameter has one name
///
/// - `#[serde(alias = "...")]` on any field: serde would read the field under
///   a second name, and a Parameter Object carries one.
/// - serde's split `rename(serialize = ..., deserialize = ...)` on a field the
///   Kynos attribute does not name, and `rename_all(serialize = ...,
///   deserialize = ...)` on the struct.
#[proc_macro_derive(CookieParams, attributes(cookie, schema))]
pub fn derive_cookies(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::cookies::expand_inner)
}

/// Declares the fields of a `multipart/form-data` body, in both directions.
///
/// ```ignore
/// #[derive(Schema, MultipartForm)]
/// struct Upload {
///     name: String,
///     caption: Option<String>,
///     #[serde(default)]
///     images: Vec<FilePart>,
/// }
/// ```
///
/// One declaration, two implementations: `FromMultipart` reads each field from
/// the part carrying its name, and `IntoMultipart` writes it back under the
/// same one — so a body `MultipartForm<T>` accepts is a body it can produce.
///
/// A field's type says how many parts carry it: `Vec<T>` is one part per
/// element, `Option<T>` is a part that need not have been sent, and anything
/// else is a part that must have been, whose second and later occurrences are
/// ignored. The element type converts through `FromPart` and `IntoPart`, which
/// Kynos implements for `FilePart`, `Bytes` and every `ParamValue`, such as
/// `String` or an enum deriving it, which travels as its text.
///
/// A part naming no declared field is dropped unread, unless the struct carries
/// `#[serde(deny_unknown_fields)]`, which closes its description and makes such
/// a part a 422 before it is read. A declared part is read under its element's
/// `FromPart::LIMIT`: `TEXT_PART_LIMIT` for a `ParamValue`, none beyond the
/// body's for `FilePart` and `Bytes`; past it, the request is a 413.
///
/// There is no attribute of its own; it reads serde's, without requiring a
/// serde derive. Derive [`Schema`](macro@Schema) alongside to put the parts in
/// the description; both read the part names from the field's identifier, or
/// serde's `rename` and `rename_all` when present, and agree on which parts
/// are required. A field's `#[serde(default)]` or `#[serde(default = "path")]`
/// makes its part optional, filled from that default when left out. A `Vec<T>`
/// field must carry one: an empty list is written as no part, so without it
/// the description would require a part the type need not produce.
///
/// Refused, since the part is read and written under one name with no serde in
/// between: a split `rename(serialize = ..., deserialize = ...)` whose sides
/// differ on any field, even one serde uses one way, and a split container
/// `rename_all(serialize = ..., deserialize = ...)` whose sides differ or which
/// names one side only (sides that agree are the one name or style they
/// spell); a field's `alias`, `flatten`, `skip`, `skip_serializing`,
/// `skip_deserializing` and `skip_serializing_if`; and a container `default`,
/// `tag` (described as a required property no part carries) or `transparent`
/// (described as the one field's schema, while that field is still a part).
#[proc_macro_derive(MultipartForm, attributes(serde))]
pub fn derive_multipart_form(item: TokenStream) -> TokenStream {
    derive::run_typed(item, derive::multipart::expand_inner)
}

/// Lets a `prost` message travel as a `Protobuf<T>` body.
///
/// ```ignore
/// #[derive(Clone, PartialEq, prost::Message, ProtobufMessage, Schema)]
/// struct Reading {
///     #[prost(uint64, tag = "1")]
///     value: u64,
/// }
/// ```
///
/// Implements `kynos::extract::body::protobuf::Message` by calling the type's
/// `prost::Message` implementation, named as `::prost` from the deriving
/// crate: the application depends on `prost` itself, at the version its
/// generated code needs, and Kynos compiles none. A malformed message is a
/// `DecodeError::Syntax` carrying `prost`'s own description.
///
/// No attribute of its own: where the type's `prost` derive is pointed
/// elsewhere with `#[prost(prost_path = "...")]` (a renamed dependency, or
/// `prost` reached through another crate's re-export), this derive reads the
/// same attribute and names `prost` by that path. Code generated by
/// `prost-build` gains it on every
/// message with `config.type_attribute(".", "#[derive(kynos::ProtobufMessage)]")`.
#[proc_macro_derive(ProtobufMessage)]
pub fn derive_protobuf_message(item: TokenStream) -> TokenStream {
    derive::run(item, derive::protobuf::expand_inner)
}

/// Declares a tag.
///
/// ```ignore
/// #[derive(Tag)]
/// #[tag(name = "users", description = "Managing user accounts")]
/// struct Users;
/// ```
///
/// Tags are types rather than strings, so a typo is a compile error. Two types
/// may claim one `name`, but a router describing them differently is refused
/// with `SpecError::DuplicateTag` by `build`. `#[tag(parent = Admin)]` nests
/// one tag under another, which requires `openapi32`.
#[proc_macro_derive(Tag, attributes(tag))]
pub fn derive_tag(item: TokenStream) -> TokenStream {
    derive::run(item, derive::tag::expand_inner)
}

/// Declares a security scheme.
///
/// ```ignore
/// #[derive(SecurityScheme)]
/// #[security(bearer(format = "JWT"))]
/// struct Bearer;
/// ```
#[proc_macro_derive(SecurityScheme, attributes(security))]
pub fn derive_security_scheme(item: TokenStream) -> TokenStream {
    derive::run(item, derive::security_scheme::expand_inner)
}

/// Names each variant of a field-less enum as one
/// `kynos::security::Scope`.
///
/// ```ignore
/// #[derive(Clone, Copy, Serialize, Deserialize, Scope)]
/// #[serde(rename_all = "snake_case")]
/// enum Grant {
///     ReadReports, // "read_reports"
///     #[serde(rename = "admin:all")]
///     Admin,
/// }
/// ```
///
/// A scope's name is the one serde writes the variant under, read as the
/// `Schema` and `ParamValue` derives read it, so on an enum deriving serde the
/// scopes a configuration parses are the ones a description and a token
/// carry. Without a serde attribute that is the variant's identifier, `r#`
/// stripped, as derived serde's is.
/// An enum serde does not name says the same with its own attribute:
///
/// ```ignore
/// #[derive(Clone, Copy, Scope)]
/// #[scope(rename_all = "snake_case")]
/// enum Grant {
///     ReadReports, // "read_reports"
///     #[scope(rename = "admin:all")]
///     Admin,
/// }
/// ```
///
/// `rename_all` takes the styles serde's does. Either key is refused on an
/// enum implementing `Serialize` or `DeserializeOwned`, derived or written by
/// hand, as `rename` is under `#[serde(rename_all)]`, since a second name for a
/// scope would be one serde does not read. Without a key, an enum whose serde
/// is written by hand still derives, under its identifiers, which the derive
/// cannot compare with the names that implementation writes and reads; such
/// an enum implements `Scope` by hand to match them. Refused too: a struct or
/// a union, a generic enum, on which that check cannot resolve, a variant
/// with fields, a name that is not an RFC 6749 section 3.3 `scope-token`
/// (empty, or holding a space, `"` or `\`, which a token's space-separated
/// `scope` list cannot carry), and two variants naming one scope. `Clone`,
/// `Send` and `Sync` are the enum's to derive, as the trait requires them.
#[proc_macro_derive(Scope, attributes(scope))]
pub fn derive_scope(item: TokenStream) -> TokenStream {
    derive::run(item, derive::scope::expand_inner)
}

/// Declares a unit struct as a `kynos::security::auth::Scopes` set.
///
/// ```ignore
/// kynos::problem_base!("https://errors.example.com/");
///
/// const INSUFFICIENT_SCOPE: &str = kynos::problem_type!("insufficient-scope");
///
/// #[derive(Scopes)]
/// #[scopes(Grant::ReadReports, Grant::Audit)]
/// struct Auditor;
///
/// #[derive(Scopes)]
/// #[scopes(Grant::Admin, forbidden = INSUFFICIENT_SCOPE)]
/// struct Admin;
/// ```
///
/// Each scope is written as `Type::Variant`, or `Type::CONST`, and the set's
/// `Scope` type is the path before the last segment, so every scope a set
/// lists is of one type and a set over another than its scheme's does not
/// compile. A bare name is refused, as is a set listing no scope (an
/// operation demanding none takes `Auth<S>`) and a scope listed twice.
///
/// `forbidden` is the set's `FORBIDDEN_TYPE`: any `&'static str` expression,
/// typically the `const` an authorizer also passes to
/// `AuthRejection::forbidden_as`, so the 403 the set declares and the one the
/// authorizer sends are named by one item. Without it the set names none.
#[proc_macro_derive(Scopes, attributes(scopes))]
pub fn derive_scopes(item: TokenStream) -> TokenStream {
    derive::run(item, derive::scopes::expand_inner)
}

/// Declares an application context, emitting one `Provides` implementation per
/// field.
///
/// ```ignore
/// #[derive(Provider)]
/// struct App {
///     pool: Pool,
///     cache: Cache,
///     #[provide(skip)]
///     started_at: Instant,
/// }
/// ```
///
/// Each provided field's type must be `Clone`, since a value is handed out per
/// request; a handle is the intended shape. A handler asking for something no
/// field supplies fails to typecheck.
///
/// Two provided fields of the same type are rejected, naming both.
///
/// `#[provide(authenticates = Scheme)]` makes a field the context's
/// authenticator, emitting `Authenticates<Scheme>` that borrows it; repeat the
/// key for each scheme the field verifies. Such a field is not provided, as
/// with `skip`, unless `provided` opts it back in:
///
/// ```ignore
/// #[derive(Provider)]
/// struct App {
///     #[provide(authenticates = Bearer, authenticates = Basic)]
///     gate: Gate,
///     #[provide(authenticates = AccessToken, provided)]
///     keys: Keys,
/// }
/// ```
///
/// `skip` beside either key, `provided` on a field authenticating nothing, and
/// a scheme named twice are rejected.
///
/// A context that keeps its services in a struct of their own, behind an
/// `Arc` so the context is cheap to clone, provides them by naming itself on
/// that struct:
///
/// ```ignore
/// #[derive(Clone, Provider)]
/// struct App {
///     inner: Arc<Inner>,
/// }
///
/// struct Inner {
///     services: Services,
/// }
///
/// #[derive(Provider)]
/// #[provider(for = App, via = inner.services)]
/// struct Services {
///     pool: Pool,
///     #[provide(authenticates = Bearer)]
///     gate: Gate,
/// }
/// ```
///
/// `Services` derives as it would alone, and `App` gains a `Provides` and an
/// `Authenticates` implementation for each one `Services` has, each reaching
/// it at `self.inner.services`; the path follows `Deref` as field access does.
/// It goes on the inner struct because only there are the field types known.
/// Repeat the attribute for each context holding the struct.
///
/// A type both the context and the struct provide is a conflict `rustc`
/// reports at both sources, as it would two fields of one type: a handler
/// asking for it could not say which it meant. `via` is a path of fields,
/// written without `self`; a method call, a missing `for` or `via`, and one
/// context named twice are rejected.
///
/// The implementations are emitted beside the inner struct, so the fields
/// `via` names must be visible there, and they take the inner struct's
/// generics: a context generic over a parameter the inner struct lacks
/// cannot be named in `for`.
#[proc_macro_derive(Provider, attributes(provide, provider))]
pub fn derive_provider(item: TokenStream) -> TokenStream {
    derive::run(item, derive::provider::expand_inner)
}

#[cfg(test)]
mod tests;
