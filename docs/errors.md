# Errors

## The rule

Every error Kynos puts a body on the wire for is an [RFC 9457] problem detail.
There is no second envelope and no per-endpoint shape, so a client can handle
failures generically instead of learning one format per operation. The one
error that carries no body is a fallback under `FallbackPolicy::Empty`
([`routing.md`](routing.md#application-level-policies)), which answers a 404, a
405 or a 501 with the status alone.

This covers the framework's own failures, not only the application's. A body
that will not parse and a path parameter that will not deserialize both produce
a problem document, and both appear in the operation's `responses` — because
an extractor's rejection, `FromRequestParts::Rejection` and
`FromRequest::Rejection` alike, is bound by `Responses` and therefore cannot
decline to describe itself ([`extract/mod.rs`](../crates/kynos/src/extract/mod.rs)).

It covers what middleware refuses, too, and the description owes the same
account of it. A `ShortCircuit` that *refuses* answers with a problem document,
so the response it declares names `application/problem+json` and the `Problem`
component. `error::problem::problem_response` writes that description wherever
the response says only that a problem document arrives: the 500 a recovered
panic contributes, and the 403 `AuthRejection` declares where no scope set
named a type for it, which is the one rejection status left wide for the reason
[Rejections](#rejections) gives.
`error::problem::narrowed_response` writes it wherever the response also states
which `type` it may carry: for every extractor rejection, for every interceptor
short circuit, and — through the forwarding function in
[`kynos::__private`](../crates/kynos/src/__private/mod.rs) — for what the
`ApiError` derive expands to. The derive needs that hop because it expands in an
application crate, which `pub(crate)` does not reach, and `#[derive(Reply)]`
already takes it.

**An interceptor's refusal names its own type.** `error::problem::ProblemType`
is one `const TYPE_URI` on a marker, selected on the short circuit and read by
both halves through `refusal_problem` and `refusal_response` — so a 503 from a
concurrency cap and a 503 from anything else are told apart by the member a
client actually branches on. Naming nothing narrows to `about:blank`, which is
what such a refusal really sends. `middleware.md` records why it is a type and
not a value, and why the marker goes on the *refusal* rather than on the
interceptor: a type answering with three statuses carries three markers, which
is what `middleware::decompression::Undecodable` does.

The two are public, so an interceptor an application writes refuses the way
every built-in one does rather than copying a built-in refusal's description
and rewriting it. `refusal_response` takes no status: its `summary` is the
whole description, and `Responses::with` already keys the status, so a second
spelling could only disagree with the first.

**Two shapes for one idea, and the difference is whether a type is already
there.** `Scopes::FORBIDDEN_TYPE` is a `const` on a trait the *application*
already implements for its own scope set, so a URI has somewhere to hang and a
marker would be a second type saying what the first could. An interceptor's
refusal has no such type — a `Concurrency` is Kynos's — so the marker *is* the
type the application supplies. Both end as a `const` read while the description
is built, which is the only property either rests on. A rejection and a
handler's error type meet on a shared status, and two spellings of one shape are
two things that cannot be unioned.

Not every short circuit refuses. `NotModified` answers 304 with an empty body
and rightly declares no content, and `Infallible` declares nothing at all
because it is uninhabited. What the sweep in
[`tests/interceptors.rs`](../crates/kynos/tests/interceptors.rs) holds each
implementation it drives to is therefore *agreement* — the declaration and the
exchange say the same thing — and not naming a media type, so it catches a
response described with no content while sending one and declaring content
while sending none alike.

Which implementations it drives at each feature set, and the test that holds the
rest by name, is in
[`testing.md`](testing.md#the-sweep-and-the-matrix-assert-one-property-over-two-sets).

[RFC 9457]: ../references/rfc9457.txt

## A problem is a representation, not a response

[`Problem`](../crates/kynos/src/error/problem.rs) does **not** implement
`Responses`, so it cannot be returned from a handler and `Result<T, Problem>`
does not compile.

This is [anti-pattern 4](../README.md#anti-patterns) applied to errors, and the
reasoning is the same one that keeps `IntoResponse` off `StatusCode`. `Problem`
carries its status in a field, so returning one would choose that status at run
time and `Responses` would have nothing honest to say about which. The type that
reaches the wire and the type a handler names are deliberately different: the
first carries a status, the second *is* a set of them.

It keeps `IntoResponse`, because being *written* is exactly what it is for —
that implementation is how every derived error reaches the wire. The handler
bound is the pair, so removing one half is enough, and removing the half that
cannot be answered honestly is the one that says something true. `Problem` also
implements `Schema` and is registered as a named component, so a hundred error
responses share one `$ref` rather than repeating the object.

An error type gets to the wire through
[`IntoProblem`](../crates/kynos/src/error/problem.rs) instead:

| Method | Answers |
| --- | --- |
| `into_problem(self)` | what this occurrence looks like |
| `statuses()` | which statuses the type can ever produce, as a `const` |

`#[derive(ApiError)]` emits both from one declaration, together with the
`IntoResponse` and `Responses` implementations that bridge them. **The derive is
the only supported bridge.** A hand-written `IntoProblem` compiles but yields a
type no handler can return, because a blanket
`impl<E: IntoProblem> IntoResponse for E` would overlap every concrete
`IntoResponse` implementation and Rust has no way to prove the disjointness.

## Declaring an error type

```rust
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum StoreError {
    #[error("no user with id {id}")]
    #[problem(status = 404, title = "User not found")]
    NotFound {
        #[problem(extension)]
        id: UserId,
        trace: String,
    },

    #[error("that email is already registered")]
    #[problem(status = 409)]
    EmailTaken,
}
```

| Position | Key | Meaning |
| --- | --- | --- |
| type | `base` | URI prefix, as a string literal, a path to a `const` of type `&str`, or `default` for the crate's `kynos::problem_base!`; `type` defaults to it plus the `slug`, or the kebab-cased variant name without a raw identifier's `r#`, held to the `slug` rule, so a non-ASCII name needs a `slug` |
| type | `describe(status = "text", ...)` | on an enum, the description of each status named, in place of the one its variants' summaries compose; each status once, one the enum answers with |
| type | `subset_of` | a wider derived `ApiError` enum this one's variants are some of, answering and described as that enum's; alone, on an enum, with no `#[problem(...)]` below it; or a parenthesized list of them, converting into each and answering as the first |
| type | `transparent` | on an enum, every variant is `transparent`, and the enum implements `Display` as the error each holds and `Error` with its source; no `#[error(...)]` beside it |
| type | `from` | beside `transparent` on an enum, every variant's `from` |
| variant | `status` | required, 400–599 |
| variant | `title` | the problem's `title`, and what the response's description is composed from. Absent, the wire carries the status's reason phrase and the description falls back to the doc comment |
| variant | `type` | an absolute URI, overriding `base` |
| variant | `slug` | the type URI's part after `base`, in place of the kebab-cased name, joined verbatim as that name is: `/`-separated segments in URI path characters, none empty or a dot segment, so no leading, trailing or doubled `/`; on a struct too, never on an enum, never beside `type`, and only under a `base` |
| variant | `transparent` | answer as the `ApiError` or built-in refusal the variant's one field holds, instead of `status`, `title` and `type`, or as `AuthRejection`, which an authenticator's own error holds ([`security.md`](security.md#an-authenticator-may-fail-with-the-applications-own-error)); implied by `thiserror`'s `#[error(transparent)]` on a variant declaring no `status` |
| variant | `from` | on a transparent variant, generate `From` the error it holds, as `thiserror`'s `#[from]` would; never beside that `#[from]`, and one variant per held type |
| variant | `include` | on a one-field variant holding a shared `ApiError` enum, answer as it, as `transparent` does, and generate `From` every error converting into it; one per enum, never beside `from`, `variant_of` or `#[from]` |
| variant | `variant_of` | the wider derived `ApiError` enum's variant this one is, as `Wide::Variant`, answering and described as it and converting back through `TryFrom<Wide>`; alone, with no `#[problem(...)]` on its fields |
| variant | `extension(name = value)` | send `name` with a value the failure determines, a string, number or boolean literal or the path to a `const` whose type is `Serialize`, and declare it as a `const` of that value; on a struct too, never on an enum |
| field | `extension` | serialize this field as an extension member under its own name, a raw identifier unprefixed and never one RFC 9457 defines, and declare it by its type's schema |
| field | `headers` | send this field, a header group, on this failure's response, and declare it under this failure's status alone |
| field | `retry_after` | send this field, a `Duration` or an `Option<Duration>`, as `Retry-After` on this failure's response, as `http::retry_after::RetryAfter` sends and declares it |

**`title` is read twice, and its absence is answered differently each time.**
On the wire it is the problem's `title`, and a variant that declares none
carries `StatusCode::canonical_reason` — RFC 9457 section 4.2.1's own
recommendation for a problem whose type says nothing. In the description it
composes the response's `description`, and there the variant's doc comment is
tried before the reason phrase, on the same argument `detail` rests on: the
sentence a Rust reader already wrote is the sentence an API consumer should
receive.

There is no de-camel-casing of variant names anywhere.

`detail` comes from `Display`, which is why the derive requires it of a type
declaring a failure of its own, and why `thiserror` is the expected companion:
the `#[error("...")]` a Rust reader already writes is the sentence an API
consumer receives, rather than a second one that can drift from it. A type
whose every variant is transparent reads no `Display` of its own, so the derive
requires none.

**A server failure's cause goes to the log, not the wire.** RFC 9457 section 5
keeps implementation detail out of a problem, so a 5xx's `Display` says what
failed and its cause is kept as a `source()` (see
[the policy below](#the-build-failure-reports-through-the-application)). Under
`trace`, a derived `into_response` logs a failure declaring a 5xx before the
problem consumes it: one `ERROR` event on the `kynos::error` target, carrying
`status`, `problem_type` (the type URI, or `about:blank`) and `error`, the
failure as a `std::error::Error` whose sources the subscriber walks. It is
`ERROR` whatever level `Trace` is set to, as a panic's event is, so no request
log verbosity hides a server failure. A 4xx is the client's to read and logs
nothing. A transparent variant is left to the error it holds, so a failure is
logged at most once: by that error where it is itself a derived `ApiError`, and
not at all where it is a built-in refusal such as `AtCapacity` or a
hand-written `ShortCircuit`, whose `into_response` emits nothing. A type that is only `Display` is logged by its message; a generic
type is logged by its chain only where its `Error` impl holds under the
derive's own bounds. The event inherits whatever span the application entered;
Kynos opens none per request, so the operation is joined through that span or
through `Trace`'s closing event. Nothing changes on the wire, and without
`trace` nothing is emitted.

**A field is not serialized unless it says so.** `#[problem(extension)]` is
opt-in because a variant carries whatever the error site had to hand, and the
default must not be to publish it. `trace` above stays internal.

**A member sent is a member declared.** An extension field's type is sent
through its `Serialize` and declared by its `Schema`, so a type lacking either
is refused at the field. The `Schema` derive follows serde's attributes, so a
`#[serde(rename)]` moves the wire and the description together; a hand-written
`From<T> for serde_json::Value` would be a second impl nothing holds to the
first, and is not read. A member whose `Serialize` fails at run time answers
500 in place of the problem, as a `Json` body that cannot be serialized does. The failure's branch names the member
under `properties`, its type registered as a component like any other, and
lists it under `required`. An `Option<T>` member is the exception, recognised
syntactically as parameters are: it is sent only when it holds a value, as
`detail` is, so it is declared by `T`'s schema and left optional rather than
sent as `null`.

**A value the failure determines is not a field.** A stable catalog code is
the same on every occurrence of a variant, so carrying it as a
`#[problem(extension)]` field makes every construction site pass a value the
variant already fixes, lets one pass another variant's, and declares only
`type: string`. The variant says it once instead:

```rust
#[error("no such upload session")]
#[problem(status = 404, extension(code = "error.upload.session_not_found"))]
SessionNotFound,
```

The value goes on the wire through the same `Serialize` a field's does, before
the fields', and is declared as a JSON Schema `const` of what it serializes to,
beside the `type` that value has, and required, so a generated client learns
the exact value set per status. Failures sharing one type URI are one branch
([below](#what-the-declared-response-narrows-to)), where their constants under
one name become one `enum`, keeping the type they share; a member only some of
them send stays optional. A `const` path keeps one catalog for several error
types, as `base` does. A `const` whose `Serialize` refuses answers 500, as a
field does, and since it refuses every time, building the description panics
rather than declaring a member nothing sends. One serializing to `null`, such
as a `const` holding `None`, is refused the same way rather than sent as
`null`: a member a failure sends only sometimes is an `Option` field. A type-level
`fn(&self) -> &'static str` mapping was rejected: the schema could then say
only `string`, and the value set would be lost from the description. Its
name is refused where RFC 9457 defines the member (`type`, `title`, `status`,
`detail`, `instance`) and where a field on the same failure is already
published under it, since one name holds one value.

**A header one failure sends is that failure's.** A header on a 429 is
`#[problem(headers)]` on a field of the 429's variant, holding a group deriving
`HeaderParams`. `WithHeaders<E, H>` would declare it on every status `E`
describes and make every other failure build a value for it. A status several
failures share declares each group any of them sends, required only where all
of them require it, and a transparent variant's held error sends and declares
its own the same way. `WithHeaders` stays for a group every status sends.

**`Retry-After` is the delay, not a number of seconds.** It is
`#[problem(retry_after)]` on the `Duration` the failure waits for:

```rust
#[error("{detail}")]
#[problem(status = 429, title = "Too many login attempts")]
LoginThrottled {
    detail: &'static str,
    #[problem(retry_after)]
    wait: Duration,
},
```

It is sent and declared as `http::retry_after::RetryAfter` is, which is how
`RateLimit`'s 429 and `Concurrency`'s 503 send it: in whole seconds rounded
up, so 1.2 s is `2` rather than a retry into the same refusal, and described as
a string, since RFC 9110 section 10.2.3 admits an HTTP-date there, so one
document describes the field one way whoever sends it. A hand-written group
holding a `u64` gets neither: its schema says `integer` beside Kynos's
`string`, and every construction site rounds for itself. An
`Option<Duration>` sends nothing when it holds nothing and is required
nowhere. The field joins the failure's `headers` group, if it has one; a group
naming `Retry-After` beside it is a compile error, since one would overwrite
the other. The marker publishes no extension member, and is refused beside
`extension`: a `Duration` serializes as serde's `{secs, nanos}`, which no
client wants. A failure that states the wait in its body too publishes
`RetryAfter::seconds` from an extension field, so the two agree.

**One namespace is one `const`.** Several error types sharing a prefix name it
as `#[problem(base = crate::PROBLEM_BASE)]` rather than repeating the literal,
so the compiler holds them to one value. The prefix and each slug are joined
in `const` items, so the type URI is still a `&'static str` and no response
allocates for it.

**Two failures sharing one type name its slug, not its URI.** A 409 that is the
same problem type as a 410 says `slug = "removed"` beside the 410's own name,
under the same `base`, rather than restating the prefix in a `type` literal
that nothing holds to the `const`. A `slug` with no `base` to hang under is a
compile error rather than a URI silently left at `about:blank`; `base =
default` is written on the type, so the derive always knows whether one
applies.

A crate with one namespace says it once:
`kynos::problem_base!("https://errors.example.com/")` at the crate root, and
`#[problem(base = default)]` on each type publishing under it. The default is
opt-in per type rather than implied by a bare derive: a proc macro cannot see
whether the crate declared one, so an implied default would break every crate
without it, and the prefix stays visible on the type that publishes under it. A
router-level default was rejected for the same reason, and because it would make
the type URI a run-time value. `base = default` in a crate declaring none is a
compile error at `default`.

**A derived error's type URI is named, not retyped.** A struct deriving
`ApiError` that names a `type` or a `base` implements `ProblemType` with the
URI the derive computed, so a test asserts `QuotaExceeded::TYPE_URI` and a
renamed error fails to compile rather than to match, and
`BodySize::problem_type::<PayloadTooLarge>()` refuses under the application's
own type. A struct naming neither sends `about:blank`, which identifies
nothing beyond the status (RFC 9457 section 4.2.1), so it implements none,
and naming it as one is a compile error saying so. Its only answer would be
`None`, since `Some("about:blank")` reads as `None`, and `None` misleads there:
it leaves an interceptor's refusal to the problem policy, which renames it
while never renaming the error itself.

An enum's variants are not types, so a derived enum has
`const fn type_uri(&self) -> Option<&'static str>`: the variant's URI,
`about:blank` for one naming none, and `None` for a variant handing over the
error it holds, whose URI can be chosen at run time, as an
`AuthRejection::forbidden_as` is; a `subset_of` enum and a `variant_of`
variant answer with the wider variant's.

**The derive owns `ProblemType` and `type_uri`.** The URI has one source, so a
`ProblemType` written by hand on a struct naming a `type` or a `base` is the
conflicting-implementation error coherence raises at the derive, and an
inherent `type_uri` on a derived enum a duplicate definition. Code that did
either before the derive took these names no longer compiles: delete the
hand-written impl, whose URI the derive now states, or rename the method.

A type URI named outside a derive — a
`Scopes::FORBIDDEN_TYPE`, or an `AuthRejection::forbidden_as` — is
`kynos::problem_type!("insufficient-scope")`: the same base joined with that
slug in `const` items, so it cannot drift from the prefix the derives use.

**A shared failure is declared once.** A variant marked `transparent` holds
another `ApiError` — failures many operations share, such as validation or a
missing parent resource — and `thiserror`'s `#[from]`, or `from` below,
converts into it. Its
problem is the held error's, and that type's statuses and responses join the
enum's: the `const` is the union in declaration order, and a status both sides
declare is unioned rather than replaced, so the description names every type
reaching it, the enum's own first. The union is built in `const` items, so the
held type cannot name the enum's generic parameters.

`#[error(transparent)]` already says the variant is what it holds, so it makes
the variant transparent here too, and `#[problem(transparent)]` beside it is
redundant. A `status` is the opt-out: a variant whose message is its field's
but whose failure is its own declares one, with the `title` and `type` that go
with it. A `title`, `type` or `extension(...)` without a `status` is refused
rather than read either way, since the held error's would silently replace it.
Where the held type is no `ApiError`, the compile error says so and names both
ways out. A transparent variant's message being its field's is `thiserror`'s
rule, so the implication follows it rather than any guess about the type.

**An enum of held errors alone is transparent whole.** Every operation having
its own error type leaves many enums whose every variant hands over:

```rust
#[derive(Debug, ApiError)]
#[problem(transparent)]
enum AddItemError {
    ListNotFound(ListNotFound),
    Internal(Internal),
}
```

`transparent` on the enum makes each variant transparent, and the derive
implements the enum's `Display` delegating to the error each variant holds,
and `std::error::Error` whose `source` is that error's own, which is what
`thiserror`'s `#[error(transparent)]` on every variant would. A type named an
error that is no `Error` would surprise whoever boxes it or hands it to `?` in
a function returning another error, so both come together; the enum must be
`Debug`, as every `Error` is, and each held error an `Error`.
It is said on the enum rather than implied by every variant being transparent:
`Display` and `Error` are the enum's, and implied ones would collide with a
hand-written or `thiserror` one, and fail to compile over a held error with no
`Display` or `Error` of its own, such as a refusal Kynos ships. An
`#[error(...)]` beside it is refused for the first reason, an `Error` written
by hand conflicts with the derive's, and such a refusal is held by a variant
marked `transparent` in an enum that is not. An enum of transparent variants
that is not transparent whole needs no `Display` either, since no failure of
its own reads one, and gets no `Error`.

**`from` is asked for, not implied.** `#[problem(from)]` on a transparent
variant generates `From` the error it holds, so `?` carries that error in;
beside `transparent` on the enum, `#[problem(transparent, from)]`, it does so
for every variant. A `From` for every transparent variant would collide with
the `thiserror` `#[from]` every existing enum already writes, with a
hand-written one, and with itself where two variants hold one type, each
breaking code that compiled. So `from` beside `#[from]` on the field is refused
naming the duplicate, as are two variants it would build from one type, and
`from` on a variant that is not transparent: a failure of its own converts
however its own fields say.

**Failures every operation shares are included, not copied.** An operation's
enum lists only the failures it can produce, so the 500 and 503 every
operation answers with would otherwise be copied into each enum, along with a
`From` per source error. Instead they are declared once, in a shared enum, and
each operation's enum holds it in one variant marked `include`:

```rust
#[derive(Debug, thiserror::Error, ApiError)]
enum ServerError {
    #[error("the server failed")]
    #[problem(status = 500, title = "Internal server error")]
    Internal,

    #[error("the store is unreachable")]
    #[problem(status = 503, title = "Service unavailable")]
    Unavailable,
}

impl From<DbErr> for ServerError { /* chooses the 500 or the 503 */ }

#[derive(Debug, thiserror::Error, ApiError)]
enum RegisterError {
    #[error("the name is taken")]
    #[problem(status = 409)]
    Conflict,

    #[error(transparent)]
    #[problem(include)]
    Server(ServerError),
}
```

The variant is transparent, so its statuses join the enum's as any
transparent variant's do, and it generates `From<E>` for every `E:
Into<ServerError>`: `?` carries in a `ServerError` and a `DbErr` alike, since
`?` does not chain two conversions on its own. A derive cannot add a variant to
the enum it reads, so the variant is written out rather than spliced in from an
enum-level key, which keeps it matchable as
`RegisterError::Server(ServerError::Unavailable)` and visible in rustdoc.

That `From` is generic, so it overlaps any other `From` whose source could
convert into the shared enum. An enum includes one shared enum, since two would
overlap on an error converting into both; a `from` on the variant, on its
transparent enum, or on another variant holding the same type, and
`thiserror`'s `#[from]` on its field, are refused by name. A `From` of another
type beside it — a sibling's `#[from]`, or one written by hand — is the trait
solver's to accept, which it does where that type does not convert into the
shared enum and no other crate could make it: where the type is the crate's
own, or the shared enum is and no `include` nested in it, at any depth, holds a
foreign type. Otherwise it refuses the enum with E0119.

A shared enum may include another, and either may hold a foreign type: `?`
carries in what converts into the innermost. A `subset_of` the shared enum
converts in through it, and an enum with an `include` may be narrowed by
`subset_of` or have the marked variant taken by `variant_of`. Two generated
conversions overlap the generic `From`, and are E0119 as well: a `subset_of`
listing both the shared enum and the enum including it, where naming the shared
enum alone reaches both, and, beside the `include`, a `variant_of` taking a
variant of the shared enum, or of an enum that converts into it or that another
crate could make convert, since the value it would take converts whole.

**An operation that cannot fail every way names a subset.** A rejection
type's statuses are declared on every operation returning it, so a `HEAD`
sharing a `PUT`'s enum would declare a 409 it can never send. The narrower
enum says `#[problem(subset_of = ChunkRejection)]` and lists the variants it
keeps, with the wider variants' names and fields:

```rust
#[derive(Debug, ApiError)]
#[problem(subset_of = ChunkRejection)]
enum HeadRejection {
    NotFound { id: ChunkId },
    Unavailable(RetryAfter),
}
```

The derive generates `From<HeadRejection> for ChunkRejection`, moving each
variant's fields into the wider variant of the same name, so a variant or field
the wider enum lacks, one it has that the subset omits, and a field of another
type are compile errors at the subset's variant. The subset answers by that
conversion, so its status, `type`, `title`, `detail` (the wider `Display`),
extension members and headers are the wider variant's and cannot drift; any
`#[problem(...)]` below the subset is refused for that reason. It declares only
its own variants' statuses, and describes each as the wider enum describes the
variants it keeps: a status two wider variants share names only the one the
subset holds. A derive sees one item, so the wider enum publishes what a subset
reads as hidden inherent items, and `subset_of` names a derived `ApiError`
enum, a subset included. A per-operation exclusion was rejected, because it
moves the guarantee from the type to a run-time check.

A helper's failure two operations share is a subset of both enums:
`#[problem(subset_of = (PutEntryError, LogPlaysError))]` generates `From` into
each, so `?` carries it into either operation's error. A subset answers with
one problem, so it answers and is described as the first enum listed, and a
`const` asserts that each of its variants answers with the same statuses in
every enum listed: converted into either, the failure declares what it sends.
A title or type that differs between the two is the first's, which is why the
order is written rather than guessed. An empty list, or one naming an enum
twice, is refused.

**A variant shared with a wider enum is taken, not copied.** An enum that also
fails its own ways is no subset, but one of its variants can be the wider
enum's: `#[problem(variant_of = ProfileProblem::ProfileUnavailable)]` on it
answers and is described as that variant, building it from the variant's
fields by name or position, as a subset does. The derive generates
`TryFrom<ProfileProblem> for Self`, whose `Error` is the wider value it did not
convert, over every variant taken from that enum, so a value moves across with
`?` rather than a hand-written `match` or `let ... else { unreachable!() }`.
Two variants taking one wider variant are refused, since a wider value converts
back into one.

**A refusal Kynos ships is held the same way.** Every interceptor refusal that
sends a problem — `BodySizeExceeded`, `RateLimited`, `Undecodable` and the rest
— implements `IntoProblem`, so an interceptor answering with one of them or a
failure of its own declares one `ApiError` enum rather than writing a sum
type's `IntoResponse`, `ShortCircuit` and `Responses` by hand. Its
`into_problem` is the problem alone; the headers it sends, such as a 429's
`Retry-After`, come from its `into_response`, which the variant answers
through. A refusal implements no `Display`, so its variant names its own
`#[error("...")]`. `NotModified` is the exception, since a 304 carries no
problem.

**What the grammar refuses.** A missing or out-of-range `status`, a member the
grammar does not define, a `base` that is neither a string literal nor a path,
a `base` on a variant, a `title` or `type` on an enum, a `slug` outside URI
path characters, with an empty or dot segment, on an enum,
beside `type`, with no `base`, or on a variant answering as another, a
name under `base` whose kebab case is outside URI path characters, an
`extension` on a field with
no name, a `transparent` on a struct, beside a `status`, `title` or `type`, an
`#[error(transparent)]` variant with a `title`, `type` or `extension(...)` and
no `status`, over
other than one field, over a field marked `extension`, over a field naming the
enum's generic parameters or holding no `ApiError`, a `headers` field whose
type is no header group, a `retry_after` field whose type is no delay, a
`headers` group naming `Retry-After` beside a `retry_after` field, and a type
with no
`Display` are all compile errors, each with a case
in [`tests/ui/macros`](../crates/kynos/tests/ui/macros). So are `headers` on a
variant or type, beside `extension` on one field, twice on one failure, and
over a transparent variant's field; `retry_after` on a variant or type, beside
`extension` or `headers` on one field, twice on one failure, and over a
transparent variant's field; and `extension` on a field named like a
member RFC 9457 defines, raw prefix aside, each with a case in the derive's own
diagnostic ledger. So is an `extension(...)` list on an enum or a transparent
variant, naming no member, naming one by a path, by a registered member's name
or twice, giving one no value or one that is neither a literal nor a path, or
naming a field the failure already publishes; a `const` value whose type is not
`Serialize` is a compile error at the path, with a case in
[`tests/ui/macros`](../crates/kynos/tests/ui/macros). A `subset_of` on a variant or a struct, beside another key,
naming the subset's generic parameter, naming an empty list or one enum twice,
or over a variant or field with a `#[problem(...)]` of its own is a compile
error with a case in both, and a listed enum disagreeing on a variant's
statuses is one in a `const`. So is a
`variant_of` on the type, beside another key, over a field with a
`#[problem(...)]`, naming no enum, naming the enum's generic parameter, or
taking a wider variant another variant already takes. So is a transparent
enum beside an `#[error(...)]`, or over a variant saying `transparent` again or
taking a `variant_of`; and a `from` on a struct, on an enum not transparent
whole, on a variant not transparent, beside `#[from]`, or building two
variants from one type; and an `include` on the type, given a value, beside
`from`, `variant_of` or `#[from]`, in an enum saying `from`, beside a `from`
variant holding its type, or a second one in one enum. What `base`, `title`,
`type` and `extension` *do* is checked at run time by the conformance harness,
which compares each problem document a service produced against what the
description declared for that operation and status.

### What the declared response narrows to

`type` is the member a client branches on, so the response describing a status
says which URIs it may carry rather than referring to the shared `Problem`
component and admitting every problem the service can produce.

One failure answers with the status:

```json
{ "allOf": [
    { "$ref": "#/components/schemas/Problem" },
    { "properties": { "type": { "type": "string",
                                "const": "https://errors.example.com/email-taken" } } }
] }
```

Several share it — the `oneOf` of exactly those, each branch carrying its own
JSON Schema `title`. That keyword labels the branch for whoever reads the
description; it is not the problem's own `title` member, which is governed by
[the rule above](#declaring-an-error-type) and is the reason phrase wherever a
variant declares no `#[problem(title)]`. The response's description joins the
summaries of every
variant answering with the status, in declaration order and with `"; "`,
dropping only a summary already written word for word — so a shared status
names each of them rather than whichever came first.

**An enum writes a status's description with `describe`**, where the joined
summaries read wrong or would change with the order the variants are written
in:

```rust
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(describe(403 = "The request's origin is not allowed"))]
enum OriginRejected { /* two 403 variants, each with its own title */ }
```

The text replaces the joined summaries and nothing else: each variant's
`title` still reaches the wire and its branch, and a lone branch keeps its
`title` too, since the description no longer says it. It is what the whole
enum says of the status, so it is written over what a transparent variant's
held error joins to it, whose lone branch keeps the title its own description
said, may describe a status only that error answers with,
and describes a subset of the enum as well. A subset writes none of its own,
as it declares nothing else of its own. A struct has no `describe`: it fails
one way, so its `title` is its status's description already.

Writing is per type, and composing across types is unchanged. Where an
extractor's rejection or another error type answers with the same status on
one operation, the written description is the enum's half and joins the
other's as two contributors' descriptions always join (see *A status an
extractor also claims* below). Neither replaces the other, so neither depends
on which arrives first, and no conflict arises: each side describes only its
own failures.
Within one enum the derive refuses a status written twice, an empty text, and
a status no variant answers with — the last in a `const` where only a held
error's statuses could say.

Two rules follow from what is actually on the wire:

- **A variant naming no `type` narrows to `const: "about:blank"`**, not to a
  bare `$ref`. `Problem::new` sets that URI and the serializer writes `type`
  unconditionally, so the constant is true of every such body — and a bare
  `$ref` branch inside a `oneOf` would match *every* problem document, costing
  the keyword its exactly-one rule.
- **Two variants publishing one URI are one branch.** A `oneOf` repeating a
  `const` is satisfied twice over, which is the same defect. That collapse is
  the schema's alone, and the description still names every variant, since
  prose is under no exactly-one rule. Where two or more distinct URIs survive,
  the surviving branch takes the summary declared first as its `title`; where
  the dedup leaves *one*, there is no `oneOf`, and the single `allOf` carries
  that `title` only where the description is not that very summary: one
  variant's summary is already the description, while summaries the
  description joins say none of them as the branch's. The one branch must match what each of those variants sends, so
  it declares every extension member any of them does, a member they type
  differently as an `anyOf` of the types, constants of one type as an `enum`
  of their values, and requires a member only where every one of them sends
  it. The cross-source union below keeps an `anyOf` even of constants: it
  validates the same instances, and only the derive's own branch reads them as
  a value set.

**A status an extractor also claims publishes both halves of it.** An argument's
rejection is contributed before the return type's responses, and a description
files one response per status — so the two are unioned rather than raced. Each
side's branches are flattened, a `type` already published folds its members
into the branch kept by the rule just above, and what
survives is rebuilt as a single `allOf` or a `oneOf` of them; the descriptions
join the way a shared status already joins its variants. A `Path<T>` capture's
400 beside a handler error's 400 is therefore a choice between `about:blank` and
the type the variant declared, described as both. Its headers join the same
way whatever the bodies: each header either side sends is declared, required
only where both require it, so a rejection contributed first neither hides a
variant's `#[problem(headers)]` group nor keeps one required that the variant
omits. `Responses::union_from` is the rule, and [Where the union happens](#where-the-union-happens) is where it is
applied.

That works only because the rejection side narrows too, and it does: every
rejection builds its problem with `Problem::new`, so `about:blank` is a true
statement about each of them. A bare `$ref` there would have been fatal rather
than merely vague — it matches every problem document, so a `oneOf` containing
one is satisfied twice over.

**A side that admits every problem document wins outright.** A bare `$ref` to
the shared component is that, and so is `true`: it already admits everything the
other side describes, so it *is* the union, and narrowing to what the other side
publishes would declare less than the operation sends. One declaration in Kynos
is that shape on purpose — `AuthRejection`'s 403, below — and an interceptor's
contribution or a hand-written `Responses` may be too.

The rule cuts both ways, which is why `Scopes::FORBIDDEN_TYPE` is read by the
guard's own declaration of its 403, and a guard's rejection type contributes
nothing beside it: a narrowing on one contributor is erased by a wide one on
another, whichever arrives first.

**Not narrowed is not the same as admitting everything**, and the union keeps
the two apart. A schema satisfied by nothing, an empty `oneOf`, and a `oneOf`
mixing a bare `$ref` with a narrowed branch — which is satisfied by *neither*
branch for a document the narrowed one describes, since it matches both and
`oneOf` admits exactly one — all fail the narrowing read while admitting
strictly less. Adopting one would declare a schema the operation's own bodies
fail, so a shape the rule cannot place keeps the entry already declared.

## Rejections

One type per extractor, each naming only the statuses it can actually produce.
All live in [`error::rejection`](../crates/kynos/src/error/rejection.rs).

| Type | Statuses | Raised by |
| --- | --- | --- |
| `PathRejection` | 400, and 422 where a problem asks for it | `Path<T>` |
| `QueryRejection` | 400, and 422 where a problem asks for it | `Query<T>`, `QueryString<T, M>` |
| `HeaderRejection` | 400, and 422 where a problem asks for it | `Headers<T>` |
| `CookieRejection` | 400, and 422 where a problem asks for it | `Cookies<T>` |
| `BodyRejection` | 400, 408 with `server`, 413 where no `BodySize` or `Decompression` covers the operation or the extractor bounds part of the body itself, as `MultipartForm` does, 415, 422 | every body extractor, and `OneOf<L, R>` |
| `NegotiationRejection` | 400, 406 | `Accept<T>` |
| `RangeRejection` | 416 | `Range<T>`'s `select`, `apply`, `select_parts` and `apply_parts`, and `Served::deliver` |
| `ConnectInfoRejection` | 500 | `ConnectInfo`, on a connection with no IP peer |
| `AuthRejection` | 401, 403, and 503 where the scheme opts in | an `Authenticator` or `Authorizer` whose `Error` it is |
| `GuardRejection<E>` | `E`'s, beside the guard's own 401, 403, and 503 where the scheme opts in | `Auth<S>`, `MaybeAuth<S>`, `Scoped<S, R>` |

The split is the whole point. A single shared rejection type would be *sound* —
it satisfies `emitted ⊇ observable` — but every operation would advertise every
status any extractor can produce, so a handler reading one path parameter would
claim it might answer 401. A document that says everything says nothing, and a
401 on an endpoint with no authentication is not a harmless over-approximation:
it is the kind of claim a client generator turns into dead retry logic.

`BodyRejection` keeps 400 and 422 apart deliberately. A client can retry
neither, but only one of them means its serializer is wrong.

A schema failure says what was wrong in `errors`, an array of
`{pointer, detail}` objects, and the status it answers with declares that
member: required on the body's 422, which only a schema failure sends, and
optional on a parameter's 400, which an undecodable value sends without it.
The entry is `error::problem::PointerError`, public so an application reporting
violations of its own sends and declares the same shape.

**A broken bound answers with the problem its type names.**
`Schema::CONSTRAINT_PROBLEM`, set by `#[schema(constraint_problem = ...)]` on
the type, is the whole problem a value of that type answers with when it breaks
a bound it declares, so an application publishing its own problem catalogue
keeps Kynos enforcing what the document declares. A `ConstraintProblem` names
the `type`, and may name the `title` (the status's reason phrase by default), a
422 for a parameter as for a body, and a `detail` naming the first failure and
counting the rest (the rejection's sentence by default); `errors` lists every
failure either way. It is one `const` value rather than a `const` per part,
which could disagree, on a trait the application already implements for the
value, the `Scopes::FORBIDDEN_TYPE` shape above. The type read is the one the
input decodes: a body extractor's `T`, a `QueryString`'s `T`, a derived
parameter group, else its field's type. A member naming a problem of its own
does not override the body holding it, and `Option`, `Box`, `Arc`, `&T` and
`Cow` answer as their `T`. The rejection's `Schema` variant carries the problem in `problem`, as
`AuthRejection::Forbidden` carries its URI, rather than a second variant, since
a parameter's `Schema` is already nothing but a broken bound. A type an
`ApiError` also publishes takes the title it publishes there, since one type
reaching clients under two titles is what RFC 9457 §3.1.3 rules out.

**The status is the input's unless the problem asks otherwise.** A body answers
422, and a parameter 400, since its value is part of the request's target
rather than its content (RFC 9110 §15.5.21). `ConstraintProblem::unprocessable`
answers a parameter with 422 too, for a catalogue defining one validation
problem at one status. A parameter rejection's `statuses()` therefore names
422, as `AuthRejection`'s names its opt-in 503, while its own `Responses`
declares the 400 alone: the extractor whose type names such a problem declares
the 422, so an operation declares one only where it can be sent.

A parameter group's own `#[schema(constraint_problem = ...)]` answers every
field of `Query<T>`, `Path<T>`, `Headers<T>` and `Cookies<T>`, over the problem
a field's type names, which answers only where the group names none: the value
holding a bound answers for it, as a body's type does for its members, so one
group reads alike as a `Query<T>` and as a `QueryString<T>`. A bounded `u32`
field thus answers with the application's problem without a newtype naming
it. Such a group says a `#[param(default)]` or `#[param(flatten)]` to serde
too, which the `Schema` derive holds it to, as
[`schema.md`](schema.md#parameter-values) sets out.

What a body that does not decode into `T` sends is unchanged: `about:blank`,
since no bound was consulted. Each input therefore declares a choice at its
status — the named problem beside the `about:blank` its rejection declares,
both sending `errors` — or the named problem alone at a parameter's 422, read
from the type through `RequestContent::constraint_problems` and each parameter
trait's `constraint_problems`, which the parameter derives write.

An application that takes a value unchecked, to fold its failures into a
problem of its own beside checks no schema states, holds it to its bounds with
`Violations::of` rather than restating them.

**A JSON struct body is read only from an object.** `serde`'s derive also reads
a struct from an array of its members, and from `[]` where every member
defaults, so a merge-patch body would answer `[]` as if it were `{}` although
the schema says `type: object`. `Json<T>`, `JsonAs<M, T>` and each `JsonLines`
or `JsonSeq` record refuse an array wherever `T` reads a struct — at the top
level, as a member, a sequence element, a map value or an enum variant's
content, through `Option` and newtypes too — with a 422 before any of its
members is read; a document that is not well-formed JSON stays a 400. What
`serde` buffers before choosing a type is still its own to read: an untagged or
internally tagged enum, and every member of a struct that flattens one. A
`QueryString<T, M>` document is read by the same rule, and answers its refusal
with the 400 every undecodable query string gets.

**A JSON `serde` failure is keyed where it happened**, as a broken bound is:
`{"inner": {"count": "x"}}` at `/inner/count`, `[{}, []]` for `Vec<Struct>` at
`/1`, and a `JsonLines` or `JsonSeq` record's under its index, `/N/...`. The
reader records the path only as a failure unwinds through the members and
elements it passed, so the two halves of one 422 mean the same thing by a key.
A missing member is its object's failure; an unknown one, under
`deny_unknown_fields`, is its own. A member is named as its key reads,
unescaped then RFC 6901-escaped, and a number or boolean key as the value read.
A variant's content is keyed under the variant's name once it is read; content
of the wrong kind and a variant the enum lacks are keyed at the enum, since
`serde_json` reports them alike for a bare `"Variant"` string, which names no
member. A failure in what `serde` buffered is keyed at the buffered value. A
`QueryString<T, M>` that does not fit names the same pointer in its 400's
detail, the one place it has for it.

The path costs nothing on a document that reads: an unescaped key is borrowed
from the body, and the keys `serde_json` has to unescape share one buffer, so
a document's escaped keys allocate once between them
(`crates/kynos/tests/alloc_codecs.rs` holds both).

`RangeRejection` is the one raised by a *method* rather than by extraction.
[`Range<T>`](../crates/kynos/src/response/range/mod.rs) is infallible — RFC 9110
§14.2 answers every unusable `Range` field by ignoring it, so a bad field is a
200 and not a 400 — and the 416 arises only for a range request that cannot be
satisfied: once the field meets a representation it cannot be applied to.

That is why the argument declares nothing but the parameter. A `Range<T>`
contributes no rejection, so the 416 reaches the document through the handler's
return type and is declared on exactly the operations that can produce one; a
handler that reads the field and answers whole, which §14.2 allows outright,
advertises no 416 at all. Declaring it from the argument instead would be the
"413 no operation could produce" shape [`testing.md`](testing.md) records.

It is also the second rejection whose response is more than a problem document:
§15.5.17 asks a 416 to state the representation's length in `Content-Range`, so
the rejection carries that length and writes the field itself, as
`AuthRejection` does for `WWW-Authenticate`. Unlike `AuthRejection` it also
*describes* that field, because the `unsatisfied-range` grammar is fixed and
there is no per-operation string for a `Describe` to supply — which is what lets
the header travel with the status wherever the status is declared from.

[`PreconditionFailed`](../crates/kynos/src/error/precondition.rs) is the 412
a handler refuses a failed `If-Match` with, and is declared the same way, for
the same reason: `IfMatch` is an infallible header group, and the condition
fails only against the representation the handler reads, so only the
operations whose return type names the 412 declare it. It is not a rejection
but a refusal, built as the ones Kynos's interceptors answer with: an
`ApiError` holds it in a transparent variant, `T: ProblemType` names its type,
and an application's own interceptor may answer with it under the policy.

`AuthRejection`'s 503, an unreachable credential store, is declared by the
guard rather than the type: only the guard knows its scheme, and only a scheme
setting `MAY_BE_UNAVAILABLE` can produce one, so the type declaring it would put
a 503 on every guarded operation. See
[`security.md`](security.md#an-unreachable-store-is-a-503-and-the-scheme-opts-in).

`AuthRejection` is the one rejection whose problem `type` is not fixed.
`AuthRejection::forbidden_as(type_uri)` puts an application's own URI on a 403,
because only the application knows which of its rules refused; the 401 has no
counterpart and is not getting one, since which credential check refused is a
fact a client cannot act on. The argument is a `&'static str` and the
constructor is a `const fn`, so a URI built from the request cannot be spliced
in without deliberately leaking it.

What the operation *declares* for that 403 depends on whether a **type** named
the URI. `AuthRejection` itself carries no scope set, so its 403 stays the
shared `Problem` component — the only claim true of both bodies it may carry,
and what `Auth<S>` and `MaybeAuth<S>` therefore declare, unless every member
of `S` is a `Scoped<_, R>` whose sets name one URI: that 403 narrows as
`Scoped<S, R>`'s does, read from the members by the guard's own description.

`Scoped<S, R>` declares the same two failures read against the scope set that
demanded them. Where `R` names a `Scopes::FORBIDDEN_TYPE` the 403 narrows to a
`oneOf` of that URI and `about:blank` — both, because
`AuthRejection::forbidden()` stays available to every authorizer and declaring
only the named one would say less than the operation sends.

**The narrowing is read by the guard, and only the guard contributes the
status, for the union rule's reason.** Were the wide 403 `AuthRejection`
declares contributed beside a narrowing done elsewhere, *a side that admits
every problem document wins outright*. So a handler merges no guard
rejection's `Responses`, and every guard raises one `GuardRejection<E>`, which
carries the challenge it owes, whatever its scope set. An authenticator's own
`Error` is the exception: no scheme constrains it, so the guard declares every
response it declares beside its own, except that an `AuthRejection` it holds in
a transparent variant declares the guard's own refusals there, so its wide 403
cannot win.

The rest of the reasoning is in
[`security.md`](security.md#a-403-may-name-itself-a-401-may-not).

An extractor that cannot fail says so with `Infallible`, whose `Responses`
implementation contributes nothing — among them
[`Inject<T>`](../crates/kynos/src/di/inject.rs),
[`MatchedPath` and `Connection`](../crates/kynos/src/extract/connection.rs),
[`Forwarded`](../crates/kynos/src/http/forwarded.rs),
and [`Link<E>`](../crates/kynos/src/extract/link.rs). For `MatchedPath`,
`Forwarded` and `Link<E>` this is a fact about ordering — a route has already
matched and the forwarding fields been resolved by the time a handler argument
is built, and a router whose link has no target refuses to build. `Connection`
reports the in-process address where no socket carried the request.

`ConnectInfo` is the one connection extractor that can fail, and its 500 is
declared rather than hidden. It promises an IP peer, which a Unix domain socket
connection does not have. Reporting `0.0.0.0:0` there would be an address every
log line and rate-limit bucket believes, and an `Option` would put a branch
for every IP-only deployment into every handler. A handler that runs over
either transport takes `Connection` and matches `Connection::peer`.

## The policy over the problems Kynos renders

A rejection is Kynos's type, so an application whose problem contract gives
*every* problem its own `type` and title, or a member — a stable code a client
localizes offline, the request ID — has no field to put them in.
`Router::problems::<P>()` installs one
[`ProblemPolicy`](../crates/kynos/src/error/members.rs) that sends and
declares both from one place, so the description cannot drift from the wire
(RFC 9457 section 3.2):

- `P::identity(origin, status)` names the `type` and title of a problem Kynos
  would send as `about:blank`, from a `ProblemOrigin` saying which part of
  Kynos refused (a path parameter, the body, a credential, the router) and
  the status. It reads nothing else, because those two are all a response's
  description knows too: the `type` a response's schema narrows to is the
  `type` it sends, and the title is that branch's summary. A problem that
  already names a type keeps it, since an interceptor's `ProblemType`, an
  authorizer's `forbidden_as` or a constraint's named problem is the more
  specific answer.
- `P::members(cx)` produces the members, read from a `ProblemCx`: the problem
  as the identity left it, its origin, and the head the operation saw,
  interceptors' extensions included. Each accessor reading the head answers
  `None` for an interceptor's own refusal and a recovered panic, which are
  rendered after the request moved away (below), so the compiler makes a
  policy say what those carry. `type Members = ()` sends and declares none.

One trait rather than an identity hook beside a members hook, so there is one
setting to find, and no order between two to learn. An identity read from the
whole `ProblemCx` would need a second, static answer for the description to
declare, and the two could disagree; reading only what the description knows
makes that impossible.

**What it reaches.** Every problem Kynos renders while the request head is in
hand: each rejection a handler's argument or guard raises, the 400 an
interceptor's `Reads` header group answers with, an asset endpoint's 416, the
404, 405 and 501 under `FallbackPolicy::Problem`, a CORS preflight's 405 and
501 for an `OPTIONS` that is not one, and the 400 a `QUERY` naming no media
type gets. And two rendered after the head is gone, under
`ProblemOrigin::Refusal` and `ProblemOrigin::Panic`:

- The refusal of every interceptor Kynos ships — `BodySizeExceeded`,
  `BodyRefused`, `TimedOut`, `AtCapacity`, `RateLimited`, `RateLimitedFields`,
  `CrossSite`, `UntrustedHost`, `NotAcceptable` and `Undecodable`. It is
  rendered where the refusing interceptor's future settles, so every
  interceptor outside it, a compressing or a localizing one, sees the problem
  the client receives rather than one rewritten after it. The interceptor took
  the request by value, so `ProblemCx` reads no head; keeping a copy would
  cost every request through every interceptor.
- A recovered panic's 500, at every scope a recovery branch covers. The
  request moved into the future that unwound, so the same holds.

The policy reaches both through the chain the router starts, as one pointer
to its two functions, and through the routed request where an endpoint runs
its own interceptors or recovers its own panic.

Each such response an operation declares narrows its branch to the identity
`P` names for it, and to `P`'s members, required as `P::Members`'s schema
requires them; the wide 403 `AuthRejection` declares stays wide, since it
already admits both. The router's and the preflight's answers belong to no
operation, so they are sent and declared nowhere, as they always were.

**What it does not reach**, which is sent and declared as it would be without
it, and why:

- An application's own `ApiError`, which names its own type and title and has
  `#[problem(extension)]`. That includes the error an application's
  `Authenticator` fails with: a guard sends every refusal through it, its own
  401 for an absent credential included, and declares each as that error
  renders it.
- A rejection a handler *returns* (a `RangeRejection` from `Range::apply`) and
  a ranged `Delivery`'s 416, which the handler renders before it returns.
  Rendering either with the request would keep the head borrowed across the
  handler's own await, eight bytes in every endpoint future
  ([`tests/alloc.rs`](../crates/kynos/tests/alloc.rs) holds that width), and
  declaring it would need a served form of every return type that can hold
  one.
- A `Short` an application's own interceptor writes, `refusal_problem` and
  `refusal_response` included, and a Kynos refusal an application holds in its
  `ApiError` or returns from a handler: each is the application's to type, as
  its `ApiError` is.
- A 500 that replaces a response already produced: a body or header group that
  would not encode, the policy's own members failing to serialize, and an
  unchecked layer's lost continuation. Each answers a failure to send, and the
  second must not recurse into the policy that failed.

**Sending and declaring are one switch.** A rejection reaches the request only
where the handler renders it, so `IntoResponse` and `Responses` carry a hidden
pair the handler calls for an argument's or guard's rejection instead of the
public methods, and `ShortCircuit` carries a second the interceptor chain calls
for a refusal. A type overriding both halves of a pair sends and declares the
policy's identity and members; every other type, an `ApiError` holding a
rejection transparently included, does neither. A status two contributors share keeps a member
required only where both send it, by
[the union rule](#what-the-declared-response-narrows-to).

**What `P::Members` must be.** `()`, or an object naming each member as a property — a struct
deriving `Schema` and `Serialize`, with no `flatten`. A member named like one
RFC 9457 registers, or `errors`, is a `ProblemMemberReserved` violation while
the router is described, and a schema of another shape is
`ProblemMembersNotObject`. A value whose `Serialize` fails answers 500 in place
of the problem, as an `ApiError` member does. Set on the root router: a nested
one's is a `NestedRouterPolicy` violation, as for every application-wide
policy.

**What it costs.** Without it, the lookup a rejection makes once it has
refused, and eight bytes in the future of an endpoint whose last argument
reads a body: the handler keeps the head it lent that extractor, to render its
rejection ([`nfr.md`](nfr.md#routing) records the width). With it, a routed
request, and one no operation answers that the root router's interceptors
see, carries one extension more, holding two function pointers: its own block,
since `http::Extensions` boxes every value, so an application that did not ask
for a policy does not pay it. Every chain carries a pointer to the policy,
whether one is installed or not: 8 of the dispatch future's bytes, and 8 in
each interceptor's future, since each holds the `Next` that hands the pointer
down the chain ([`nfr.md`](nfr.md#routing)); an endpoint that
runs interceptors of its own or recovers its own panics looks the extension up
once per request.

## What is not an error type

**Interceptor statuses.** A status an interceptor refuses with — a 429 from
[`RateLimit`](../crates/kynos/src/middleware/rate_limit/mod.rs) or a 503 from
[`Concurrency`](../crates/kynos/src/middleware/limits/concurrency.rs), among
others — belongs to the interceptor, which returns a response directly and
declares it through its `Interceptor::Short`. Those statuses are not extractor rejections and have no rejection
variant; an interceptor builds a `Problem` itself, through the same
`refusal_problem` that the type it names is read from. See
[`middleware.md`](middleware.md#declaring-is-not-describing).

**[`kynos::Error`](../crates/kynos/src/error/mod.rs).** The framework's own
failure, raised while a router is built or a server runs — never as the answer
to a request. It is what `Router::openapi`, `Router::build` and `Server::serve`
return, and it never reaches a client.

**`kynos::Result`.** Its defaulted `E = Error` is for those build-time paths.
A handler writes a plain `Result<T, E>`; the alias in that position would
suggest a relationship to the framework error type that does not exist.

## The build failure reports through the application

Kynos ships no error reporter: no `Debug` renderer, no `.context()`, no
backtrace. `main` is where a build failure is rendered, and that is the
application's to choose — `anyhow`, `eyre`, `color-eyre`, or a plain
`Box<dyn Error>`.

What Kynos owes them is one property, asserted in
[`tests/reporting.rs`](../crates/kynos/tests/reporting.rs):

> `Error` implements `std::error::Error + Send + Sync + 'static`.

That is exactly the bound `impl From<E> for eyre::Report` requires, so it is
what decides whether an application can `?` a `kynos::Result` out of `main` at
all. It is also what makes the cause chain worth keeping: those crates render a
failure by walking `source()` recursively, and `anyhow` supplies a backtrace
when the underlying error provides none — which Kynos cannot do on stable, since
`Error::provide` is unstable and `thiserror`'s `#[backtrace]` needs nightly.

**Policy: a `From` into `Error` is a promise that the source alone is the whole
story.** `TlsError` earns one because every variant names both what was being
configured and what was wrong with it. A bare `std::io::Error` does not, because
it cannot say what was being opened — which is why `Error::Io` was removed and
why the io failures the framework actually raises go through `ServerError::Bind`
and friends, each naming its address. `serde_json::Error` converts into a
variant of its own, so the conversion is what records that the JSON emitter
failed. `Error::Yaml` is transparent instead, because `YamlError` already says
which encoding failed.

**Policy: a cause is kept as a `source()`, not formatted into a `String`.** Two
exceptions, and both are stated where they apply. A value rendered in a *list*
must have a self-contained `Display`, so it carries no cause that would
duplicate it — `Error::Invalid` names every violation in its message because a
chain holds one error and a validation run produces a set, and `Violation` does
the same one level down. And `SpecError::MalformedAnnotation` keeps text because
its cause is a `serde_json::Error`, which is neither `Clone` nor `PartialEq`, so
holding it would cost the derives the property tests rely on.

Where a cause is kept but its type should not escape, it is boxed:
`TlsError` holds `Box<dyn Error + Send + Sync>` so a rustls failure stays
walkable without rustls's semantic version becoming Kynos's, or its name
appearing outside `server/tls/`. `kynos_openapi::emit::yaml::YamlError` holds the
YAML library's error privately for the same reason: that library is pre-1.0,
and naming its error in `to_yaml` or `Error::Yaml` would make each of its
releases a breaking release of both crates.

## Where the union happens

`Handler::describe` contributes each argument's `Describe`, then each argument's
`Rejection` as a `Responses`, then the return type's `Responses`.
`Result<T, E>` unions the two sides on the way out, which is where a handler's
success and failure descriptions meet with no restatement anywhere.

Two of those contributions can name one status, and only one response can be
filed under it. `OperationCx::add_responses` keeps the entry already declared,
except where both it and the arriving one are problem documents narrowed to the
types they publish — the one conflict that means something beyond precedence,
since two problem responses under a status are two branches of a choice over the
same component, as [what the declared response narrows to](#what-the-declared-response-narrows-to)
describes, including when one side narrows nothing. `Result<T, E>` is not that case and does not get the exception:
a success representation and a problem document are branches of nothing, so the
success side wins as it always has.

The scoping reason this lives in `Handler::describe` rather than in `Describe`
is recorded in [`handlers.md`](handlers.md#where-the-rejection-union-happens).

## Localization

RFC 9457 asks for it directly. Section 3.1.3 says a problem's `title` "SHOULD
NOT change from occurrence to occurrence of the problem, **except for
localization** (e.g., using proactive content negotiation)", and section 4.2.1
says the same of the reason phrase an `about:blank` problem carries.

**Kynos negotiates the language and ships no catalogue.**
[`response::language`](../crates/kynos/src/response/language/mod.rs) chooses the
tag and writes `Content-Language`; the strings are the application's. That split
is [`architecture.md`](architecture.md)'s third invariant applied to text, and
the refusal it rests on is recorded there.

### It is an interceptor, and it has to be

`IntoResponse::into_response(self)` takes no context, and an extraction
rejection short-circuits to a response before any handler runs. **There is no
point in the pipeline where a request and an application's `Problem`
coexist.** [`problems`](#the-policy-over-the-problems-kynos-renders) is one
for Kynos's own, and its title is one per problem type, not per language. So
localizing an error is something
done *to* a finished response, and an interceptor is the only thing that holds
one.

That is a design constraint rather than a preference, and it has a payoff: an
interceptor reaches every problem the service can produce, because a rejection's
response travels back up through `Next::run` like any other. One that translates
an application's own `#[derive(ApiError)]` translates Kynos's 400 for a
malformed path parameter by the same code, without naming it.
[`examples/localized_errors.rs`](../crates/kynos/examples/localized_errors.rs)
is that, in about sixty lines of public API.

The cost is a JSON round trip on the error path — the shape `Compression`
already has, on a path that is not hot.

### What a catalogue is keyed by

By the problem *type*, which is what section 3.1.3 makes `title` a property of.
The status belongs in the key too: a variant with no `#[problem(base = ...)]`
is `about:blank`, so the rejections the framework raises share one URI and are
told apart only by their code. The one exception is a 403 an application named
with `AuthRejection::forbidden_as`, which is keyed by that URI like any other
type. An error type that wants a localized title of its own therefore needs a
`base`, which is the one place that key earns its keep beyond tidiness.

A type the catalogue has no entry for keeps the title it already carried, rather
than losing one. That is what makes adding a language additive.

### Two things the framework will not do

**It ships no translation of its own reason phrases.** `Problem::new` writes
`StatusCode::canonical_reason`, in English. Translating those is forty-odd
phrases in however many languages, and no CI job could hold them correct — the
same objection [`architecture.md`](architecture.md) makes to a media-type
database, except that a mistranslation cannot be caught by sampling *or* by a
property test. The downside is asymmetric as well: a wrong title in a language
a reader trusts misleads them, where an English one merely fails to help. An
application that wants them replaces them from its own catalogue.

**It does not localize `detail`.** That member comes from `Display`, so
translating an interpolated sentence means owning argument reordering, plural
categories and gendered agreement — a message-format model, which is `fluent` or
`icu` and a row the dependency table does not have. RFC 9457 section 3.1.4
points the other way regardless: consumers "SHOULD NOT parse the `detail` member
for information", and the channel that is meant to be read by a machine is
`type` together with the extension members. An error that needs a localized
sentence should carry what the sentence is *about* as extensions and let the
client render it.

## Rules

| # | Rule | Enforced by |
| --- | --- | --- |
| 4 | No status is chosen at run time | `IntoResponse` is unimplemented for `StatusCode`, `String`, `&str` and tuples of them; `Responses` is unimplemented for `Problem` |

Anti-pattern 4's other half — that a handler's several statuses come from
`#[derive(Reply)]` — is homed in [`handlers.md`](handlers.md#status-is-a-type).
This document owns the error side of the same rule.

## Rationale

*Non-normative.*

### Why `statuses()` is a `const` and not derived from `into_problem`

Reading the status set off the conversion would require running it, and a
description you can only obtain by executing the program is one you cannot check
in CI — the same argument
[`middleware.md`](middleware.md#declaring-is-not-describing) makes for contributions
being inert data. Declaring the set separately admits the failure mode where it
disagrees with the conversion, which is why the derive computes both from the
same attributes rather than trusting an author to keep two lists aligned.

### Why the derive is the only bridge

Making `IntoProblem` implementable by hand and useless on its own is an
unsatisfying pair. The alternatives were worse: a blanket implementation does
not compile, a `macro_rules!` bridge adds a second exported spelling for one
concept, and sealing `IntoProblem` would remove the ability to name the trait in
a bound or read what the derive produced. Leaving it public and inert keeps the
derive's output inspectable, which is the property that makes the generated code
reviewable.

### Why problem details rather than a Kynos envelope

There is an obvious pull toward a richer error type — one carrying a code enum,
a retry hint and a field-error list as first-class members. RFC 9457 already
allows all three as extension members, and choosing the standard means generated
clients, API gateways and error-reporting tools understand the shape without
configuration. The cost is that `extensions` is a `BTreeMap<String, Value>`
rather than something typed, which is a real loss at the edges and the reason
`#[problem(extension)]` exists: the map is an implementation detail of the wire
form, not the way an author is expected to write an error.

### Why `kynos::Error` is not `anyhow::Error` or `eyre::Report`

eyre is a fork of anyhow, and the two share the representation that makes them
attractive here: a one-word narrow pointer, a blanket `From`, and a `Debug` that
prints the whole chain.

Neither implements `std::error::Error`, and that is structural rather than an
omission — a blanket `impl<E: Error + Send + Sync + 'static> From<E> for Self`
collides with core's reflexive `impl<T> From<T> for T` the moment the type
implements `Error`. A design picks one or the other.

That decides it. `impl From<E> for eyre::Report` requires
`E: StdError + Send + Sync + 'static`, so re-exporting `anyhow::Error` as
`kynos::Error` would stop an application wrapping its own `main` in eyre — the
case the type exists to serve. A newtype could implement `Error`, but hits the
same wall for its own blanket `From`, so every conversion is hand-written
anyway, while pattern matching is lost.

[`architecture.md`](architecture.md#dependencies) closes the question
independently: *"a crate absent from it is not a candidate, and 'can we add X?'
is answered by naming the row X displaces"*. The only `Errors` row is
`thiserror`, ambient because it *"is a derive that reaches no public
signature"*. An anyhow-shaped crate is the opposite — its type **is** the public
signature — so it displaces nothing.

The conclusion is not that Kynos should build its own reporter. It is that Kynos
should be a well-behaved `std::error::Error` and let the application's reporter
do the rendering, which is less code and a better result than either.
