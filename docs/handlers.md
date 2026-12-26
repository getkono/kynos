# Handlers

## The rule

Every handler argument implements
[`Describe`](../crates/kynos/src/extract/describe.rs). There is no second kind
of argument and no exemption.

An argument that contributes nothing to the contract says so, by implementing
`Describe` with an empty body:

| Argument | Describes | Because |
| --- | --- | --- |
| [`Inject<T>`](../crates/kynos/src/di/inject.rs) | nothing | application state has no wire form |
| [`MatchedPath`](../crates/kynos/src/extract/connection.rs) | nothing | it is the `paths` key, already in the document |
| [`ConnectInfo`](../crates/kynos/src/extract/connection.rs) | nothing | it is a property of the connection, not the API |
| [`Connection`](../crates/kynos/src/extract/connection.rs) | nothing | it is the connection itself — peer, local address, TLS — not the API |
| [`Forwarded`](../crates/kynos/src/http/forwarded.rs) | nothing | it is what the deployment's proxies say about the connection, not the API |
| [`Option<AssignedId>`](../crates/kynos/src/middleware/request_id.rs) | nothing | the header it arrives in is the covering `RequestId`'s to describe; an operation no `RequestId` covers reads `None` |
| [`Draining`](../crates/kynos/src/server/lifecycle.rs) | nothing | it is the server's state, not the API |
| [`Readiness`](../crates/kynos/src/server/lifecycle.rs) | nothing | it is the server's state, not the API; a probe's 503 is its own operation's to declare |

[`Link<E>`](../crates/kynos/src/extract/link.rs) adds nothing to the document
either — another operation's `paths` key is already there — but its body is not
empty: it records the link, so the router refuses to build when it cannot
resolve `E`.

An empty body is a **claim**, not a skipped step: it asserts that a consumer
cannot observe this argument. That distinction is the entire difference from
tools that infer a description from axum handlers, where an extractor need not
describe itself at all and a document therefore acquires silent holes.

The consequence worth stating plainly: **there is no extractor that yields the
whole request.** No `Request`, no `Body`, no `HeaderMap`. Those are the holes.

## `Handler<C, A>`

[`Handler`](../crates/kynos/src/handler/mod.rs) is implemented for `async fn`s
of up to sixteen extractors, optionally after one guard. `C` is the application
context; `A` is `(Marker, T1, .., Tn)`, or `(Guarded, Marker, G, T1, .., Tn)`
for a guarded handler.

| Slot | Bound | Notes |
| --- | --- | --- |
| Marker | [`ViaRequest`] or [`ViaParts`], led by [`Guarded`] when there is a guard | never written by hand; `()` when the handler takes no arguments, `(Guarded, G)` when it takes only a guard |
| `G` | [`Guard<C>`](../crates/kynos/src/security/mod.rs) | the first argument, and at most one: `Auth`, `MaybeAuth` or `Scoped` |
| `T1..Tn-1` | `FromRequestParts<C> + Describe` | read the request head |
| `Tn` | `FromRequest<C> + Describe`, or `FromRequestParts<C> + Describe` | the last argument alone may consume the body |
| return | `IntoResponse + Responses` | one says what goes on the wire, the other what the document claims |

[`ViaRequest`]: ../crates/kynos/src/handler/mod.rs
[`ViaParts`]: ../crates/kynos/src/handler/mod.rs
[`Guarded`]: ../crates/kynos/src/handler/mod.rs

The marker carries no information a caller supplies — it is inferred at every
call site — and exists only so the four implementations per arity are
disjoint. A function of `n` arguments matches the body-consuming and the
head-only shape, with and without a guard, and coherence has no other way to
see the difference. Arities 0 through 16 are emitted by
[`handler/impls.rs`](../crates/kynos/src/handler/impls.rs), which is private
precisely so the arity macro does not leak.

The guard's slot is fixed for the reason the body's is: an implementation
exists for one guard and for none, and for nothing else, so a second guard is a
compile error. [`security.md`](security.md#one-guard-per-operation) says why
that matters to the description.

The bounds are the whole enforcement mechanism. An argument that cannot
implement `Describe` has no way into a signature, and a return type that cannot
implement `Responses` has no way out.

**A consequence of the marker scheme:** a type implementing both `FromRequest`
and `FromRequestParts` makes `A` ambiguous at the call site, because the handler
would satisfy both implementations for the same arity. No Kynos type does. A
downstream type that implemented both would be unusable as a last argument until
one of the two implementations was removed.

## Where the rejection union happens

What `Handler::describe` contributes, in what order, and what happens where two
contributions name one status is [`errors.md`](errors.md#where-the-union-happens)'s.

**The rejection half lives in `Handler::describe`, not in `Describe`.** The
reason is a scoping fact rather than a preference: `Rejection` is an associated
type of `FromRequestParts<C>`, chosen per context type, and `Describe::describe`
is a static method that cannot name `C`. `Handler::describe` is the only place
where the argument type and the context type are both in scope, so it is the
only place the union can be taken at all.

That is what makes *emitted ⊇ observable* — the invariant
[`middleware.md`](middleware.md#soundness-not-exactness) states — mechanical
rather than a convention every extractor author has to remember. An extractor
cannot forget to document its own failures, because it was never asked to.

## Status is a type

There is no way to choose a status at run time.

| Type | Status | Notes |
| --- | --- | --- |
| [`NoContent`](../crates/kynos/src/response/status.rs) | 204 | |
| [`Created<T>`](../crates/kynos/src/response/status.rs) | 201 | `location` is a required field, not an option |
| [`Accepted<T, L>`](../crates/kynos/src/response/status.rs) | 202 | `Accepted::at` makes `L` a `Location`, the status monitor; `Accepted::new` leaves it `()` |
| [`Redirect<CODE>`](../crates/kynos/src/response/status.rs) | `CODE` | 301, 302, 303, 307 or 308 only |
| [`WithHeaders<T, H>`](../crates/kynos/src/response/headers.rs) | `T`'s | `H` implements `HeaderParams`, usually by deriving it, so `Response.headers` is complete |

`Created<T>` and `Accepted<T>` re-key the response `T` describes for itself: a
body's 200 becomes the wrapper's status and carries its representation across.
A body answering 4xx or 5xx — a `Reply` variant's 409, or a `Json` that failed
to serialize — keeps its own status, and `Created` sends no `Location` with it:
nothing was created, and a problem's `status` must match the one sent (RFC 9457
§3.1.2). Any other body describing no 200 — a `Reply` enum naming its own
statuses, say — still reaches the wire under the wrapper's status, so the
wrapper takes that body's representation where the body declares exactly one
response outside 4xx and 5xx: that one response is everything the body sends
under the wrapper's status, and re-describing it promises nothing a value of
the body withholds. Where the body declares several, the wrapper declares no
content rather than choosing between promises it did not make — including
where only one of them carries content, since the others reach the same status
carrying none.

`Created`, `Redirect` and `Accepted::at` carry a
[`Location`](../crates/kynos/src/response/status.rs), which exists because a
route attribute's `relative_uri` and a `Link`'s `uri` return an `http::Uri`,
and neither that type
nor `String` is Kynos's to write a conversion between. Naming the concept is
what lets a typed URI arrive without a call-site conversion. Each declares
the header `required`, so a `Location` is an RFC 9110 field value by
construction: a string is checked by `TryFrom` or `parse`, a literal by
`Location::from_static` (at compile time in a `const`), and a URI needs no
check. Refusing at construction rather than dropping the field when sending
keeps the description true. Nothing beyond the field is validated: a
`Location` value is a URI reference, and relative forms are legal.

A 202 may point at a status monitor (RFC 9110 §15.3.3) or not, so whether it
does is `Accepted`'s second type parameter rather than an `Option` field. A
description is read from the type alone, and an optional field would leave
every `Accepted<T>` declaring a `Location` it may never send, and `at` unable
to declare one required. `Accepted<T>` declares none and sends none;
`Accepted<T, Location>` declares it required and always sends it. Returning
`Accepted::at` from a handler typed `Accepted<T>` does not compile, so the
signature is the promise. `AcceptedLocation` is sealed over `()` and
`Location`, since each state decides a header the description declares.

`Redirect<CODE>` is bounded on `(): ValidRedirectCode<CODE>`, a witness
implemented for exactly those five codes. Both the trait and `()` are foreign to
a downstream crate, so the set cannot be widened from outside, and
`Redirect::<304>` fails to compile. That rules out answering a redirect with a
code that is not one; it does not choose among the five, so 302 where 307 was
meant still compiles.

An operation with several statuses returns an enum deriving
[`Reply`](../crates/kynos-macros/src/derive/reply.rs), one variant per status.
The derive rejects a struct, with a diagnostic pointing at `Created`, `Accepted`
and `NoContent`, because the point of `Reply` is a *closed set* and a struct has
one shape.

Each variant declares its own status, `#[reply(status = N)]`, between 200 and
599 — a 1xx is an interim response and a handler returns the final one. Two
variants may not share a status, which is where `Reply` is stricter than
[`ApiError`](errors.md): a problem carries a `detail` telling two occurrences of
one status apart, and a reply's variants are keyed by status alone. A variant's
fields are its response body, so it holds exactly one described type, or none
for the empty body — and none at 204, 205 or 304, whose responses RFC 9110
gives no content.

A variant marked `#[reply(status = N, response)]` holds a response type
instead, one implementing both `IntoResponse` and `Responses`, such as
`Created<Json<T>>`, so its headers (`Location`, a header group) come with it.
It writes itself and is moved to the variant's status, except a 4xx or 5xx it
answers with, which goes out unchanged because a problem's `status` must match
the one sent (RFC 9457 §3.1.2). It is described the same way: its own entry at
`N`, else its 200 re-keyed to `N`, and each 4xx and 5xx it declares under that
status, joined into the entry of any variant declaring the same one, so the
document describes every response the variant can send.

## Negotiation, on both sides

| Direction | Selected by | Type | Distinctness proved by |
| --- | --- | --- | --- |
| request | `Content-Type` | [`OneOf<L, R>`](../crates/kynos/src/extract/body/mod.rs) | [`Alternative<Rhs>`](../crates/kynos/src/extract/body/alternative.rs) |
| response | `Accept` | [`Negotiated<T>`](../crates/kynos/src/response/negotiate/mod.rs) | `Representations`, sealed |
| response | `Accept-Language` | [`Localized<T, L>`](../crates/kynos/src/response/language/mod.rs) | `Languages`, open |

`Alternative` is not a blanket trait. It is implemented only for pairs of body
wrappers whose media types are known to be distinct, so `OneOf<Json<A>,
Json<B>>` fails to compile instead of making dispatch order observable — no
description can express "whichever the router tried first". The implementations
are enumerated per codec pair and each is `#[cfg]`-gated at item level, because
a cross-codec pair needs both features and no single gate covers a group.

A body's media type is its type's. `Json<T>` is `application/json`;
[`JsonAs<M, T>`](../crates/kynos/src/extract/body/json_as.rs) is the same codec
under the `application/json` or `+json` type its marker names, so two versions
of a document are two distinct types in one `OneOf` or `Negotiated` rather than
a branch on a header. [`TextAs<M>`](../crates/kynos/src/extract/body/text_as.rs)
is `Text` under the type its marker names; it decodes only UTF-8, so a marker
stating another charset fails the build. That type is `text/*` unless the marker
states `charset=utf-8`, which is how a text format registered elsewhere, such
as `application/openmetrics-text`, is carried: RFC 6657's UTF-8 default reaches
only `text/*`, so elsewhere the charset is the only evidence the body is text.

Putting a body under a media type is a ladder of three rungs, each taken only
when the one before cannot carry the body:

| Rung | Carries | Validated by |
| --- | --- | --- |
| [`Binary<M>`](../crates/kynos/src/extract/body/binary.rs) | bytes, under any media type | nothing |
| `JsonAs<M, T>`, `TextAs<M>` | a typed JSON document or UTF-8 text, under a declared type | decoding it |
| [`Encoded<C, T>`](../crates/kynos/src/extract/body/codec.rs) | any other format, or JSON through another library, by a `BodyCodec` the application implements | its codec's decoding |

`Binary<M>` never checks its bytes against `M`: `M` is the sender's claim, and
checking it would need a parser per media type, a policy for which ones count,
and failure statuses no description states. Validation happens only where a
codec decodes, so a typed format is one with a codec, and serving a file stays
`Binary<M>`. Pairing a codec with a `Binary` of its own type fails the build.

A `BodyCodec` writes only the two conversions. Kynos keeps the 415, the body
limit, the content-coding refusal, the 400/422 split, `T`'s bounds, the 500 and
the description, so an implementor cannot skip any of them. What Kynos cannot
check is that `T`'s schema describes the codec's data form, which OpenAPI 3.2
reads a non-JSON body through; the implementor asserts it, and a codec whose
format cannot carry a value the schema admits refuses it rather than let the
document lie. A codec may also name `application/json`, which is how an
application reads and writes JSON with a library other than serde_json, and
[`architecture.md`](architecture.md#json-codecs-other-than-serde_json-refused)
records why Kynos does not do so itself.

[getkono/cbor-contenders](https://github.com/getkono/cbor-contenders/blob/a90acd698127684a95772cbcbaa1a89b3d38461b/README.md#using-the-worked-codec)
is the worked outside-codec example: a `BodyCodec` for `application/cbor`
through `Encoded<C, T>` that refuses, in `decode` and `encode`, every CBOR
value no derived schema describes (byte strings, tags, `undefined`, non-finite
floats, non-text keys), tested through Kynos, beside #989's harness.

The third row is the counter-case to the second, and the difference is the
specification's rather than a preference.
[`AcceptLanguage<L>`](../crates/kynos/src/response/language/mod.rs) *does*
contribute a parameter: OpenAPI names exactly three fields whose definition
shall be ignored — `Accept`, `Content-Type`, `Authorization` — and this is not
one of them. Nor is its trait sealed. A representation is a body type whose
`content` entry Kynos writes — an outside format joins through `Encoded`, whose
entry is still Kynos's — so an outside implementation of the trait would be an
entry nobody wrote; a catalogue is the opposite, and only the application knows
it.

What the two share is that the offer is a type, so the description cannot miss
an arm. `Localized` has no public constructor, which is what makes the emitted
`Content-Language` enumeration true: the only tag that reaches the wire is one
the negotiation chose from `Languages::TAGS`. Neither adds a status — a client
whose language is missing is served the default with `Content-Language` saying
so, never a 406.

Both response negotiators merge the field they read into `Vary` — `accept`
for `Negotiated`, `accept-language` for `Localized` — and neither describes
it: a shared cache reads `Vary`, and a client generator has no use for it.

[`Accept<T>`](../crates/kynos/src/response/negotiate/mod.rs) contributes **no**
`Accept` parameter, because the specification says a parameter definition for
that field shall be ignored. What describes the negotiation is the operation's
`content` map, contributed by the representation tuple; `Accept`'s own
`Describe` contributes only rejection responses, the 406 among them. The `Representation` and `Representations` traits are public and sealed by a
private supertrait against outside implementations, and open to outside codecs
through `Encoded`; the bound is still nameable by a program generic over what it
offers.

## A precondition on a change is the handler's

RFC 9110 §13.1.1 decides `If-Match` before the method is performed, against
the current representation, so no interceptor can evaluate it for a write the
way `Conditional` answers `If-None-Match` after a read. A handler takes
[`Headers<IfMatch>`](../crates/kynos/src/http/if_match.rs), reads the current
tag, and returns
[`PreconditionFailed`](../crates/kynos/src/error/precondition.rs) where
`IfMatch::holds` says no; the argument declares the field and the return type
the 412. `holds` takes `None` for a resource with no current representation,
which `*` does not hold for, and an absent field holds for anything, so a
handler requiring the condition checks `is_present` and answers its absence
itself.

`holds` compares strongly, as §13.1.1 requires, so no weak tag passes it. A
handler whose tags are weak because they name a row version rather than bytes
reads the condition instead: `is_any` for `*`, and `tags` for the listed tags,
which it can compare under its own lock. That comparison is then the handler's
to justify, and so is refusing a field that is present and lists nothing it can
read.

## Rules

The normative home for four of the [anti-patterns](../README.md#anti-patterns).
Each is a rule with a mechanical enforcement point.

| # | Rule | Enforced by |
| --- | --- | --- |
| 2 | No handler receives the raw request, its body, or its whole header map | `Describe` has no blanket implementation, and Kynos ships none for `Request`, `Body` or `HeaderMap` |
| 4 | No status is chosen at run time | the unimplemented impls [`errors.md`](errors.md#rules) lists; **#4** below says what a handler writes instead |
| 5 | `Accept`, `Content-Type` and `Authorization` are never header parameters | `#[derive(HeaderParams)]` rejects them by folded name, and names the right tool for each |
| 6 | No unconstrained body type | `serde_json::Value` and friends have no [`Schema`](../crates/kynos/src/schema/mod.rs) implementation |

**#2.** A handler that wants an arbitrary header declares it with
`Headers<T>`; a handler whose body genuinely is arbitrary says
`Unchecked<T>`, which annotates the schema and makes `Router::validate` warn.
Weakness is allowed; silent weakness is not.

**#4.** Status belongs to the return type. `#[derive(Reply)]` covers an
operation with several.

**#5.** The three field names are reserved because a parameter definition for
them *shall be ignored*, so declaring one is a claim no consumer will honour.
The remedies the derive names are: content negotiation for `Accept`, the
content map for `Content-Type`, and `#[derive(SecurityScheme)]` for
`Authorization` — so that enforcing a credential and describing it are one act.

**#6.** The rule also removes `usize` and `isize` (their width depends on the
build target, and a wire contract must not), `SystemTime` (serde emits a
seconds/nanos struct nobody wants as a contract), and `Box<dyn Trait>`. The
accepted and rejected sets, and the `format` each describable type carries, are
the mapping tables in the
[`kynos::schema`](https://docs.rs/kynos/latest/kynos/schema/index.html) rustdoc.

## Rationale

*Non-normative. This section explains the reasoning behind the rules above so
that revisiting them is possible on the merits.*

### Why sixteen arguments

The arity ceiling is a macro expansion cost, not a design statement. Sixteen is
where the cost of the implementations per arity stops being free and where no
real handler has been observed. The guard's slot sits outside the count, so a
guarded handler is not one extractor shorter than an unguarded one. A handler
approaching it is usually one that
should have grouped its parameters into a derived type, which is cheaper for the
description too: sixteen loose query parameters and one `Query<Filters>` emit
different documents, and the second is the one a client generator handles well.

### Why the marker is a type rather than a const

`ViaRequest` and `ViaParts` are uninhabited enums, so they cost nothing at run
time and cannot be constructed by accident. A const generic would have worked
equally well for disjointness and would have appeared in every diagnostic as a
bare integer. An error mentioning `ViaParts` at least names what it means: this
handler reads the head only.

### The empty `Describe` body as a design device

The alternative to `Inject<T>`'s `describe`, whose body is
`let _ = operation;` and nothing else, is exempting some arguments
from the trait entirely — which is what a second argument category would be.
That trade looks like tidiness and is actually a hole: an exemption is invisible
at the call site, whereas an empty body is a line of code someone had to write
and a reviewer can see.
