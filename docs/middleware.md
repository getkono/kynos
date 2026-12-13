# Middleware

## The rule

A layer's type must declare everything it can do to a response that the
handler's type does not already say.

Everything below follows from that sentence. The mechanism is the
[`Interceptor`](../crates/kynos/src/middleware/mod.rs) trait's three associated
types, and the reason they are a closed set rather than an open one is that an
interceptor doing something the set cannot express is doing something OpenAPI
cannot describe.

| Associated type | What it declares | What it obliges |
| --- | --- | --- |
| `Short` | the responses it can answer with alone | `Err(Short)` is the only way to answer without the handler |
| `Adds` | the response headers it attaches | `Continued<Adds>` is the return type, so it must attach them — and `with_headers` is on `Continued<()>` alone, so it attaches nothing else |
| `Reads` | the request headers it consumes, and the 400 a failed decode answers with unless `DecodeHeaders::FALLIBLE` is `false` | it is handed that group decoded beside the whole `Request`, so `Reads` is the typed, described subset of what it reads rather than a limit on it |

**One group, once.** `with_headers` writes its group and then relabels the
`Continued`, so a second call could relabel back to the declared type with the
first group's fields already on the response, where `Adds::NAMES` — which is
what the conflict check compares — never sees them. It is therefore on
`Continued<()>` alone: `Next::run` yields one, `with_headers` consumes it, and
`Continued<G>` has no second call.

An interceptor wanting two groups declares one group naming both fields, the way
`ContentEncoding` names `content-encoding` beside `content-length`. That is not
a workaround — it is what makes the pair visible to the check.

**And a group writes only what it named.** `EncodeHeaders::encode` returns
whatever pairs it likes, so a hand-written group declaring `x-declared` and
writing `content-encoding` would escape the same way from inside. The single
writer both paths go through asserts the subset in debug builds. A subset, not
an equality: a group legitimately writes fewer fields than it declares —
`ContentEncoding` with no coding chosen, a `Cors` permitting no origin. `VARIES`
is outside it, since a `Vary` name is deliberately not in `NAMES`.

**A group that cannot encode is refused, not trimmed.** A derived group's field
is whatever its type's `ToString` renders, so a value carrying a control
character is no field value. Dropping that field would send a response its
description says carries it; `encode` returns `UnencodableHeader` instead, and
every writer — `with_headers`, `WithHeaders`, an `ApiError` failure's group —
answers 500 in place of the response, as a body that failed to serialize does.
`ETag` and `SetCookies` refuse the same way: an `ETag` that is no
`entity-tag`, and a `SetCookies` group holding one cookie that is no field
value, which refuses the whole group rather than sending the others. A
`Cache-Control` that is no field value is refused too: `Served` takes it at run
time, so `deliver` answers 500 in place of each response that would carry it;
an asset set and a `Directory` take a `&'static str`, so `cache_control`
panics where it is configured, before any response is served.

## Soundness, not exactness

The invariant is that the emitted document is a superset of observable
responses:

> emitted spec ⊇ observable responses

It is deliberately not equality. Exactness is unenforceable — a panic, an
unhandled 500, or an upstream proxy can all produce a response no type in the
program predicted — and soundness is the property consumers actually depend on.
A client that handles every documented response and encounters an undocumented
one has been lied to. A client that handles a documented response which never
occurs has merely written dead code.

Stating the weaker invariant is what makes it enforceable, and an enforceable
weak claim is worth more than an unenforceable strong one.

A HEAD is observed against the operation that answered it: its own `head`, or
the `get` of a path declaring none, whose responses describe the HEAD's with no
content (RFC 9110 §9.3.2).

## Why the declaration is the signature

Three properties, each load-bearing:

**It is inert data.** What an interceptor declares is read from its types, so it
is inspectable without running the service — or, for the parts that are `const`,
without running anything at all. If learning what the stack emits required
executing the stack, the guarantee would be gone: a document you can only obtain
by running the server is a document you cannot check in CI.

**It cannot disagree with behaviour.** There is no `contribution` method,
because a method returning a description beside a method producing responses is
two statements of one fact. `Short` is both the declaration and the only way to
answer; `Adds` is both the declaration and the return type. An interceptor that
declares a 401 it never sends, or a header it never attaches, does not compile.

**Conflicts are refused before a request runs.** Two interceptors covering one
route and both claiming 429, or both adding `x-request-id`, are a compile error
at the `intercept` or the mount bringing them together, wherever the types hold
both. Where one is the operation's own and no type holds it beside the other,
the router refuses the pair with `RouterError::InterceptorsCollide` from
`validate`, `openapi` and `build`. Those pairs are an operation's interceptor
against

- a `Group::intercept` written after the `mount` it came in through;
- an interceptor of any router over the group it is mounted in, in either order;
  and
- any scope's, where it was pushed into an
  [`Endpoints`](../crates/kynos/src/router/endpoint/set.rs) rather than kept by
  `from_routes`.

Two rate limits sending the same 429 with the same fields are the one pair
neither refuses, under [Two limits on one route](#two-limits-on-one-route).

[What the compile-time check cannot see](#what-the-compile-time-check-cannot-see)
says why, and what a hand-written `Endpoint` leaves unchecked. Below, two
interceptors being *refused* on one operation means whichever of the two
applies.

Both compare declarations — one `Short::STATUSES` against the other, one `Adds`
group's `NAMES` against the other — so a header written on a short-circuit
response is outside them, because it is in no `const`. That gap is named under
[what the framework computes](#what-the-framework-computes-and-what-it-does-not).
[`ContributionConflict`](../crates/kynos/src/middleware/contribution.rs) is a
different conflict: a security scheme registered twice under one name with
different definitions, which the router also reports when it is built.

*Covering one route* is the whole of it, and it is wider than *mounted on one
scope*. A router's interceptors cover the operations in every
group, nested router and endpoint beneath it, so a `Router::intercept` is
checked against the stacks those scopes brought with them as well as against the
router's own. That is what the fourth type parameter on `Router` carries;
[Composition](#composition) has the shape, and why what a group's operations
hold is checked as the router is built instead.

What it is *not* checked against is a sibling. Two groups covering different
operations may hold the same interceptor, and refusing that pair would be a
false positive rather than a stricter check — no request reaches both.

**It applies per-operation, after routing.** An interceptor mounted on a subtree
covers the operations in that subtree and nothing else. Scope in the document
matches scope in the router.

**The root router's own interceptors also cover its fallbacks.** The 404, 308,
405 and 501 the router answers when no operation does pass through them, so a
request id or a header every response carries reaches those too. A group's and
a nested router's do not: they cover operations, and a fallback is none. One
covering `Covers::BodyReading`, as `BodySize` and `Decompression` do, covers a
fallback only while a router interceptor beneath it may read the body
(`READS_BODY`), since
no handler reads that one. `Next::route` is `None` there, an interceptor keyed by the operation (`Cache`,
`RateLimit`) hands the response on untouched, and nothing is added to the
document — a fallback stays out of `paths`, as
[`routing.md`](routing.md#why-fallbacks-are-not-routes) says.

## Declaring is not describing

Every header an interceptor sets is *declared*, so the conflict check sees it.
Whether it is *described* is a separate question, answered by
`HeaderParams::DESCRIBED`.

`Content-Encoding` and the CORS set are defined by HTTP itself and handled by
every client without being told, so `ContentEncoding` sets `DESCRIBED` to
`false`, and so does `Cors` unless `document_response_headers` asks otherwise;
both stay out of the emitted document. This does not weaken anything: a second
interceptor touching one of those names is still refused. `Vary` is the
exception in the other direction — no interceptor group names it, so it is
neither described nor a conflict, and each group's `VARIES` is merged into the
one field instead. A static asset endpoint is not an interceptor: its response
group names `Vary`, which it sets only for files with stored codings, and
describes it.
The two questions are "can this collide" and "does a consumer need to hear about
it", and only the first is about correctness.

**Where a described header lands.** An interceptor's `Adds` group is filed
against the *successful* responses the operation already declares, one entry
each — not under a `2XX` wildcard beside them. A consumer resolving a status
takes the exact key first, so a header under `2XX` next to a declared `200` is
one no reader of that operation's 200 will ever find, and the `2XX` entry is
then a response the service cannot produce. An operation declaring no success
at all — a redirect — gets no entry rather than an invented one: the header is
still sent, and understating a description by one header beats claiming a
response that does not exist.

That is the default, `Placement::Success`, and `Interceptor::ADDS_ON` changes
it. The type cannot say which responses carry the group: `with_headers` writes
it onto whatever the rest of the chain produced, a 4xx included, and an
interceptor may write the same fields onto its own `Short` response. Only the
author knows, so the author declares it:

| `ADDS_ON` | Described on | For |
| --- | --- | --- |
| `Success` | each `2XX` the operation declares when the interceptor is described | a header meaningful on a success alone |
| `Every` | every response the finished operation declares | a request identifier, a protocol version |
| `Problems` | every response the finished operation declares with an `application/problem+json` body | `Retry-After` on a refusal |

`Every` and `Problems` read the *finished* operation, after every interceptor's
`Short` and panic recovery's 500 are declared, so a response contributed after
the interceptor is described is still reached. `Success` is filed on the spot,
as it always was, so a default interceptor's document is unchanged. None of the
three mints a response, and a header the response already declares under that
name, in any case, keeps its entry. A Kynos refusal is no `$ref` here: it is described in
place, and only the finished document shares it under `components/responses`,
under a separate entry for operations declaring it with different headers.

A `$ref` the application writes itself names a component that exists only once
its `map_openapi` edits run, after every operation is finished. `Every` and
`Problems` therefore wait for them, and then read the component, so `Problems`
reaches it only for a problem document. Where every reference to the component
is covered by the header alike — the `HEAD` a covered `GET` describes is one —
the header is filed on the component, under the application's name. Otherwise
the component stays as written for the operations the header does not ride,
and each covered reference is replaced by a copy carrying it, its own
`description` kept and, on a `HEAD`, its content dropped; sharing may then name those copies again. Filing on the
component regardless would describe the header on an operation that never
sends it, and leaving it off would describe one that does without it. A
reference an edit rewrote or moved is the application's account of that
response, and is left alone, as is every `$ref` under `Success`, which is
filed before any edit runs.

The one response they leave out is the 500 of a panic recovered around the
interceptor, which never passes through it: a router's or group's
`catch_panics` wraps every interceptor of both scopes, and an endpoint's wraps
its own. Under a scope's `guard_first`, an endpoint's also answers a panic in
its guard at the guard's point, so that 500 misses every interceptor mounted
after `guard_first()` as well. Its header is left off that 500, or declared
without `required` where another 500 the operation answers with, its own or
the handler's recovered one, does pass through.

Beyond that 500, `Every` and `Problems` are claims, and the framework does not
narrow them to what passes through the interceptor. They overstate by any response its
`with_headers` never sees and it writes nothing onto itself — an outer
interceptor's short circuit, for one, or the refusal of a guard a
`guard_first()` before it runs ahead — as `Success` understates by every
failure the group rides.

A body is declared nowhere at all — `Continued::take_body` and
`Continued::set_body` need no declaration, because a body has no name to collide
on. Two interceptors rewriting one compose; two setting one header do not. An
encoding a consumer must know about is a header, which is why `Compression`
declares `Content-Encoding` rather than re-encoding silently.

**Negotiation can refuse.** `Compression::Short` is `NotAcceptable`, and 406 is
the answer to a request that refused *every* representation this build can
produce — every coding and identity too. RFC 9110 section 12.4.1 gives two
lawful answers there, honouring the field with a 406 or disregarding it, and
Kynos honours it: disregarding a `q=0` means sending octets the client said in
as many words it cannot decode.

It is answered before the chain runs, because the representation the handler
would produce is one no acceptable coding exists for, so producing it is work
whose result could not be sent.

Reaching it takes leaving every coding unacceptable — refused with `q=0` or a
weight that is not a qvalue, or left unlisted with no wildcard to speak for it —
and excluding identity with an explicit `identity;q=0` or `*;q=0`, so
`identity;q=0` alone is enough. No ordinary client writes such a field, which is
why 406 appearing on every covered operation is a description of something real
rather than noise.

Two details of the same section are easy to get wrong and are checked. Identity
is excluded by `identity;q=0` **or** by `*;q=0` with no more specific identity
entry — checking only the first is a live bug against the second. And an *empty*
field value excludes nothing: it "implies that the user agent does not want any
content coding in response", which is identity, not nothing.

**The length is restated with the body.** RFC 9110 section 8.6 counts the octets
actually transferred, and section 8.4 defines the representation "in terms of the
coded form" — so a `Content-Length` written before encoding names a body that no
longer exists. The same section is blunt about it: "a sender MUST NOT forward a
message with a Content-Length header field value that is known to be incorrect."

`content-length` is therefore in `ContentEncoding::NAMES`, and the group states
the encoded length whenever it states a coding on a buffered body; a streamed
one states none, for the reason *a body still being produced* gives below.
Restated rather than removed:
removing it would leave hyper to derive one from the body's size hint, which is
right only while the body is buffered, and stating it is right whatever the body
becomes.

**A strongly tagged response is left alone.** RFC 9110 section 8.8.1 says it in
as many words: "if the origin server sends the same validator for a
representation with a gzip content coding applied as it does for a
representation with no content coding, then that validator is weak". Encoding
beneath a strong tag therefore makes the tag name two representations, which is
the one thing section 8.8.1 forbids.

A **weak** validator is left alone in the other sense — it still compresses.
Weak is *defined* as shareable across representations, so a response that
already says `W/` is telling the truth after encoding. That is also the way out
for a service that wants both: send `W/"..."`, which is the right validator for
cache revalidation anyway, since `If-None-Match` takes the weak comparison.

Why the encoder does not simply re-tag per coding — `"rev-42-gzip"` beside
`"rev-42"` — which would be sound and would keep strong validators: the only
sanctioned way to write a response header is the `Adds` group, and declaring
`etag` there would make `Compression` beside `Cache::deriving_etags` a refused
pair, by the compiler or by the build as
[the rule above](#why-the-declaration-is-the-signature) divides them, on a stack
that is otherwise correct. A ranged, content-coded
representation ([#30](https://github.com/getkono/kynos/issues/30)) was resolved
where the range and the coding are both known instead: an asset set stores each
coding and mints a strong validator per stored coding, rather than one being
bolted on at the encoder.

**Compression levels are per algorithm, and one of the defaults departs.**
gzip 6, brotli 4 and zstd 3. The three formats number their levels differently
and put the knee of the curve in a different place, so `GzipLevel`,
`BrotliLevel` and `ZstdLevel` are separate types that do not convert into one
another — a shared `Fastest`/`Best` scale would hide the fact being chosen.

Brotli's default is not its reference encoder's. That is 11, which is meant for
content compressed once and served a million times; applied to a response
generated per request it encodes at around a megabyte a second. Quality 4 is
what edge networks serve dynamic content at, and it still beats gzip 6 on size
while costing less CPU — which is the whole reason to offer brotli to a client
that has not cached anything.

Levels are set per mount, so scope is how they vary. There is no global setting
with a per-endpoint override: two `Compression`s covering one operation both add
`Content-Encoding`, and that pair is refused, by the compiler or by the build
as [the rule above](#why-the-declaration-is-the-signature) divides them.

**`min_size` defaults to 2 KiB, read off a measurement
([#239](https://github.com/getkono/kynos/issues/239)).** Encoding pays for itself
on the wire by saving packets, and a response under one Ethernet segment's
payload — 1460 octets over IPv4 — takes the same number either way. So the
default is the smallest body at which every coding saves at least that. The
segment is a simplification, and a deliberate one: IPv6 carries 1440, a TLS
record and an HTTP/2 frame add a few dozen octets, the head shares the first
segment, and what a saving actually buys a new connection is fitting inside the
initial congestion window. None of those moves the answer below, because the
row that meets the rule saves over 1680 octets under every coding.

The compression sweep in [`kynos-profile`](../crates/kynos-profile/) serves one
JSON document at five sizes under each coding, and `mise run profile:requests`
counts each encode against the same request declined. The octets below
reproduce from the sweep on any host. What each encode costs in instructions and
heap is the `compression` rows of
[`requests.tsv`](../crates/kynos-profile/requests.tsv),
[CI's run of record](performance.md#the-taxonomy), read against the `identity`
row of the same size; it moves with every re-record, so it is linked rather than
restated here:

| Body (identity) | Coding | Encoded | Saved |
| ---: | --- | ---: | ---: |
| 83 | gzip | 97 | −14 |
| 83 | br | 73 | 10 |
| 83 | zstd | 83 | 0 |
| 988 | gzip | 227 | 761 |
| 988 | br | 201 | 787 |
| 988 | zstd | 215 | 773 |
| 1954 | gzip | 268 | 1686 |
| 1954 | br | 227 | 1727 |
| 1954 | zstd | 262 | 1692 |
| 4110 | gzip | 365 | 3745 |
| 4110 | br | 287 | 3823 |
| 4110 | zstd | 375 | 3735 |
| 59395 | gzip | 2789 | 56606 |
| 59395 | br | 1343 | 58052 |
| 59395 | zstd | 1409 | 57986 |

The 1954-octet row is the smallest at which every coding saves a segment; the
988-octet row is smaller than a segment to begin with. By interpolation each
coding crosses near 1.7 KB. The default is 2 KiB, the round number past that row
rather than the row itself. `kynos-profile`'s tests hold the rule to the sweep,
so a codec that moved the crossing past the 2 KiB row fails there and not only
here. No row lies between a segment and 2 KiB, so a crossing that moved down
fails nothing.

**The default is a bet on compressibility, and this is its condition.** At
2048 octets a coding must shrink a body by 71% to save a segment. This document
shrinks by more than 85%; API JSON commonly shrinks by 70–85%, so the default
encodes some bodies from 2 KiB that save a little under a segment, and a body
that compresses worse should raise `min_size`. The small rows are the case for a
threshold at all: an 83-octet body costs gzip many times what the whole request
costs unencoded, to come out fourteen octets larger. What an octet saved is
worth is still a deployment's call, and `min_size` is where it makes it.

**Encoding stays on the worker serving the request, and past 1 MiB it yields.**
A collected body is encoded from memory, which never makes a reader wait, so
without a yield the whole encode runs in one poll and every task queued behind
it on that worker waits for it; at the default levels a megabyte is
milliseconds. An encode of more than 1 MiB of input, and a request decode past
1 MiB of output, hand the worker back before each further 8 KiB read of the
codec's output. A decode is paced by what it produces because a small body can
inflate to any size within its cap. Up to 1 MiB both run to their end in the
poll that starts them, as before: a yield is a reschedule and a re-poll of the
whole exchange, and the bodies most responses carry are far below the point
where that pays. Nothing moves to a blocking thread, which would add a hand-off
to every large encode, needs the body moved out of the request's future, and
takes a decode beyond the reach of the exchange being dropped. The 1 MiB is a
chosen bound rather than a measured one: where the tail latency of cheap
requests beside large encodes starts to suffer is [`kynos-bench`](performance.md#the-boundary)'s
to measure, and its compression scenario (getkono/kynos-bench#121) is what
moves it. The levels remain the knob that bounds an encode's cost below it.

**Each output starts at a guess of its size.** An encode presizes its output to
a quarter of the body, the shrinkage above, and a decode to four times what
arrived, never past its cap. An output expected to fit one 8 KiB read is not
presized: that read's own allocation is then exactly its length, and a guess
could only add a second one.

**An encoder's fixed cost is mostly the memory it sets up.** Each encode
allocates its context afresh, and most of what glibc executes for an encode is
that memory being prepared. So at the small end zstd is the most expensive
coding in total, whatever the body, and brotli the cheapest;
only at the large end, where the fixed cost is amortised, does zstd's program
work — the smallest per octet saved — make it the cheapest.

**What one encoder keeps resident grows with what it has been fed, up to a
plateau.** Measured as the resident-set growth per encoder of 32 held at once,
at the default levels, over the sweep's JSON shape, on x86_64 glibc. A body is
handed over in one write, as a collected encode hands it, except where the
column says 16 KiB writes, as a stream of frames hands it; memory an encoder
has allocated and not yet touched is not resident, and is not counted:

| Coding | 2 KiB fed | 64 KiB | 1 MiB | 16 MiB, flushed per 16 KiB write | 16 MiB in 16 KiB writes, unflushed | 16 MiB, unflushed |
| --- | --- | --- | --- | --- | --- | --- |
| zstd 3 | 0.8 MiB | 0.9 MiB | 1.8 MiB | 2.8 MiB | 3.0 MiB | 3.0 MiB |
| brotli 4 | < 0.1 MiB | 1.4 MiB | 6.1 MiB | 2.8 MiB | 7.7 MiB | 11.2 MiB |
| gzip 6 | 0.3 MiB | 0.3 MiB | 0.3 MiB | 0.3 MiB | 0.3 MiB | 0.3 MiB |

So brotli, not zstd, is the largest past the first few kilobytes. Its unflushed
columns are a collected body of several megabytes, or a `Throughput` stream:
brotli holds the input of a meta-block until it emits one, and a meta-block
runs to twice its window. Told up front of a megabyte or more, as a collected
body's single write tells it, it also chooses a hash table of 4 MiB, which is
most of its 1 MiB column. `Interactive` flushes after every frame, which closes
the meta-block, so a stream of frames near the measured 16 KiB flush interval,
such as an event stream, stays in the flushed column. A frame is fed whole
before that flush, so a stream of frames of a megabyte or more holds each one
first, and reaches between the 1 MiB and unflushed columns.

**Brotli's window is 2^20, not the encoder's own 2^22
([#1302](https://github.com/getkono/kynos/issues/1302)).** Under 2^22 a
meta-block runs to 8 MiB, and the same three brotli columns read 8.8, 27.3 and
30.7 MiB. Its input block, `lgblock`, is not the lever: at quality 4 it already
resolves to 2^16, and a larger one only grows the meta-block further. A smaller
window loses ratio steadily only on a body with repeats more than a window
apart. Elsewhere it moves the output about 1% either way and not monotonically,
because the window also sets the meta-block size, and each meta-block carries
its own block split and prefix codes. The 16 MiB row is that case: its shape
repeats locally, as the 59395-octet row encoding identically at every window
shows, and 2^20 lands 1.1% above 2^22 while 2^18 lands 1.5% below it. Encoded octets at quality 4, by window:

| Body | 2^22 | 2^21 | 2^20 | 2^19 | 2^18 |
| --- | ---: | ---: | ---: | ---: | ---: |
| the sweep's 59395 octets | 1334 | 1334 | 1334 | 1334 | 1334 |
| its shape at 16 MiB | 233602 | 232629 | 236176 | 232610 | 230140 |
| `cargo metadata` of this workspace, 1.6 MB | 131977 | 131977 | 132499 | 149955 | 168458 |

2^20 is the smallest window that costs a real document under 1% — 0.4% here,
and 0.7% at quality 11 — where 2^19 costs it 14%. Every quality takes the same
window. RFC 7932 sections 9.1 and 9.2 leave both sizes to the encoder, and a
decoder accepts any window up to 2^24.

**How many encoders are resident at once is bounded by what bounds requests,
and by nothing of its own.** A collected body up to 1 MiB is encoded in the poll
that starts it, so at most one such encoder is live per runtime worker however
many requests are in flight. A collected body past 1 MiB yields between reads,
and a streamed body holds its encoder until the stream ends, so those are
bounded only by the responses in flight: by default the connection cap times
200 streams on each HTTP/2 connection, and `Concurrency` where it is mounted.
The sizing rule is the worker count times the 1 MiB column, plus the large or
streamed responses the deployment lets be in flight at once times the widest
column they can reach for the codings they negotiate. Where that does not fit
the memory budget, cap those responses with `Concurrency` outside `Compression`
— intercepted before it, or at an enclosing scope — since its slot is held
until the body it sees ends, and inside `Compression` that is the handler's
body, which a collected encode has already read. A stream of small frames keeps
brotli out of the unflushed column under `Interactive`; a stream whose frames
reach a megabyte, and a collected body of several megabytes, do not, so size
those by the widest unflushed column.

There is no cap on concurrent encodes. One that passed responses through
uncompressed when full would drop compression at peak load, when bandwidth
matters most, and would hold a slot for the life of every event stream; it
could not apply to `Encoding::Required`, which excludes identity; and
`Concurrency` already bounds the responses an encoder belongs to. Nor are
contexts pooled: `async-compression` builds each encoder's context itself and
offers no way to hand it one to reuse. What would reopen this is
`kynos-bench`'s compression scenario (getkono/kynos-bench#121) finding a peak
that `Concurrency` and this rule do not predict.

**A body still being produced is encoded as it arrives.** A response whose
length is known is collected and encoded once. One whose length is not — an
event stream, a log tail, an export written as it is read — is encoded frame by
frame rather than skipped. `min_size` does not apply there: it is a statement
about a length nobody has. No `Content-Length` rides on the result — one the
handler stated counts the identity octets and is removed — because the
encoded length is not known until after the head has gone and RFC 9110 §8.6
forbids forwarding one known to be incorrect.

`LatencyMode` is the trade that opens, and its default is `Interactive` rather
than the mode that compresses best. A body the server produces incrementally has
a reader consuming it incrementally, and withholding bytes to fill a compression
window does not slow such a response down so much as break it — an idle event
stream can go minutes without the client seeing an event it was sent
immediately. `Throughput` is for a body that is a stream only because it is
large, and it is the one you have to ask for.

**A handler may overrule negotiation for one response.** `Encoding::Disabled`
for a body that reflects a secret back beside attacker-chosen input — RFC 9110
§17.6 describes that attack and is deliberately not normative about it, so it is
a policy the application owns. `Encoding::Required` for one too large to be
worth sending as it is: identity stops being an acceptable answer, so a client
that will take only identity is answered 406 rather than handed the whole
representation. A request carrying no `Accept-Encoding` is not that client:
RFC 9110 §12.5.3 makes every coding acceptable to it, so a `Required` response
is sent in zstd, the server's first preference, while one stating no policy
still goes out as identity. It travels in the response's extensions, so no
interceptor has to declare a header for it, and the one status it can produce
is the 406 `Compression` already contributes.

**A response that ranges is left alone.** `Compression` refuses a 206, a 416,
anything carrying a `Content-Range`, and anything carrying `Accept-Ranges`,
whatever the client accepted. RFC 9110 §14.1.2 calculates a byte range *with
respect to the encoded sequence of bytes* when a coding is applied, and Kynos
calculates one over the identity octets — so a resource cannot be both encoded
here and ranged beneath.

The first three are the range already taken. Encoding a 206 after its
`Content-Range` has been written leaves a field describing octets the body no
longer carries, and §14.4 tells the recipient of an invalid `Content-Range` not
to recombine it with a stored representation, which is exactly the silent
corruption a client that does recombine gets. The status is checked and so is
the field, so a partial response arriving from a `layer_unchecked` beneath is
caught the same way.

`Accept-Ranges` is the range still to come, and it is the one that bites. An
asset set mints a strong `ETag` over the file's contents and slices every range
from those same octets. Encode the 200 and that one tag names two
representations — which §8.8.1 forbids in as many words, since a strong
validator must change *whenever a change occurs to the representation data that
would be observable in the content of a 200 response*, and a server whose
representations differ only in metadata "needs to incorporate additional
information in the validator to distinguish those representations". Without it,
§13.1.5's `If-Range` matches on a resume it exists to refuse, §15.3.7.3
licenses the client to combine, and identity octets land on the end of an
encoded prefix. Nothing errors; the file is just wrong.

**An asset set gets the compression back, by storing it.** A directory holding
`app.js.br` beside `app.js` serves whichever the client accepts — and mints a
strong validator per stored form, so section 8.8.1 is satisfied and section
14.1.2's range is calculated over the octets actually sent. `Compression` still
refuses the response, and correctly: it is handed one whose coding and tag were
already decided. That is the whole asymmetry. The encoder cannot mint a
validator, because the only sanctioned way for it to write a response header is
the `Adds` group, and declaring `etag` there makes `Compression` beside
`Cache::deriving_etags` a refused pair on a stack that is otherwise correct.
The asset server is downstream of nothing: it decides both at once.

So the cost below is now the cost for a set whose build pipeline writes no
encoded form, and for `Compression` over a handler that mints its own strong
tag.

**The cost is real, and it lands on the content most worth compressing.** A
stylesheet or a JS bundle served by an `AssetSet` under `Compression` ships
uncompressed, because every file the asset server answers advertises ranges.
Kynos takes that over a corruption a client cannot detect, and the encoder is
not where the trade can be reopened: re-deriving the validator over the encoded
octets would be sound, and the range and the `ETag` are both settled by the
handler or the asset server before the interceptor is handed the response.

Two ways round it, both outside the encoder:

* mount `Compression` on a group that does not cover the asset set, so the API
  is encoded and the files stay resumable — router scope is the only reason the
  two meet at all;
* let a reverse proxy or CDN encode the files, which is sound there only
  because it owns the validator it sends as well as the coding.

## Why the rate-limit headers keep a prefix

`RateLimit` emits `X-RateLimit-Limit`, `X-RateLimit-Remaining` and
`X-RateLimit-Reset` by default, and RFC 6648 has deprecated `X-` prefixes for
new headers since 2012. The choice is deliberate.

The unprefixed names belong to `draft-ietf-httpapi-ratelimit-headers`, which has
already *replaced* the old triple with a single structured `RateLimit` field
plus `RateLimit-Policy`. These names are `DESCRIBED`, so they reach generated
clients — which makes a wrong name expensive rather than cosmetic. Emitting the
draft's spelling by default would claim settled ground that is not settled, and
that is the failure this project's architecture notes exist to catch.

### What the `X-` triple does not settle

There is no specification for the prefixed names — that is the whole reason the
draft exists — so nothing defines what `X-RateLimit-Reset` counts. The two
dominant implementations disagree: GitHub sends a Unix timestamp, and most
others send delta-seconds.

Kynos sends **delta-seconds**, matching the draft's `t` so that the two
spellings mean the same thing and a client migrating between them reads the same
number. It is stated here because a generated client cannot tell `30` from an
epoch second by looking, and the field is `DESCRIBED`, so the guess reaches
generated code.

That ambiguity is inherited along with the prefix rather than caused by it, and
it is a second reason the structured spelling is worth taking early.

### The migration, and how to take it early

`RateLimit::standard_fields` is the other spelling: `RateLimit` and
`RateLimit-Policy`, rendered as the RFC 9651 structured-field Lists the draft
defines. It is a type-state rather than a flag, shaped exactly like
`Cors::document_response_headers`, because it changes what every covered
operation declares and what every generated client reads.

**The two are never emitted together.** A response carrying both spellings is
two statements of one fact, which is the objection this document raises against
a `contribution` method. `Legacy` and `Structured` are sealed, and their
`Adds` groups name disjoint fields.

The draft's spelling is not merely newer, it is *more expressive*, and that is
the reason to offer it at all. The `X-` triple has room for one quota. A service
enforcing a per-second burst and a per-day allowance can report only half of
what it enforced, and a client cannot tell which half. `RateLimit-Policy` has a
member per quota:

```text
RateLimit-Policy: "burst";q=15;w=1, "daily";q=10000;w=86400
RateLimit:        "burst";r=13;t=1, "daily";r=9998;t=69158
```

A name that cannot be an `sf-string` drops its member rather than producing a
field a parser will reject: one unnameable policy must not cost the client the
others. `w` is whole seconds rounded *up*, since a shorter window advertises a
faster rate than the one enforced; a zero window, which no non-zero integer
states, omits `w` rather than its member. Every integer stays inside RFC 9651's
`sf-integer` range, since a parser rejects the whole field past
999,999,999,999,999: the required `q` and `r` are capped there, understating
the allowance, and the optional `t` and `w` are left out past it, since a
capped one would invite a retry before the quota replenishes or advertise a
faster rate than the one enforced.

### What the framework computes and what it does not

`Quotas` is the algorithm Kynos ships — a sliding-window counter over named
quotas. What it does *not* ship is a store, for the reason it ships no JWT
verifier: a counter store is a dependency, and prescribing one would mean
prescribing `moka`.

Three properties of that algorithm are decisions rather than details:

- **The window slides.** A fixed window lets a client spend a full quota at the
  end of one and a full quota at the start of the next, which is twice the
  advertised rate. Weighting the previous window by how much of it is still in
  view removes that for one extra read and no request log. GCRA would be
  stricter and needs a portable compare-and-swap no generic cache offers.
- **A refusal spends nothing.** The counter is read before it is incremented, so
  a throttled client that keeps retrying does not push its own window along
  forever and can actually recover.
- **`Retry-After` is solved, not guessed.** It is when the estimate falls below
  the ceiling assuming the client sends nothing more — and rounded *up* to whole
  seconds, because truncating a sub-second wait to zero tells a client to retry
  straight into the refusal it just received. Reporting the window's *length*
  instead would be a delay the service does not require, which is the same
  objection `limits::concurrency` raises against inventing one for a
  concurrency cap.

A store that cannot answer **allows** by default. A limiter exists to shed load,
and one that sheds everything when its cache blinks has turned a degradation
into an incident. `StoreFailure::Deny` is the other choice, and it answers with
the 429 the limiter already declares rather than a 503 — a second status would
collide with `Concurrency` on any route carrying both, and the pair would be
refused.

The time is a `Clock`, read once per `check`: `SystemClock` unless
`Quotas::with_clock` names another. It returns the time since the Unix epoch
rather than an `Instant`, because windows are indexed from the epoch so that
processes sharing a store agree on where each one starts. The seam exists for
the half of a limiter that regresses quietly — a spent window *refilling* —
which a test can otherwise prove only by sleeping. It is a type parameter
rather than a value read from the context, so a limiter's clock is fixed where
it is built and the context type stays the application's.

One thing worth knowing about the two halves. The 429's headers ride on
`Responses`; a success's ride on `Adds`. They never co-occur on one response,
because a short-circuit never calls `with_headers` — so the conflict check,
which compares `Adds` against `Adds`, is not weakened by the pair.

That comparison does leave one gap, named here rather than left to be found. A
`Short` response's headers are in no `const`, so an interceptor whose `Adds`
names `Retry-After` would overwrite the one `RateLimit`'s 429 wrote, and the two
compile. It is unreachable with anything Kynos ships — `Concurrency` and
`RateLimit` both write `Retry-After` from their own short circuits, and only one
short circuit answers a request — and it stays a gap on purpose. Closing it
needs a `HEADERS` const on `ShortCircuit`, and a `ShortCircuit` may be written by
hand beside its own `IntoResponse` — `Timeout::answer_with` takes one — where
that const would be a declaration written beside the behaviour rather than being
it, which is the `contribution` method this document refuses.

### Keying on the caller

`key::ByPrincipal` keys on what the operation's guard admitted, read from the
request after a scope's `guard_first` ran the guard ahead of the limiter — so
`.guard_first()` comes before `.intercept(limit)`. Spending a per-account
limit there, rather than in the handler, refuses before the body is read, and
the guard still checks the credential once.

- **A request no guard admitted shares one bucket.** The router refuses a
  misplaced limiter and an operation with another guard or none, below, so
  what reaches it is what the router cannot see. Exempting it would make a
  misconfigured limit silently absent, and keying it on the peer would make it
  a per-IP limit nobody asked for; one `unadmitted` bucket fails closed,
  and shows itself. No closure output names it: a caller's partition is
  always `principal:` and what the closure returned, and a header's is
  `header:`, the field's name and its value. `otherwise(key)` names another
  key, in the type, for a limiter covering public operations too.
- **The guard type is the handler's, exactly.** `ByPrincipal<Auth<Bearer>, _>`
  reads nothing a `Scoped` or `MaybeAuth` guard admitted. A `MaybeAuth` admits
  anonymous callers, so its closure names their bucket; `otherwise` is only for
  requests no guard ran on.
- **The guard is borrowed, not taken.** The handler's guard argument receives
  it as before; the closure runs while it is held, so it should only read.

Which guard covers an operation is decided when the router is built, so a
limiter that cannot see its guard is refused there: `Router::build` reports
`RouterError::GuardNotAhead` for each operation a `ByPrincipal` limiter with no
`otherwise` covers where no scope's `guard_first` comes before it, or whose
handler takes another guard or none, naming the operation, the limiter and
both fixes. Only `otherwise` opts out, because it is the one place the type
says where an unadmitted request goes. Interceptors declare what they read
through a hidden `Interceptor` item that `RateLimit` forwards from its policy,
so the check asks each interceptor rather than recognising a limiter by
identity, as the router does `Cors`.

- **A wrapper forwards what it holds.** `RateLimitPolicy::reads_admitted` and
  `RateLimitKey::reads_admitted` return the `AdmittedReads` of every guard
  they key on, as `Quotas` returns its key's and `And` both halves'. A policy
  or key wrapping another returns the inner one's, so a wrapper around
  `Quotas` or `ByPrincipal` is checked as what it wraps is.
- **Required, not defaulted.** A provided `none()` would let a wrapper drop
  the check by saying nothing, so every policy and key states it, and one
  keyed on nobody writes `AdmittedReads::none()`. Only Kynos makes an
  `AdmittedReads` naming a guard, so an implementation can forward or join
  them and never claim one it does not read.

The `unadmitted` bucket stays behind the check as defence in depth, for what
the router cannot see: a `route_unchecked` route, which takes no guard; a
request an interceptor handed on as a copy; and a key or policy that calls
another's `partition` or `check` and returns `AdmittedReads::none()` rather
than what that one reads, as a closure key calling one does, and an
application interceptor wrapping a `RateLimit`, whose hidden item it cannot
forward.

### Two limits on one route

A per-account limit runs after `guard_first`, so a request whose credential
the guard refuses never reaches it, and a client guessing tokens is never
counted. A per-client limit mounted before `guard_first` counts it, so a route
wants both, and both may cover it.

- **Only where nothing tells them apart.** Two `RateLimit`s of one spelling
  naming one problem type answer the same 429 with the same fields, so the
  collision check exempts the pair, through a hidden `Interceptor` item
  `RateLimit` fills. Any interceptor could copy that `const`, so the pair is
  exempt only where each adds exactly the fields and answers with exactly the
  statuses it names: a copy is let through only claiming what a limiter
  claims, and is checked as any interceptor is otherwise. Two differing in
  spelling or problem type still collide, since a consumer meeting the 429
  could not tell which limiter's type or fields it reads; naming one of each
  on both is the remedy.
- **The response reports one limiter, whole.** A 429 carries the refusing
  limiter's fields, since that is the limit the client waits on. A success
  carries the allowance leaving the client least, by the fewest requests its
  fields report, and the inner limiter's of two that tie. Fields from two
  limiters are never mixed: the `X-` triple has room for one limit, and a
  structured field merged from both could name one quota twice. A handler's
  `spend` refusal, below, is a refusal like any other, so a mounted limiter
  carries its fields on too.
- **Declared once.** Both declare the same 429 and the same fields, so the
  operation's description is the one a single limiter gives it.

### Spending from a handler

A limit keyed on what only the decoded body says — a username in a sign-in —
has no interceptor to run in. `RateLimit::spend(partition)` spends one
request from the handler, on a limiter keyed `key::ByHandler`, which the
application keeps in its context.

- **One refusal, not a second 429.** `spend` returns the spelling's own
  `Denied`, built by the code the interceptor refuses with, so its type,
  `Retry-After` and rate-limit fields are the interceptor's. A
  `#[problem(transparent)]` variant holding it is how the handler returns it,
  and that variant's `Responses` declare the 429 and its headers on the
  operation; nothing reaches the wire undeclared. Like every application
  error, it is not rendered under `Router::problems`, which names only
  problems Kynos renders itself; name the type with `problem_type` so both
  limiters carry the same one.
- **`ByHandler` is not a key.** It implements no `RateLimitKey`, so its
  limiter cannot also be mounted, where its counters would be spent twice,
  and `spend` exists only on it, so a mounted limiter is never spent by hand.
- **A body field is unbounded.** Every distinct partition is counters the
  store keeps for two windows, so a client inventing usernames grows the
  store as fast as it is admitted. Kynos does not own the store and cannot
  cap it; validate the field first, and put an interceptor limit keyed on the
  client's address over the operation, which bounds how fast one client can
  invent partitions. The partition is stored as `handler:` and the value, so a
  value the client chose cannot name another key's bucket.

### Replacing the algorithm, and why no bucket ships

`Quotas` is one implementation of `RateLimitPolicy`, not the trait's only
inhabitant. An application wanting a different algorithm — a token bucket, a
leaky bucket, an allowance bought by the month — implements that trait instead
and keeps everything else: the 429, `Retry-After`, both header spellings, the
description, and the `RateLimitKey` implementations that decide whose bucket a
request counts against.

**Kynos ships no token bucket.** Not because one is hard, but because there is
no single right one, and the differences are exactly the parts a service has to
choose: whether a bucket is per process or per fleet, what happens to a client
whose bucket was evicted, whether an idle client's tokens accrue for a minute or
a day. A shipped bucket answers all three by fiat, and a service wanting
different answers would carry the wrong one in the binary and write its own
anyway. [`examples/token_bucket.rs`](../crates/kynos/examples/token_bucket.rs)
is a production-shaped one — `std` only, injected clock, continuous refill,
bounded memory — written to be read and copied rather than depended on.

**There is no `rate-limit` feature flag either.** Gating this module would gate
`RateLimit`, `Decision` and the two header spellings, which are
description-shaping surface, behind a flag whose off-state buys nothing: the
counters are the only expensive part and they are the application's under every
configuration. A flag that removes no dependency and no cost is a build
configuration to get wrong.

The seam is asserted rather than assumed.
[`tests/rate_limit.rs`](../crates/kynos/tests/rate_limit.rs)'s
`a_policy_kynos_does_not_ship_reaches_the_wire` drives a policy Kynos does not
ship and reads what came back, with `Retry-After` and the `RateLimit` field's
`t=` given deliberately different values — they answer different questions, one
from the `Denial` and one from the `ServiceLimit`, and a wiring that read either
from the other would fail there.

### Naming the problem type a refusal carries

Every refusal Kynos ships answered with `about:blank`, which says *the status
code is the whole story*. That is true of a generic refusal and false of a
service that distinguishes a burst limit from a spent monthly allowance, or a
503 from a concurrency cap from a 503 from anything else — a client branches on
`type`, and there was nothing to branch on.

`error::problem::ProblemType` is the marker, and every interceptor that answers
with a refusal has a builder for it:

```rust,ignore
struct Throttled;

impl ProblemType for Throttled {
    const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/rate-limited");
}

RateLimit::new(policy).problem_type::<Throttled>()
```

| Interceptor | Refusal | Builder |
| --- | --- | --- |
| `RateLimit` | `RateLimited`, `RateLimitedFields` (429) | `problem_type` |
| `BodySize` | `BodySizeExceeded` (413) | `problem_type` |
| `BodySize::deadline` | `BodyRefused` (408, 413) | `deadline_problem_type` for the 408, `problem_type` for the 413 |
| `Timeout` | `TimedOut` (408) | `problem_type` |
| `Concurrency` | `AtCapacity` (503) | `problem_type` |
| `Csrf` | `CrossSite` (403) | `problem_type` |
| `TrustedHosts` | `UntrustedHost` (421) | `problem_type` |
| `Compression` | `NotAcceptable` (406) | `problem_type` |
| `Decompression` | `Undecodable` (400, 413, 415) | `malformed_problem_type`, `too_large_problem_type`, `unsupported_coding_problem_type` |

`Conditional`'s `NotModified` is absent because a 304 carries no body, and
`Infallible` because it declares no status. Those are the two of the twelve
`ShortCircuit` implementations that have no problem document to name.

**A builder overrides the router's policy.** `Router::problems` installs one
`ProblemPolicy` whose identity for `ProblemOrigin::Refusal` types every
refusal above that would otherwise send `about:blank`, and whose members every
one carries; a builder here names the more specific type for its own
interceptor, and the members are added all the same. A `Short` an application
writes is its own to type, as
[`errors.md`](errors.md#the-policy-over-the-problems-kynos-renders) records.

**The marker goes on the refusal, not on the interceptor.** A `ProblemType`
names one type URI, so a type answering with several statuses carries several
markers: `Undecodable` takes three, one per status, and `Decompression` has a
builder for each. One marker across all three would declare a malformed body and
an unsupported coding the same problem type. Where an interceptor owns exactly
one refusal the distinction is invisible, and it is the rule that decides the
case where it is not.

`Timeout<R>` is the escape hatch beside it and stays one. `problem_type` names
the URI a `TimedOut` publishes; `answer_with` replaces the response type
outright, for a service that wants its own `#[derive(ApiError)]` type carrying a
`Retry-After` or a support identifier rather than just a URI.

**It is a type-state, not a field on `Denial`.** What an interceptor declares is
read from its associated types and never from a value it returned — that is the
whole of why there is no `contribution` method. A URI carried on a `Denial`
would reach the wire and nothing else, leaving the declared 429 saying
`about:blank` about a response that says otherwise. That is the
declaration-versus-behaviour defect the short-circuit sweep exists to catch, and
adding a hook that produces it is not a feature. Stated as a type, the same
`const` is read by `into_response` and by `Responses`, from one function.

**Nor a per-decision override.** A `Decision::deny_as` choosing between a
*declared* set of markers is a narrower question than the one above, and the
answer is the same: what a covered operation declares is read from the
interceptor's associated types, so the URI reaching the wire would be one of
several the description could not tell apart at a given decision. A closed
enumeration would let the description name all of them, and then a 429 declaring
two types is a 429 a consumer cannot generate a branch for any better than
`about:blank` — while the wire would still be choosing at run time, which is the
thing the type-state exists to prevent. Naming the type on the mount is the
decision that changes what an operation declares, and there is one of it.

**Nor a `const` on `RateLimitPolicy`.** The trait is implemented by the
application for a custom algorithm, but the shipped algorithm is `Quotas`, which
is Kynos's type: a const there is a hook a `Quotas` user cannot reach without
wrapping it. Naming it on the limiter covers both, and it is the same shape
`standard_fields` already has — a decision that changes what every covered
operation declares changes the type.

**What the document states.** The declared response narrows `type` to
`ProblemType::TYPE_URI` — the shape
[`errors.md`](errors.md#what-the-declared-response-narrows-to) records for a
derived error, built by the same `narrowed_response`. It carried an `example`
until #123 and that was a placeholder: an example is machine-readable and it is
not a *constraint*, and `assert_conformance` validates a body against the
declared `schema` and never reads one. So a refusal whose body disagreed with
its declaration passed. Narrowed, it fails.

Only `type` is fixed. `title` and `detail` are English prose that a localizing
interceptor rewrites per request, and a declaration that fixed them would refuse
a response saying `"Trop de requetes"` — which, now that the declaration is
checked, is a failure rather than a claim nobody reads.

Naming no type is still the default. It narrows to `about:blank`, which is the
URI such a refusal really sends: a bare `$ref` to the shared `Problem` component
would admit every problem document the service can produce, so a status an
extractor also claims would lose its own narrowing to the interceptor's.

## The order a chain runs in

**The first `intercept` call is the outermost interceptor.** A chain is a slice
run head-first, and each scope's own interceptors come before whatever a group
or a nested router contributed — so a router's wrap a group's, and an endpoint's
are innermost of all. Written top to bottom, a stack reads outside in:

```rust,ignore
Router::<()>::new()
    .mount(kynos::routes![report])
    .intercept(Conditional::new())  // outermost
    .intercept(Cache::new(store))   // inside it
    .intercept(Compression::new()); // closest to the handler
```

Order is not part of the type. `CompatibleWith` checks that two interceptors do
not add one header or answer with one status, and a set has no positions. So
every ordering rule this document states is one a reader has to follow, and the
places it matters are the slow-body row below,
[where a cache sits](#where-a-cache-sits), and where
[security headers](#security-headers) sit around one.

**A chain reused across groups is one value and one type.** Each `intercept`
changes the group's type, and a function handing out a group that is still to be
mounted into has to name it. `kynos::stack!` names it in the order above, and
`Group::intercept_all` takes the chain as a tuple, first element outermost:

```rust,ignore
fn writes(
    prefix: &str,
    deadline: Duration,
    limit: u64,
) -> Group<App, Propagate, kynos::stack![Timeout, BodySize]> {
    Group::new(prefix).intercept_all((Timeout::new(deadline), BodySize::new(limit)))
}
```

`intercept_all` is `intercept` once per element, so each element is checked
exactly as that call would be. It is on `Group` only: a group is the unit a
chain is shared between, and a router takes its own scope's chain once.

**An interceptor that acts on some methods is scoped to them, not split into
groups.** `Group::intercept_when(UnsafeMethods, guard)` runs `guard` on, and
declares it on, only the group's operations whose method is in the set, so a
`425` refusing replayed writes stays off the `GET` beside them. The set is
resolved per operation when the group is mounted: an operation it does not name
runs a chain without it, and a request pays no method check. An undeclared
`HEAD` is answered by the `GET` operation, so it is covered exactly when `GET`
is. The set is a type, a `MethodSet`, and the stack names the element
`When<UnsafeMethods, N>`, so the collision check reads it: two scoped
interceptors are compared only where their sets share a method. Disjoint sets
cover no operation in common, so two sharing a status compose. Overlapping sets
are compared even where the group declares no operation with a shared method,
so mounting one later never turns a group that compiled into one that does not.
A set being a type is what costs a custom one a declaration of its own, a unit
type implementing `MethodSet`: a value the compiler cannot read would leave the
check comparing every pair, and a check moved to `build` would trade a compile
error for a run-time one.

## What bounds a request before an interceptor runs

An interceptor covers the operations in its subtree, which means it runs after
routing — and a request that never reaches routing is bounded by something else
or by nothing. The table is here because "does Kynos have payload limits" has
four different answers depending on which layer is asked.

| Vector | HTTP/1 | HTTP/2 | Server | Interceptor | Bounded by default? |
| --- | --- | --- | --- | --- | --- |
| Request line and URI length | must fit `max_buffer_size` (408 KiB) | `max_header_list_size`, 16 KiB | — | — | yes, loosely |
| Header count | `max_headers`, 100 → 431 | by list size rather than count | — | — | yes |
| Header-list size | `max_buffer_size` | `max_header_list_size` | — | — | yes |
| Query-string length | subsumed by the URI | subsumed by the list size | — | — | yes, loosely |
| Body size | — | — | every buffering body extractor, 2 MiB → 413 | `BodySize`, replacing the default where mounted | yes |
| Request-head read time | `header_read_timeout`, 30 s | the first head only, by the server's bound | from accept to the first head, before a protocol is known: the earlier of `header_read_timeout` and `Http2Config::idle_timeout` | — | yes |
| Slow body | — | — | `request_body_idle_timeout`, 30 s between frames → 408 | `BodySize::deadline`, for a total → 408 | yes, by the gap |
| Keep-alive idle | `header_read_timeout` covers the wait for the next head | `idle_timeout`, 30 s with no stream in flight → GOAWAY, then close; a stream counts until its response body ends | — | — | yes |
| Vanished peer | `tcp_keepalive`: probes with nothing in flight, `user_timeout` mid-response | `Http2KeepAlive`, a PING after 30 s silent and 20 s to answer | `tcp_keepalive`, probing after 60 s idle, every 15 s, and a 195 s `TCP_USER_TIMEOUT` on unacknowledged data | — | yes; mid-response over HTTP/1 within 195 s on Linux, Android, Fuchsia and Cygwin, by retransmission only elsewhere |
| Handler runtime | — | — | — | `Timeout`, when mounted | **no** |
| Response body stall | — | — | — | `BodyTimeout::idle`, when mounted | **no** |
| Response body total time | — | — | — | `BodyTimeout::deadline`, when mounted | **no** |
| Total connections | — | — | `max_connections`, 10 000 | — | yes |
| Connections queued past the cap | — | — | `listen_backlog`, as many as the kernel allows (`somaxconn`) | — | yes, by the kernel |
| Per-IP connections | — | — | — | — | **no**, and see below |
| Per-IP request rate | — | — | — | `RateLimit` keyed `ByClientAddress`, with a trust policy set | no |
| Concurrent in flight | — | `max_concurrent_streams`, 200 per connection | — | `Concurrency`, when mounted | partial |
| Request rate | — | — | — | `RateLimit`, when mounted | no |
| Request smuggling | hyper and `httparse` | n/a | — | — | yes, and not Kynos's |
| Reset flood | — | `max_pending_accept_reset_streams`, `max_local_error_reset_streams` | — | — | yes |
| TLS handshake stall | — | — | `handshake_timeout`, 10 s | — | yes, with `tls` |
| Decompression bomb | — | — | — | `Decompression`, when mounted | **no** |
| Response encoders resident at once | — | — | — | `Concurrency` outside `Compression`, when mounted; one per worker for a collected body up to 1 MiB | partial |

Five rows are worth reading twice.

**A body cap is default, and it lives in the extractor.** Every extractor that
holds a body in memory refuses one past 2 MiB with 413, and declares that 413
on exactly the operations that read a body — a declared response is a promise,
and these are the operations that can keep it. `BodySize` replaces the figure
for whatever it covers, upward too, so one large upload is one `BodySize` on its
own endpoint. [`nfr.md`](nfr.md#extraction) records why this reverses the
earlier decision against a default.

**A decompression bomb is `BodySize`'s blind spot, not its job.** A megabyte
of gzip inflates to a gigabyte of zeroes, so a cap measured before decoding
measures the one number an attacker chooses freely. `Decompression` takes the
limit instead and applies it to what the handler will actually see. The two
cannot cover one operation — both answer 413, so the pair is refused — which is
right rather than awkward: on a route that accepts content codings, `BodySize`
alone is not a weaker guard but a misleading one. Being the
route's body limit, it covers what `BodySize` covers, `Covers::BodyReading`: one
`Decompression` over a resource's group runs on and declares its 400, 413 and
415 on the operations reading a body, and leaves a `GET` by id or a `DELETE`,
which ignores whatever body arrives, coded or not, declaring none of them. It
keeps `READS_BODY` at `true`, since it buffers the body wherever it runs.

**A coding nothing decoded is refused, without `Accept-Encoding`.**
`Decompression` removes `Content-Encoding` once it decodes, and hands a body
that fails part-way on as only its failure and without its coding, so a coding
a body codec still sees is one nothing on the route decodes. The codec answers
415 rather than read coded octets as its media type. RFC 9110 §15.5.16 says that
415 "ought to" carry `Accept-Encoding`, and this one does not: the codec's 415 is
the one its media type check already declares, so the header would become an
optional header on the 415 of every operation that reads a body, describing a
refusal most of those requests never meet. The detail names the coding instead,
and the remedy is a route change rather than a client one: mount `Decompression`,
whose own 415 does carry `Accept-Encoding`, naming what it decodes.

**A stalled body is the server's to bound, and a slow one is not.** The
server wraps every request body it reads off a socket in an idle timer,
`Server::request_body_idle_timeout`, 30 seconds by default. The clock runs only
while something is reading the body and has nothing to read, so it bounds the
gap between frames: a large upload arriving steadily is never cut short, a
handler that reads its body late is not charged for the wait, and neither is a
client holding its body back for `100 Continue`, which hyper sends on the first
read. A body that stalls fails that read with `http::body::BodyStalled` —
whoever is reading it: a codec, `BodySize`'s count, `Decompression`, a streamed
`Records` — and every body extractor answers it with `BodyRejection::Stalled`,
a 408 every operation reading a body declares. The 408 is the chain's own, so
it carries the interceptors' headers (a request id among them); its problem is
`about:blank`, with the idle limit it passed as the detail. The server then adds only
`Connection: close` over HTTP/1, to whatever the chain answered, as RFC 9110
§15.5.9 advises. Over HTTP/2 the stall held one stream, and the 408 ends that
stream alone. A handler reading its body itself sees the `BodyStalled` and
decides what to answer. A response the handler had already returned before its
read stalled stands, since by then its head may be on the wire. `None` waits
indefinitely.

The router declares the 408 without seeing the server, so the two are held to
agree instead: `Router::declare_body_stall`, on by default as the timer is,
says whether each operation a body extractor reads declares it, and
`Server::prepare` and `serve_io` refuse a timer that disagrees: `None` beside
a router declaring the 408, or a timeout beside one built with
`declare_body_stall(false)`. A switch the router followed silently would
publish a 408 nothing sends, or omit one the server does. The 408 is declared
after every other contributor to the operation, so a 408 the operation's error
type or an interceptor declares keeps its description and its place, and gains
only the stall's `about:blank` among the types its schema publishes.

The server applies the timer rather than an extractor or an interceptor because
only the server has a peer to wait on, and it wraps the body once, before the
chain sees it, so no reader can be left out. `TestClient` wraps each request
body in the same timer, so a stalled body is answered as a served one is and
its 408 counts toward coverage. The timer holds the server's default until
`TestClient::with_request_body_idle_timeout` gives the setting the
application's server is built with, `None` included, so the bound that
answers in process is the one that answers when served.
`TestRequest::stalled_body` is the coverage stall: one declared octet that
never arrives, held to a millisecond unless the client's timeout is set, so
each operation's 408 is reached without pausing the clock.
`TestRequest::stalled_after` sends its first octets and then goes quiet,
held to the client's timeout and never cut short, and `send_timed` sends it
on a paused clock and returns how long the answer took, so a test asserts
which bound answered and when. Through `through_server` it is the served
server's own limit that ends either. The cases are in
[`server/tests.rs`](../crates/kynos/src/server/tests.rs) over a real socket, each
protocol's 408 on a bare service and a body whose every gap is under the limit
but whose total is over it, and in
[`tests/connection_adversarial.rs`](../crates/kynos/tests/connection_adversarial.rs),
an HTTP/1 408 through a router whose `RequestId` header survives it.

A client that sends one byte every 29 seconds still passes. Bounding the
*total* is `BodySize::deadline`'s job: the whole body must arrive within it,
and a late one is answered with a 408 every covered operation declares. The
clock lives in the interceptor that counts the cap, so no mounting order
separates them, and the handler beneath is not bounded — an operation whose
work legitimately waits minutes keeps a short deadline on its body. A
length-less body is counted under the clock before the chain runs. A declared
length is handed on unread, as without a deadline: a read of it that waits past
the deadline fails, and once the chain returns the failure is answered with the
408, carrying `Connection: close` over HTTP/1. The body is polled before the
clock, for the reason an idle `BodyTimeout` is below: octets that already
arrived are delivered however late they are read. A reader that defers its read
past the deadline still spends it, since flow control then holds the client
back. The `body_deadline` cases in
[`tests/limits.rs`](../crates/kynos/tests/limits.rs) pin these with a paused
clock, a body nothing reads never being late among them.

`Timeout` bounds the total too, but only together with the handler, and only
when it is mounted *outside* the limit doing the reading — the earlier
`intercept` call, per [the ordering rule](#the-order-a-chain-runs-in). The
types do not enforce that; the `stalled_body` cases pin it: a length-less body
is answered 408 under a `Timeout` outside `BodySize` and never inside it, while
a declared length within the limit is read beneath `BodySize` and bounded in
either order. A deadline and a `Timeout` both declare 408, so the pair is
refused on one operation, as `BodySize` beside `Decompression` is: one status
cannot say which bound a client passed. A service
wanting both gives the handler's timeout another status through
`Timeout::answer_with`. The idle timer's 408 is the exception: it is declared on
every operation reading a body, so it shares its status with either bound, and
only the problem's detail names the idle limit. Refusing the pair would refuse
every deadline and `Timeout` on such an operation, and all three ask the client
the same thing — send the body faster or retry.

**A response body is bounded by neither of the rows above.** `Timeout` wraps the
chain's future, and that future completes when the *head* is ready. A handler
returning a stream — Server-Sent Events, JSON Lines, a large body read from
elsewhere — returns immediately and emits for as long as it likes, with its
timer already stopped. `BodyTimeout` is the row that covers it, in two shapes:
`idle` restarts on every frame and bounds the gap between them, `deadline` never
restarts and bounds the total. It declares no status, and cannot — the status
and the headers have already left, so a body that runs out of time is a
truncated response and an error on the stream rather than a status a client can
read.

`BodyTimeout` starts its clock when the chain beneath it has returned a head,
and bounds only the body it is then handed. An interceptor that buffers —
`Compression` over a body of known length, `Cache` storing a response — reads
that body to the end inside the chain, before any of it is written, so where
the limit sits decides what it covers:

- **Outside** the interceptor, it bounds a body the interceptor streams through
  or declines unread. It does not bound a buffered read: that read runs before
  the clock starts, and what it wraps afterwards is already in memory.
- **Beneath** the interceptor, it bounds the buffered read. A body the timer
  ends fails the read, and the interceptor hands on a body that fails the same
  way and stores nothing, so the driver resets the stream; none of the octets
  read before the failure reach the client.
- **`Timeout` outside** the interceptor bounds the chain's future, which is
  where the buffered read runs, so it bounds that read too.

The types check none of this: `CompatibleWith` compares sets, and a set has no
positions.

An idle limit polls the inner body *before* its clock, which is not an
optimization. The gap the timer measures is between polls rather than between
frames, and a driver stops polling a body for reasons that are nothing to do
with the producer — an HTTP/1 write buffer that is full, an HTTP/2 window that
is closed, a busy executor. Consulting the clock first would end a body that had
a frame ready and report a slow *reader* as a stalled *writer*. A deadline does
consult its clock first, because a body still producing steadily is exactly what
it exists to end.

A body this timer ends is reported to an `Observer` as a disconnect rather than
a delivery, which is the only way it is visible: the status and the headers were
already a success. `a_body_the_timer_ended_is_reported_as_interrupted` in
[`tests/limits.rs`](../crates/kynos/tests/limits.rs) holds that, with a
completing body as its control.

A Server-Sent Events keep-alive is a real frame, so it restarts an `idle` clock
exactly as an event does. An event stream with keep-alive enabled and an
interval shorter than the limit therefore never trips one. That is the intended
reading — the connection is demonstrably alive — but it means `idle` bounds the
transport rather than the application there, and `deadline` is what bounds how
long such a stream may run at all. Both directions are asserted in
[`tests/limits.rs`](../crates/kynos/tests/limits.rs):
`a_keep_alive_frame_resets_an_idle_body_timeout` and
`a_deadline_ends_an_event_stream_its_keep_alives_hold_open`.

**A timeout answers 408, and neither status is exact.** RFC 9110 §15.6.5 scopes
504 to a server "acting as a gateway or proxy" awaiting an upstream — which an
origin wrapping its own chain is not, and which a load balancer in front of the
service genuinely *is*, so an origin's own 504 would be indistinguishable from
that hop's. §15.5.9's 408 describes the slow-body row above exactly and the
handler-runtime row only by extension; it is the closest the specification
defines and the one `tower-http` sends. 503 would read better for handler
runtime and is unavailable: `Concurrency` declares it, and the collision
rule would then refuse a router bounding handler time *and* capping concurrency,
which is an ordinary pairing.

**A per-IP cap is absent rather than pending.** Behind a load balancer every
connection arrives from one address, so a cap counted in-process is either
meaningless or a self-inflicted outage.

The security policy that half of it needed now exists.
`Router::trusted_proxies` names the hops whose forwarding fields may be
believed, and `ByClientAddress` keys a rate limit on what they resolve to — so a
per-IP *rate* limit is honest behind a proxy where `ByPeerAddress` was silently
a global one. A per-IP *connection* cap is still absent, because a connection is
counted before any header is read and the policy lives after routing.

Unset, nothing is believed and `ByClientAddress` behaves exactly like
`ByPeerAddress`. RFC 7239 section 8.1 is why: the field "cannot be relied upon
to be correct, as it may be modified, whether mistakenly or for malicious
reasons, by every node on the way to the server, including the client making the
request." A limiter reading it unasked would let a client choose the bucket it
counts against — a limit that looks like one and is not, which is worse than
none.

Trust also names the one field the trusted hops write: `ProxyHeader::Forwarded`
or `ProxyHeader::XForwarded`, and only that one is read. A proxy appends to one
and passes the other through as the client sent it, so the request cannot be
what chooses between them. Neither is a default, because guessing wrong is the
same spoof: an AWS ALB appends to `X-Forwarded-For`, and a service reading
`Forwarded` behind it lets the client write its own address.

An IPv4-mapped address (`::ffff:10.0.0.1`) is read as the IPv4 host it embeds
everywhere — the peer a dual-stack `[::]` listener reports, a forwarded hop, a
trusted address or network — so `10.0.0.0/8` trusts an IPv4 proxy on either
listener. Matching families strictly instead would ignore every forwarding field
on a dual-stack listener, silently. `::ffff:0.0.0.0/96` is refused like `/0`,
since it is every IPv4 address.

### A response no type predicts

The soundness invariant is *emitted ⊇ observable responses* for the responses
Kynos produces. A **431** from hyper's own header parsing is not one of them: it
is written by the protocol driver before any route matched, so it reaches no
operation and no `Responses` implementation ever saw it. It joins the panic, the
unhandled 500 and the upstream proxy on the list of responses the invariant does
not reach — named here rather than left to be discovered, because a consumer
meeting one is entitled to know Kynos never claimed otherwise.

The **408** a stalled request body is answered with was on that list, and is
not any more. The server once wrote it in place of the operation's response,
dropping the interceptors' headers and leaving an `Observer` inside the chain
recording a response the client never received. A stall now fails the read
with `BodyStalled`, a body extractor answers it with the 408 `BodyRejection`
declares, and the server adds only `Connection: close`. Declaring it puts a
408 on every operation that takes a body, and `TestClient` exercises it by
holding each request body to the same idle timeout a served one is held to.

## Preflight

A CORS preflight is answered by the router, not by a chain.

It is registered as an operation on the matched path while the service is built,
after the description has been assembled. That ordering is the whole design:

- **It contributes no `paths` key.** Not because a filter removes it, but
  because `describe` had already finished when it was created.
- **It appears in no `Allow` header.** The `Allow` loop runs before
  registration, so a 405 still names only the operations the description
  declares, and the HEAD each GET implies. Nor does it count as implementing
  `OPTIONS`, which is what decides a 405 from a 501.
- **A path that declares its own `OPTIONS` gets no synthesized one.** The
  user's operation wins by construction rather than by a race.
- **It runs no interceptor.** A browser sends a preflight with no credentials
  and no `Authorization`; an auth interceptor short-circuiting it would break
  CORS for every operation on the path. An interceptor covers the
  *operations* in its subtree, and a preflight is not one. Observers
  still see it, which is right — a preflight is worth logging.

An `OPTIONS` that is *not* a preflight — no `Origin`, or no
`Access-Control-Request-Method` — is answered exactly as it was before CORS was
mounted: the same `method_not_allowed` policy, and the same answer — a 405 with
the same `Allow`, a 501 where no operation implements `OPTIONS`, or the 200 a
path whose `QUERY` names an `Accept-Query` answers (see
[`routing.md`](routing.md#a-query-names-the-media-types-it-reads)).

The methods a preflight advertises are the ones the covering scope declares, and
the HEAD each of its GETs implies where the path declares no `head` — the Fetch
standard preflights a HEAD carrying an unsafelisted header, and that HEAD runs
under the GET's chain. So a `Cors` on a group owning `GET /x` advertises
`GET, HEAD` even where the router also owns `POST /x`. `Cors::allow_methods` overrides that, for a deployment fronting
routes Kynos does not serve.

**A path can be covered by more than one `Cors`.** A group's interceptor stack
is checked against the router's and never against a sibling's, on the premise
that no request reaches two operations — and a preflight is the request that
does, since it is answered once per path. So the answer is assembled per scope:
`Access-Control-Request-Method` picks the configuration whose real response will
honour it. A proposed method no scope covers is refused with no CORS header at
all where the path serves it under no `Cors`, whatever an `allow_methods`
override names: approving it would let a request's side effect run behind a
response the browser cannot read. For the same reason no answer advertises such
a method, since a browser caches every method an approved preflight lists and
sends a cached one with no preflight. A method the path does not serve is answered
by the first scope whose override names it, and refused where none does.

**Mount `Cors` outermost.** A short-circuiting interceptor mounted *outside* it
answers without the `Access-Control-*` fields, and the browser then reports an
opaque CORS failure in place of the status the service actually sent. A 429 from
`RateLimit`, a 413 from `BodySize`, a 503 from `Concurrency` and a 408 from
`Timeout` are all worth a client being able to read.

The converse composes already: `erased.rs` turns an inner `Err(Short)` into a
response that the outer `Next::run` hands back as a `Continued`, so a `Cors`
outside any of them decorates their refusals. Only the outside-in direction goes
wrong, and like [the cache ordering](#where-a-cache-sits) it is a rule a reader
has to follow rather than one the types keep — `CompatibleWith` compares a set,
and a set has no positions.

**One limit.** An endpoint-scoped `Cors` answers no preflight: an endpoint's own
interceptors stay inside the endpoint, which is what runs them, so preflight
registration cannot see them. Mount CORS at a router or group scope.
`a_cors_mounted_on_one_endpoint_answers_no_preflight` records the behaviour, so
closing the gap turns a test red rather than nothing.

## The one interceptor the router recognises by identity

Everything above is read from an interceptor's *types*. There is exactly one
exception, and it is bounded rather than general: while the router is built, it
downcasts each interceptor to `Cors` and asks the configuration two questions
the type system cannot answer.

Both are about a *value*. `allow_any_origin` and `allow_credentials` are
`mut self -> Self` builders on purpose — an allow-list read from the environment
at startup has to be applied conditionally — so whether they were both called is
not a fact a `const` can see. The two questions are whether the pair was
selected, which is refused (`Error::Middleware`) at every scope, an endpoint's
own included, and what a preflight on the covered paths should answer.

What stops this becoming a capability:

- The match is a closed list of two concrete types. `CorsDocumentation` is
  sealed, so there cannot be a third outside this crate. Inside it, nothing yet
  fails when one is added without a probe arm:
  `every_cors_documentation_state_is_one_of_the_two_the_router_recognises`
  pins the two states it transcribes, and cannot see `cors_config`'s arms.
- A third-party interceptor is never asked. `ErasedInterceptor::as_any` is
  `pub(crate)`, and there is no trait method an outside implementation could
  supply to be read this way.
- **Nothing read here reaches the description.** The refusal stops a document
  being produced at all; the preflight is registered after `describe` has
  finished. So the property this document opens with — that a declaration
  cannot disagree with behaviour, because it is the same text — is untouched.

## Repeatable response fields

`Set-Cookie` is the field HTTP forbids comma-joining, and it is the reason
`HeaderParams` has a `REPEATABLE` const at all.

A property of the *group* rather than a table of field names, because a
per-name allow-list is a table that goes wrong and the group already knows
whether its own fields comma-join. `false` — the default — inserts, which is
right for almost everything: a response carrying two `Content-Encoding` values
is one no client can decode.

Both ways a group reaches the wire — `Continued::with_headers` and
`WithHeaders::into_response` — go through one writer,
`response::headers::write`, so a group naming `Set-Cookie` twice reaches
the wire whole from a handler and from an interceptor alike.

**OpenAPI cannot say a field repeats.** `Response.headers` is a map keyed by
field name, so `SetCookies` declares one `Set-Cookie` entry and says the rest in
its description. That is the honest half of what can be said, and understating a
description beats claiming a shape the format has no way to express.

## The attributes a cookie carries

Seven, and the set is closed: `Path`, `Domain`, `Max-Age`, `Secure`,
`HttpOnly`, `SameSite` and `Partitioned`. `Cookie::removal` is the eighth thing
a caller reaches for and is not an attribute — it is a cookie with an empty
value and `Max-Age=0`, carrying whatever scope the original was set with,
because a user agent matches a removal on `Path` and `Domain` and ignores one
that does not.

Three of them are supplied rather than merely accepted, because the alternative
is a cookie the service believes it set and the client silently discarded:
`SameSite=None` implies `Secure`, `__Secure-` implies `Secure`, and `__Host-`
implies both `Secure` and `Path=/`. Both prefixes match in any case, so
`__host-` is completed and refused on the same terms as `__Host-`: RFC 6265bis
§5.4 has user agents match them case-insensitively, and §4.1.3's case-sensitive
wording only says what a server may rely on when reading a name.

**`Expires` is deliberately absent.** RFC 6265bis §4.1.2.2 gives `Max-Age`
precedence wherever both appear, so a cookie carrying both is one attribute
stating the lifetime and one being ignored. `Max-Age` is also a duration, which
is what a server actually knows; `Expires` is an absolute HTTP-date, so
emitting one means trusting the client's clock against the server's.
`Max-Age=0` is the removal, so nothing needs a date in the past either, and a
fractional lifetime is rounded up to the next second so that only an explicit
zero ever sends it.

So a cookie's expiry is still expressible, and expressed once: it is `Max-Age`,
stated as a duration.

The set being closed is asserted rather than intended.
[`response/cookie/tests.rs`](../crates/kynos/src/response/cookie/tests.rs)
reads the builders off the source and counts them against the sweep that
renders them, so an eighth attribute that no test exercises fails the build
instead of shipping unasserted.

## What the cookie interceptor is not

`SetCookies` writes cookies. It does not sign them, encrypt them, or keep a
session, and none of the three is a gap to close later.

Nor does it set the cookie a handler mints per request, such as the session a
sign-in hands out: a `CookieSource` sees the request, not what the handler
decided. The handler returns that cookie itself, as
`WithHeaders<T, response::cookie::SetCookieHeaders>` built from the `Cookie`
with `into()`. It is the group `SetCookies` adds, so it is described, written
and refused the same way, and the description declares `Set-Cookie` on that
operation alone.

A cookie carrying a credential is a
[`SecurityScheme`](../crates/kynos/src/security/mod.rs) rather than a parameter
— `extract::params::cookie` has said so since it landed — and signing or
encrypting one is how that credential is protected. That puts it on the
authentication side of the line [`security.md`](security.md) draws, where Kynos
ships the carrier and not the verifier. It would also arrive with a crypto stack
(`hmac`, `sha2`, `aes-gcm`, a source of randomness) that the dependency table
has no row for and that no feature gate could contain, since the jar would be in
the default build.

Sessions are named in [`architecture.md`](architecture.md#invariants)'s third
invariant as the example of what a layer above Kynos owns.

**CSRF and a credential guard do not exclude each other.** `Auth<S>` is not an
interceptor. It is a guard — the sealed `Guard` in the handler's first argument
slot, implemented in [`security/auth.rs`](../crates/kynos/src/security/auth.rs)
— and its 403 reaches
the document through `OperationCx::add_responses`, never through a `const`.
`CompatibleWith` compares only interceptor `Short`s, and `Auth<S>` has none, so
`Csrf`'s 403 (`CrossSite`) never meets the credential guard's in that comparison
and the two compile beside each other. `guard_first` does not change that: it
runs the guard at a point of a scope's chain, as an interceptor would, but
declares nothing there, so the guard stays out of `CompatibleWith` — see
[`security.md`](security.md#a-scope-may-run-the-guard-before-its-interceptors).

The overlap is about *description* rather than compilation: a CSRF 403 and an
`Auth` 403 on one operation are one entry, since a description files one
response per status. `Responses::union_from` joins the two descriptions rather
than keeping whichever landed first — but neither 403 narrows its `type` unless
told to: `Csrf::problem_type` names one for `CrossSite`, `Scopes::FORBIDDEN_TYPE`
names one for a `Scoped` guard, and a bare `Auth` names none. Left at the
default, the schema stays the shared component and a client cannot tell the two
refusals apart from the declaration alone. Understating a description that way
is the failure mode this project accepts elsewhere for the same reason.

The crypto objection above is real for *token-based* CSRF: a synchroniser token needs randomness, an HMAC and
somewhere to keep the token, which is a session. [`Csrf`](../crates/kynos/src/middleware/csrf.rs)
avoids all three by not having a token — `Sec-Fetch-Site` is set by the browser
and script cannot forge it, so an unsafe request that says it came from another
site can be refused on that alone. Four header comparisons, no dependency.

The fallback for a browser too old to send it compares `Origin` against the
request's own authority, and that authority is read from the request target
*or* from `Host`. RFC 9113 §8.3.1 replaces `Host` with the `:authority`
pseudo-header, which `http` puts on the URI rather than in the map, so reading
`Host` alone found no authority on any HTTP/2 request — and refused every
same-origin unsafe request from exactly the browsers the fallback exists for.
The target wins where both are present: an HTTP/1.1 request carries an
authority there only in absolute form, and RFC 9112 §3.2.2 has an origin server
ignore `Host` beside one. `Cache` keys on the same reading, so the two cannot
disagree about which host a request was for.

**What `Csrf` does not defend: DNS rebinding.** A page at `attacker.example`
that re-resolves its own name to `127.0.0.1` sends its requests with
`Host: attacker.example`, `Origin: http://attacker.example` and
`Sec-Fetch-Site: same-origin` — truthfully, since to the browser the service
*is* that origin. `Csrf` admits it, correctly for what it checks. The defence is
a check of the authority against the hosts the service answers for, which
`TrustedHosts` makes; a loopback service with no credentials needs both.

**A posture decided at run time.** The cross-site risk exists only while the
credential is ambient, and a service that runs with or without one learns which
from its configuration, after the router is built. `Csrf::when(fn(&C) -> bool)`
decides only where the context says so, and still declares the 403: the
document describes what an operation *may* answer in any deployment, and a
description that changed with configuration would be one no client could be
generated against. `Csrf::check(&Parts)` is the same decision, public, for an
application that has to make it where no interceptor reaches — inside an
authenticator, say, which alone knows whether the credential it was handed was
ambient. It answers `Result<(), CrossSiteReason>`, naming the rule that refused
so a metric or a log line can be labelled by it (`CrossSiteReason::as_str` is
the stable label); `permits` is `check(..).is_ok()`. The reason stays off the
wire: the interceptor's 403 is one refusal whatever the rule, since telling a
forger which rule caught it helps nobody else.

## The identifier `RequestId` assigned

`RequestId` writes one identifier under every name its header group declares,
on the request and on the response, and hands the same value on as an
`AssignedId`: in the request's extensions before the rest of the chain runs,
and in the response's on the way out. Reading it names no header, so it is the
same call whichever group the router was given — a handler takes
`Option<AssignedId>`, an interceptor mounted inside reads `AssignedId::of`,
and an observer `AssignedId::of_response`. `RequestId::of` and `of_response`
are the same two readers.

Reading the header instead is the trap this closes: `XRequestId::decode`, or a
literal `"x-request-id"`, reads the *default* group, so a router switched to a
group of its own with `.header::<G>()` leaves every such read silently empty. Nothing
fails to compile, and the description is still right; only the log is wrong.

It is absent where no `RequestId` reached the request — an operation outside
the group it is mounted on, a request an earlier interceptor answered — and
where the group refused to encode it, since that 500 carries no identifier
either. The handler argument is therefore an `Option` that never rejects and
describes nothing: the header is the covering `RequestId`'s to describe, and
an argument that refused an uncovered operation would add a status for a
mounting mistake.

`Trace`'s closing event logs the `AssignedId` the response carries, not a field
of the identifier's name, so a header some other code wrote is not logged as
the request's identifier. Its opening event cannot: observers run before any
interceptor, so nothing has been assigned yet, and `correlating` still supplies
the names and the trust setting that event reads an inbound identifier by. A
`Trace::span` mounted inside `RequestId` opens with the `AssignedId`; mounted
outside, with what the client sent.

## The level a request is logged at

`Trace::level` sets one level for both events and the span. `level_for` lets
the status choose the closing event's level instead, so a 5xx can be logged at
`ERROR` and found by an error filter, without an observer of its own that
logs the line again. Only the closing event reads it, since the opening
event and the span begin before any status exists. It works the same in
either call order: `level` never replaces the rule. A request abandoned before
its response head closes with a `request abandoned` event at `level`, since it
has no status for the rule to read.

It takes a `fn(StatusCode) -> Level` and not a closure, so `Trace` stays one
type that clones and prints with `Debug`. A rule fixed in the framework,
such as "5xx at one level", could not log a 429 or a 503 at its own. The rule
reads only the status, which is what says whether an exchange failed; a rule
that needs the response's headers belongs in an `Observer`.

## The trace a request span joins

`Trace::span` creates its span under whatever span is current, and a layer
such as `tracing-opentelemetry` takes a new span's remote parent from the
context current *when the span is created*. `TraceSpan::parent_from` is that
moment: its function is called with the request just before the span is
created, and what it returns, a propagator's context guard, is held across the
creation and dropped right after, before the chain runs. The guard type is the
application's, so neither `tracing` nor any propagator's types reach a Kynos
signature, and which format is read, and whether a client's `traceparent` is
believed at all, stays the operator's decision.

It is a `fn`, as `level_for` is, and it is called only when the span is
created: a span the subscriber filters out has no parent to take. The guard is
never held across an `.await`, so a `!Send` one fits. The span's type records
the guard's, `TraceSpan<G>`, rather than boxing it per request; `TraceSpan`
alone still names the span without one.

`TraceSpan::on_open` is the other moment: called with the request inside the
open span, after the guard is dropped and before anything mounted inside runs.
It records a field the request alone determines, or sets a parent through a
layer that accepts one after creation. It too runs only for a created span.
Both hooks exist so that joining a trace never means re-implementing the span
in an interceptor of one's own, losing the fields, the level and the
`status` and `latency_ms` this one records.

## Trusted hosts

`TrustedHosts` refuses a request whose authority — the target's, else `Host`,
read as `Csrf` and `Cache` read it — names a host not on its list, with 421
Misdirected Request. RFC 9110 §17.1 leaves the server to decide which
authorities it answers for, and §7.4 and §15.5.20 name 421 as the answer to a
request for one it does not. Django's `ALLOWED_HOSTS` answers 400; a 400 says
the request was malformed, and a rebound request is well-formed and merely sent
to the wrong server.

**The host, not the port.** A rebinding page reaches the service on the port it
listens on and names that port, so comparing ports would refuse nothing an
attacker sends. Hosts compare case-insensitively, a trailing `.` ignored and
an IP literal canonicalised, on both the request's side and the list's.

**No wildcard.** For `Csrf`'s reason: a name under an allowed suffix is a name
whoever takes the subdomain over can rebind.

**`allow_loopback`** admits `localhost`, every `.localhost` name (RFC 6761 §6.3
has resolvers answer those with loopback themselves, so no page can rebind
one), and every loopback address. `0.0.0.0` is not one.

**Every method.** A rebinding page wants to *read* the service, so a safe method
is no exception, unlike `Csrf`'s. Mount it outermost, where it also covers the
404 and 405 a router answers for no operation.

**No authority.** A request naming none — no target authority, and a `Host`
absent or, as RFC 9112 §3.2 has a client send for such a target, empty — is
refused, since nothing names a host to admit. `admit_no_authority` admits it:
no browser omits the authority, so a rebinding page cannot either, and a local
tool that names no host keeps working.

**Decided where `Csrf` is.** The same reasons apply, so the same surface:
`when(fn(&C) -> bool)` decides only where the context says so and declares the
421 either way, and `check(&Parts) -> Result<(), UntrustedHostReason>` is the
decision, public, with `admits` as `check(..).is_ok()`. An authenticator that
refuses a rebound or cross-site request itself calls both checks and answers
with its own status. There is no 403 variant of the interceptor: the posture
mounts `Csrf` beside it, and two interceptors answering one status on one
operation are refused, since a client could not tell which replied.

## Vary is declared apart from the names

`Vary` is the one response header two interceptors may both contribute to, so it
has a channel of its own: `HeaderParams::VARIES` rather than `NAMES`.

RFC 9110 §12.5.5 defines it as an unordered set of field names. `Compression`
varies on `Accept-Encoding` and `Cors` varies on `Origin`, and both belong on the
same response — a browser-facing service wants that pairing. Naming `vary` in
`NAMES` would have it refused, and the conflict check is right about
every *other* header, so the fix is to stop calling this one a conflict rather
than to weaken the check.

Kynos merges what is declared into whatever `Vary` the response already carries:
case-insensitively, because a field name is; and never past `*`, which already
says the response depends on more than field names can express. The merge runs
in both places a group reaches the wire — `Continued::with_headers` and
`WithHeaders::into_response` — so the two cannot disagree.

`VARIES` is never described. A shared cache reads `Vary`; a client generator has
no use for it. Getting this wrong is not a missing nicety: a CORS response that
varies on `Origin` without saying so lets a cache hand one origin's
`Access-Control-Allow-Origin` to another, which defeats the check entirely.

## Where a cache sits

Outermost but one. `Conditional` outside `Cache`, and `Cache` outside `Cors`
and `Compression` — outside being the *earlier* `intercept` call, per
[the ordering rule](#the-order-a-chain-runs-in).

The first half is what makes the pair worth having: a hit turned into a 304 has
produced only the *cached* body. The other way round, the handler runs and its
work is thrown away — which `Conditional` costs anyway, and which a cache is
there to avoid. The second half is so that what gets stored is a response whose
negotiated headers have already landed.

**The order is documented, not enforced.** Enforcing it needs a marker threaded
through `CompatibleWith` for one interceptor, which generalizes the `Cors`
downcast into exactly the capability this document bounds elsewhere.

Getting the first half backwards is not cosmetic. `Cache::Short` is `Infallible`
and a hit is served by constructing a `Continued` rather than by calling
`next.run`, so a hit never reaches an interceptor mounted *inside* the cache: a
`Conditional` there answers a miss and nothing else, and the 304 the pairing
exists for is unreachable on exactly the request that should get it.
`a_conditional_over_a_cache_answers_a_hit_with_no_body` in
[`tests/cache.rs`](../crates/kynos/tests/cache.rs) is what holds it, and it
holds only because the route it mounts states a lifetime — over one the store
never keeps, `Conditional` alone answers identically and the test asserts
nothing about the pair.

What *is* enforced is the case where getting it wrong is catastrophic. A
response carrying `access-control-*` headers whose `Vary` does not name `origin`
is refused outright, because storing one hands one origin's
`Access-Control-Allow-Origin` to another and defeats the check entirely.

So is the case of a guarded operation. A hit is served before the handler's
`Auth` or `MaybeAuth` runs, and a credential need not travel in
`Authorization`, the one field RFC 9111 §3.5 names. A response to an operation
declaring a security requirement is therefore stored, and served from the store,
only where it says `public` or `s-maxage`. A requirement that also admits
anonymous access counts, since an anonymous response replayed to a credentialed
caller is the same leak run backwards. An unchecked route is described by
nothing, so only `Authorization` covers it.

The other half — a `Cache` *inside* `Compression` — is not refused either, and
needs no refusal: the body is stored and tagged over identity octets, and the
encoder leaves a strongly tagged response alone, so one strong validator never
names two representations (RFC 9110 §8.8.1). A weak validator still compresses,
and is the right validator for revalidation anyway.

### Why a hit is not a new response

`Cache::Short` is `Infallible`. A hit replays a status the operation already
declares, so a cache invents nothing and contributes no response of its own.
What it adds is `Age`, and under `deriving_etags` an `ETag`.

That does mean the cache constructs a `Continued` outside `Next::run`. The
constructor is `pub(crate)`, so a third-party interceptor still cannot mint one;
and the invariant it protects is intact, because what is replayed is a response
*the operation itself produced* and that passed the storability rules before it
was stored.

The only other such place is `RequestId` when its correlation group refuses to
encode. It mints the 500 a refused group answers with in place of any response
(see [the rule](#the-rule)) without running the chain, so no handler acts on a
request the response refuses. It invents nothing either: running the chain and
attaching the group would have replaced whatever came back with that same 500.

`Conditional::Short` is `NotModified`, and 304 *is* a new status, so it is
declared. It is answered **after** the chain runs, because RFC 9110 section 13
evaluates a precondition against the current representation and only the handler
knows what that is — a `Continued` deliberately cannot change a status.

### And only from a 200

RFC 9110 section 15.4.5 defines 304 as the answer to a request that "would have
resulted in a 200 (OK) response if it were not for the fact that the condition
evaluated to false". The status is therefore part of the precondition rather
than a filter for failures, and the guard is an equality against 200 rather
than `is_success()`.

The difference is five statuses — 201, 202, 203, 204 and 206 — and 206 is the
one that bites. A 304 replays `ETag` and `Vary` and never `Content-Range`, so a
client resuming a download would be told its copy is current with no way to
tell whether that meant its *range* or the whole representation.

### What an unsafe method's precondition does not get

`If-None-Match` on a `POST` or `PUT` is read and then dropped: the request
proceeds as though it carried no precondition.

Section 13.2.2 step 3 says an `If-None-Match` that evaluates false answers 304
for `GET` and `HEAD` and **412** for anything else, and 412 is the create-only
idiom — `If-None-Match: *` on a `PUT`, meaning *only if it does not exist yet*.
Under Kynos that precondition is ignored and the write lands, which is the lost
update the mechanism exists to prevent.

It is a gap rather than a decision, and it is a gap for a structural reason:
412 is a status `NotModified` does not declare, and widening `Short` to carry it
would add 412 to every operation the interceptor covers — including every safe
one, which can never produce it. Closing it properly needs a precondition guard
whose declaration varies with the method, which the contribution model states
once per interceptor rather than once per operation. Until then, a service
relying on create-only semantics must enforce them in the handler.

### What a stored response is filed under

RFC 9111 §2 keys a stored response on the request method and the whole target
URI. `PrimaryKey` holds the method, the target's path and query, and its
authority — lowercased, as RFC 3986 §3.2.2 compares a host — so a handler that
picks a tenant from the host is never answered from another tenant's copy, and
a write to one host drops only that host's entry. The authority is the one
`Csrf` reads: the target's, else `Host`.

**The scheme is left out**, which departs from §2. Behind a TLS-terminating
proxy the service cannot see the scheme the client used, and a key holding a
guessed one would change with the deployment rather than the request. The cost
is that `http` and `https` share an entry. A default port is not stripped
either, for the same reason: which port is default depends on that scheme. Two
spellings of one origin cost a miss, never a wrong hit.

**A request saying `no-cache` is answered by the handler.** §5.2.1.4 forbids
reusing a stored response for it without validation, and `Cache` does not
validate, so the lookup is skipped. What the handler produces is stored as any
other response is, since the directive limits reuse rather than storage.
`Pragma: no-cache` is not read: §5.4 deprecates the field and places no
requirement on a cache receiving it.

### What is never stored

`no-store` from either side, `no-cache`, `private`, `Vary: *`, any response
setting a cookie, and a credentialed request whose response did not say it was
shareable.

The cookie rule has no opt-out. Replaying a response that mints a session to a
second client is the worst bug a cache has, and `Vary` cannot protect against
it: the cookie is in the *response*, and nothing in the request selects it.

A body `Cache` will not buffer — one past `max_body_bytes`, or a stream, which
states no length — is not stored either, and is forwarded exactly as it arrived.

**There is no heuristic freshness.** RFC 9111 section 4.2.2 permits one, and
every heuristic is a guess that turns a correct origin into an incorrect cache.
A response that did not say how long it may be reused is not reused;
`default_freshness` is opt-in and documented as the guess it is.

**A lifetime stated badly is stale, not defaulted.** Section 4.2.1 reads
`s-maxage`, then `max-age`, then `Expires` minus `Date`, and the first present
decides. Where it is unreadable (`max-age=abc`, `Expires: 0`), repeated, or
already past, the response is stale — the section's encouraged reading — and
`default_freshness`, which is for a response that stated nothing, does not
stand in. A quoted `max-age="60"` is read as 60: section 5.2 has a recipient
accept the form a sender must not generate.

`stale-while-revalidate` and `stale-if-error` are absent, and not as an
oversight: the revalidation is a background task — a `tokio::spawn` outside
`server/` — which would be an eighth row in the runtime allowance table for a
nicety, and a stale response is one the operation's description has no way to
mark.

### What a write drops

RFC 9111 section 4.4 requires a cache to invalidate the target URI on a
non-error status to an unsafe method, and a non-error status is a 2xx or a 3xx.
So a `POST`, `PUT`, `PATCH` or `DELETE` drops what was stored for that target,
and a 4xx or 5xx answer to the same request drops nothing — a refused write
changed nothing worth paying a handler call to rediscover.

Two details are decisions rather than mechanics.

**`QUERY` is safe, whichever `http` resolves.** RFC 10008 section 5.1
registers it as safe, so a search over a collection leaves the collection's
stored listing in place. `Cache` keeps its own safe set rather than asking
`http::Method::is_safe`, whose answer for `QUERY` changed in `http` 1.5.0: one
Kynos release should not invalidate differently by a dependency's patch level.

**Both stored methods are dropped, not the one that arrived.** The requirement
invalidates a *URI*; `PrimaryKey` carries the method; and only `GET` and `HEAD`
are ever stored. So the key a `POST` would build names nothing at all, and
dropping that key would satisfy a reading of the rule while leaving in place the
exact copy the client is about to read back.

The `Location` and `Content-Location` invalidations in the same section are a
MAY and are absent. Honouring them means comparing origins, since the section
forbids invalidating across one, and a URI parsed out of a response header is
not something the router can map back to a `paths` key — so the entry to drop
could not be named even after the check passed.

## Security headers

`SecurityHeaders` sets `Cache-Control: no-store`, `Referrer-Policy: no-referrer`
and `X-Content-Type-Options: nosniff`; `strict_transport_security` and
`deny_framing` add `Strict-Transport-Security` and `X-Frame-Options: DENY`.
Each opt-in is a type parameter, because each adds a declared name and a name
`CompatibleWith` compares has to be in a `const`. The parameters are named
markers rather than `bool`s, `SecurityHeaders<Hsts, DenyFraming>`, so a
returned interceptor's type reads as what it sends, and each position takes
its own sealed trait, so the two cannot be given in the wrong order.

**Each field replaces what the chain set.** That is what lets the document
state every fixed field as a `const`: a handler's own `Cache-Control` surviving
beside a described `no-store` is a description the wire contradicts. An
operation that wants its clients to store it does not belong under this
interceptor. The values are deliberately not configurable — one that is a
runtime choice cannot be a `const`, and `Referrer-Policy` and `Cache-Control`
values that loosen the default are each a decision an operation's own headers
state better.

**HSTS is withheld over plain transport.** RFC 6797 §7.2 forbids sending it
otherwise, so it is sent only where a trusted hop's
`Forwarded` scheme says `https`, or, where no hop stated one, where the socket
the client itself connected on completed a TLS handshake. Behind a proxy that
terminates TLS, `Router::trusted_proxies` is what makes it reach the wire at
all. Withheld means removed: a policy a handler set is replaced by nothing, as
every other field is replaced by its value. It is described as optional for the same reason, and as an unconstrained
string, since its `max-age` is configured at run time.

**Where it sits.** Outermost: before `Conditional`, so a 304 carries the
fields too, and before `Cache`, so the cache reads the handler's own lifetime
and stores while the client is told `no-store`. Inside a `Cache` it is not
wrong, merely useless to the cache — every response it sees says `no-store`, and
RFC 9111 §3 forbids storing one. `tests/cache.rs` holds both orders.

## Stamped headers

`Stamp<H>` sends a header group on every response, for a value the whole API
shares, such as its version. A group of `()` fields under
`#[header(value = API_VERSION)]` names the constant the application already
has, so the value is written once and described as that value's `const`:

```rust,ignore
Router::new().intercept(Stamp::new(Versioned { version: () })?)
```

**It is an interceptor, not a router setting.** A `Router::response_headers`
would be a second way to add a header beside `Adds`, and the checks every
interceptor gets would have to be written again for it: the collision check
against another interceptor adding the same field, a group scope and an
endpoint scope, and the order below. As an interceptor it gets them all, and it
is described as every interceptor is.

**It is encoded once.** `Stamp::new` encodes the group and keeps the fields,
so a response pays for inserting them and never for encoding them. That is
also where a group that cannot be sent is refused, with
`MiddlewareError::UnencodableStamp`, rather than on every response as a 500.
A value that differs between requests is not a stamp's: an interceptor of its
own computes it.

**Each field replaces what the chain set**, for the reason
[security headers](#security-headers) give: a handler's own value surviving
beside a described `const` is a description the wire contradicts. A handler
declaring the same name keeps its own entry in the description, since a
placement never overwrites a header a response already declares, so that one
response is described by the handler's schema while it carries the stamp's
value; a handler has no reason to send a field a stamp owns.

**It is declared with `Placement::Every`, and sits outermost.** It writes
everything that passes through it, so every response beneath it carries the
group: the handler's, an extractor's or guard's refusal, an inner
interceptor's short circuit, the 500 of a panic an endpoint's own
`catch_panics` recovered, and the router's own 404. What is answered outside
it goes without: an interceptor mounted before it, a panic recovered by a
router's or group's `catch_panics`, whose recovery wraps every interceptor of
both scopes, and a guard that a `guard_first()` called before the stamp runs
outside it, its refusal and its recovered panic alike. So mount it with the first `intercept` call. `tests/middleware.rs`
holds both sides.

The description says the same: the group, with each fixed field's `const`, on
every response a covered operation declares, a Kynos refusal's included, and
not on the 500 of a panic recovered around it. A refusal shared under
`components/responses` carries the group where every operation sharing it is
stamped, and an operation the stamp does not cover refers to an entry of its
own. A response the application declares by `$ref` carries it as
[placement](#declaring-is-not-describing) says: on the component where every
reference to it is stamped, and on a copy in place of each stamped one
otherwise.

## Opaque

The vocabulary is
[built](../crates/kynos-openapi/src/annotation/mod.rs) and
[checked](../crates/kynos-openapi/src/validate/rules/opaque.rs), and the router
side that produces it is
[in `router/service.rs`](../crates/kynos/src/router/service.rs)'s `mark_opaque`.

`unchecked` and `Opaque` are cause and effect, not alternatives, and the
distinction is worth being precise about:

- **`unchecked` is the waiver.** Author-side, opt-in, feature-gated. It is the
  application owner asserting they know what they are doing, and it stays
  exactly as it is.
- **`Opaque` is the record that waiver leaves on the document.** Framework-side,
  derived, per-operation. Nobody writes `Opaque` by hand.

The invariant: **`Opaque` marks affected operations unverified, and never omits
them.** A document that silently drops an operation is worse than one that flags
it, because the omission is invisible to the consumer that trusts it.

The escape hatches have different blast radii for the same underlying
situation. The waiver must mark exactly what
it reaches:

| Escape hatch | Record | Where |
| --- | --- | --- |
| [`Unchecked<T>`](../crates/kynos/src/schema/unchecked.rs) | `x-kynos-unchecked` on the schema | The schema only; the operation is not marked, because a hand-written schema is not an undeclared effect |
| `layer_unchecked`, `into_tower_unchecked` | `x-kynos-opaque` on each covered operation | The covered subtree only, never the whole document |
| `route_unchecked` | An entry in `x-kynos-opaque-routes` | The document root; no `paths` key |
| `upgrade_unchecked` | An entry in `x-kynos-opaque-routes` | The document root; no `paths` key |

**A route with no expressible template gets no `paths` key.** This was once
specified as "operation emitted, flagged `Opaque`", which cannot be honoured:
a catch-all matches a set of paths that no single template describes, so every
key that could be minted is a claim about either the path or a parameter that
the service does not honour. The literal wildcard mints a parameter named
`*path`; a synthesized `{path}` promises a value that never contains an
unescaped `/` and always does; the bare prefix claims an operation that 404s.

Soundness does not require a `paths` entry — it requires that a consumer is
never *unaware* of what the service serves. A root-level array is visible,
greppable, diffable and reported by `validate`, and it leaves the path rules
in [`validate/rules/paths.rs`](../crates/kynos-openapi/src/validate/rules/paths.rs)
meaning what they say.

That also dissolves the `upgrade_unchecked` exception rather than adding one.
A connection that has left HTTP has no vocabulary in any version of the
specification, so it too is a route with no expressible template: same record,
different reason, no special case.

Two records rather than one stretched over both, because there are two
situations. `layer_unchecked` covers *real operations on real paths* whose
behaviour is unverified — the path is true, so the operation stays in `paths`
and carries a marker. `route_unchecked` has no operation to hang a marker on.

`x-kynos-document-not-authoritative` survives as a *derived* summary — true when
any operation is opaque or any route is recorded — rather than as the
mechanism. It is recomputed rather than set, in both directions, so a document
edited after the fact cannot keep a stamp it no longer earns or lose one it
does. That preserves the
one-glance signal for a consumer while confining the damage to the operations
actually affected: one unchecked layer on one subtree must not taint three
hundred operations it never touches.

## Tower interop

Interoperability costs a declaration or a waiver in either direction:

- **Outward is a waiver.** A Kynos application mounts into an outer `tower`
  stack only through `Service::into_tower_unchecked`, behind the `unchecked`
  feature. Whatever wraps the service is outside the document, so converting
  flags every operation `Opaque` (`UntypedLayer`) rather than letting the
  document claim what a layer it cannot see may change.
- **Inward requires a declaration.** A `tower` layer placed *inside* the stack
  must either be expressed as an `Interceptor` with a contribution, or be taken
  under a waiver that marks its subtree `Opaque`.

This keeps the invariant intact while leaving the ecosystem's migration path
open, which matters more than purity: an application that cannot adopt Kynos
incrementally will not adopt it.

## Sharing and testing an observer

`Router::observe` takes its observer by value, and `Arc<O>` and `Box<O>` are
observers wherever `O` is, `dyn Observer<C>` included. One `Arc` installed on a
public and an operator router reports both to one registry. The forwarding is
the framework's rather than left to a newtype because every hook but
`on_response` has a default body: a forwarder written before a hook was added
still compiles, and answers the new hook with the no-op instead of the inner
observer. `middleware/tests.rs` counts the hooks it forwards against the trait.
The cost is coherence: an application's own `impl Observer<C> for Arc<T>` or
`for Box<T>` overlaps these wherever `T` is an observer, so it no longer
compiles. That is a break on a `frozen` row, declared by its `!` commit. An
impl that only forwarded is deleted; one that did more moves onto a newtype
of its own.

`Exchange`, `Abandonment` and `Completion` are `#[non_exhaustive]`, so a test
builds one with `new`, and `Route::new` names the operation it reports. That
unit-tests an observer's hooks without serving a request. They are public
rather than behind `test-util`: the router calls the same constructors on every
request, so a gate would mean declaring each twice, one per visibility, and an
event carries no authority a forged one could abuse — unlike `Continued`, whose
constructor stays crate-private. A field added to an event later starts from a
default with a setter of its own, so `new`'s signature holds.

## Composition

Interceptors are erased *for execution*, at every level. A router, a group and
an endpoint hold the same list and run it the same way.

That is not a performance trade against a statically composed chain — it is the
only shape available.
[`Next<'a, C>`](../crates/kynos/src/middleware/mod.rs) has two parameters and
appears in `Interceptor::intercept`'s signature, so a chain composed in the
type system would need a tail parameter that infects every interceptor anyone
writes. The terminal is boxed regardless, since `Endpoint` returns an opaque
future and a router holds endpoints it cannot name. A route with no
interceptors calls the terminal directly and pays nothing.

A phantom list of interceptor *types* rides alongside for checking, which the
objection above does not reach: it is not a composed chain, nothing is called
through it, and `Next` keeps its two parameters. `Router`, `Group` and
`EndpointBuilder` each carry one, and
[`CompatibleWith`](../crates/kynos/src/middleware/stack.rs) is what
`intercept` bounds on — so two interceptors that would collide are rejected
where the second is mounted, wherever the lists being joined hold both.

Whole stacks meet at `group`, `nest`, `merge` and `mount`, and `CompatibleStack`
checks that cross-product. `mount` is why `routes!` expands to a tuple rather
than to an `Endpoints`: a collection filled one operation at a time cannot say
what its members carry, so building one would erase the endpoint-scoped
interceptors the check needs. `Endpoints::from_routes` is the exception,
since it takes the whole tuple and keeps its stacks as a type parameter. Two
*operations* are never checked against each other, since no request reaches
both.

### Two lists, not one

`Router` carries **two** phantom lists, and the reason is that they are checked
in opposite directions. `Group` carries only `I`; why it gives `S` up is
[below](#why-a-group-leaves-out-what-its-operations-hold).

| Parameter | Holds | Obliges |
| --- | --- | --- |
| `I` | the interceptors mounted on this scope | covers every operation, so an incoming sub-stack must clear it |
| `S` | what the scopes mounted here brought | covers subtrees, so an incoming sub-stack must **not** be compared against it |

Only `intercept` reads `S`, because only `intercept` covers everything already
mounted. `group`, `nest`, `merge` and `mount` check the incoming stack against
`I` alone and then fold it onto `S`.

Folding the two together would be the obvious simplification and is wrong: a
group's `Cors` would then be compared against a sibling group's, and a router
serving two resources that each permit their own origins would stop compiling.
`tests/cors.rs` mounts that program twice, deliberately.

The fold goes through
[`Flatten`](../crates/kynos/src/middleware/stack.rs), which erases an empty
stack — so `routes![a]` carrying `()` and `routes![b, c]` carrying `Both<(),()>`
both leave a router's type exactly as it was. That is not a nicety: without it,
`router = router.mount(..)` and a conditional mount would stop compiling, which
are the two idioms `Router::docs` returns `Self` to preserve.

**Every `Router` builder returns all four parameters, and every `Group` builder
its three.** At run time nothing is dropped — `describe` concatenates the
router's chain with each mounted operation's — so a
builder returning `Self` or a type naming fewer parameters would make the check
an ordering accident: `intercept` before `group` refused and `group` before
`intercept` not, though the chain that runs is the same. A return type naming
fewer parameters than its type has is well-formed — the rest take their
defaults, and a defaulted phantom list is an empty one — so nothing else would
fail. `every_builder_preserves_the_type_parameters` in
[`tests/ui.rs`](../crates/kynos/tests/ui.rs) counts the arguments of every
builder's return type, and `tests/ui/antipattern/` carries one case per scope,
each with the control that fails if the check over-rejects instead.

### Why a group leaves out what its operations hold

A group is the unit an application returns from a function — one per
resource, assembled in its own module and handed to the router in another. With
`S` in its type, putting a body limit on one upload inside `routes!` changed
that function's signature to
`Group<App, Propagate, (), Cons<BodySize, Cons<BodySize, ()>>>`, and every
change to one operation's limit had to be copied into a return type it is no
business of. So `Group::mount` returns `Self`: the type names what the group
applies, and `-> Group<App>` holds whatever its operations carry.

Nothing stops being checked, but some pairs are checked later. `mount` still
compares what the operations hold against the group's own interceptors at
compile time. The pairs the type no longer carries — a `Group::intercept`
written after the `mount`, and every scope the group ends up under — are
compared as the router is built, by the same rule, through
[the check below](#what-the-compile-time-check-cannot-see): a collision there
fails `validate`, `openapi` and `build` rather than the compiler. No type can
both leave an interceptor out and be checked against it, so that is the whole
price of the signature. Apply a group's interceptors before its `mount` to keep
them compared by the compiler. A group's own interceptors stay in `I`, so a
router checks them against its own at compile time as before.

The alternative was an explicit `Group::seal` dropping `S` on request, and it
was refused: the signature churn is the default an application meets first, and
a `seal` that dropped `S` without a build-time comparison behind it would trade
the churn for collisions nothing reports.

### What the compile-time check cannot see

Wherever no type carries both halves of a pair.
An [`Endpoints`](../crates/kynos/src/router/endpoint/set.rs) filled with
`push` declares `Stacks = ()` by construction, so an endpoint-scoped
interceptor that reaches a router through it arrives with nothing to compare,
and a `Group` leaves what its operations hold out of its type by design. An
`Endpoints` built by `from_routes` does not erase: it carries its members'
interceptors as its `S`, and is checked as the `routes!` would have been.

The router compares those pairs as it is built instead, and refuses the build
with `RouterError::InterceptorsCollide` at the operation. Each operation
`EndpointBuilder` makes hands the router what its own interceptors declare,
through a hidden `Endpoint` method defaulting to nothing, beside the one that
already reports a `Cors` it cannot honour. That is not the `contribution`
method [this document opens by refusing](#why-the-declaration-is-the-signature):
it is read off the same associated types `intercept` took, so it cannot
disagree with what runs. An `Endpoint` written by hand declares nothing, an
interceptor of an `EndpointBuilder` it wraps included, so mount the builder
itself. Each is compared against every interceptor covering the
operation, and against a group's scoped away from its method, which the
compile-time rule compares too.

The check costs the build one walk of the operations, and nothing per request.

What either check compares is `const` data — `HeaderParams::NAMES` and
`ShortCircuit::STATUSES` — so it costs no request anything and nothing in the
emitted document. Header names compare case-insensitively, per RFC 9110.

An interceptor is handed the [`Route`](../crates/kynos/src/router/operation.rs)
it covers while it runs, through `Next::route` — `None` around a fallback,
which covers no operation. That is what keeps a metric
label keyed by the `paths` key rather than by the request path, so label
cardinality is bounded and the label cannot disagree with the description.

It is *not* handed one while declaring, because there is no declaring step left
to hand it to. Declaring differently per operation is expressed by mounting
different instances at different scopes, or one instance scoped to methods with
`Group::intercept_when` — which is the same principle as above, and which every
interceptor Kynos ships was already doing: not one of them consulted the
`Route` argument the old `contribution` method gave it.

## Conformance

The invariant is a claim about a running service, so it has to be tested like
one: a harness checking live responses against the emitted document across a
matrix of owned layers, in CI. The matrix mounts nine of the shipped
interceptors; `Cache`, `Compression`, `Decompression`, `BodyTimeout` and
`SecurityHeaders` are held by their own targets instead, and all but the last
by [`tests/interceptors.rs`](../crates/kynos/tests/interceptors.rs)
([`testing.md`](testing.md#the-taxonomy)).

That harness is [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs), and it
runs. It asserts in both directions, which is what makes it a conformance check
rather than a smoke test: `assert_conformance` says nothing happened the
document did not predict, and `assert_declared_responses_covered` says nothing
the document predicts went unexercised. The second is coverage over the
*contract*, and it is why every interceptor there sits on a group holding
exactly one operation — a limit mounted at the router would declare its status
on all of them, and every one would then have to be made to produce it.
[`nfr.md`](nfr.md#middleware) carries it as `partial` — a response header the
document never declares goes unreported — and what it caught on
its first run is in
[`testing.md`](testing.md#what-the-harness-found-on-its-first-run).

A response declaring *no* representation is checked too. Declaring nothing is a
claim about the exchange rather than the absence of one, so a body or a
`Content-Type` arriving under it is reported. A defect there is in what an
interceptor *declares* rather than in what it does, which is a class of error no
type check reaches.

This harness is not the only instrument for that class, and is not the cheapest.
`every_short_circuit_declares_the_content_it_sends` in
[`tests/interceptors.rs`](../crates/kynos/tests/interceptors.rs) asserts the
same agreement directly, with no document, no client and no route: it drives
each short circuit's value and compares what reaches the wire against what
`Responses` declared. What the matrix buys instead is reach: it holds anything
on a live exchange, an application's own short circuit and a handler included,
where the sweep is total only over the set Kynos ships.
[`testing.md`](testing.md#the-sweep-and-the-matrix-assert-one-property-over-two-sets)
records what each one covers. Prefer the direct assertion for a claim about a
type, and reach for the matrix when the claim is about an exchange.

What it is not is a property test. The matrix is enumerated, so it covers the
layers Kynos owns in the arrangements that file names — not every stack a
reader can assemble. Adding an owned layer means adding it there.

## Rationale

*Non-normative. This section explains the reasoning behind the rules above so
that revisiting them is possible on the merits.*

### What a tower layer actually does to completeness

Four behaviours account for essentially all of it:

1. **Short-circuiting** — returning 401 or 429 without reaching the handler, so
   the document omits a status the service demonstrably returns.
2. **Body and header rewriting** — changing the shape of a response the handler's
   type already described.
3. **Route injection** — serving a path that appears nowhere in `paths`.
4. **Retry** — silently altering the idempotency semantics a consumer reasons
   about, without changing any individual response.

The first three are visible in a response. The fourth is not, which is why
declaration rather than observation is the only mechanism that catches it.

### Why CORS is written here rather than borrowed

`tower-http::cors` is the obvious thing to depend on, and it does not fit. Its
configuration types — `AllowOrigin`, `AllowMethods`, `AllowHeaders`,
`ExposeHeaders`, `MaxAge` — are opaque: the inner enums are private and the
readers (`to_header`, `is_wildcard`) are `pub(crate)`. Kynos has to *read a
configuration back*, twice: to refuse a combination the protocol cannot honour
while the router is built, and to synthesize a preflight from the operations a
path declares. Neither is possible through those types, so depending on them
would buy the constructors and none of the behaviour. No other crate in the
hyper or tower stack carries CORS types on their own.

What is here therefore matches `tower-http`'s surface where the difference
would be a missing capability, and departs from it where the difference is the
point:

| `tower-http` | Kynos |
| --- | --- |
| `allow_origin(Any / exact / list / predicate)` | `allow_any_origin`, `allow_origins`, `allow_origins_matching` |
| `allow_origin(mirror_request)` | any permitted origin is echoed already, except under `allow_any_origin` alone |
| `allow_headers(Any / list / mirror_request)` | `allow_any_header`, `allow_headers`; the wildcard echoes what was asked under credentials, and names `authorization` beside `*` without them |
| `expose_headers(Any / list)` | `expose_any_header`, `expose_headers` |
| `max_age(Duration)` | `max_age` |
| `allow_credentials(bool)` | `allow_credentials` |
| `allow_methods(Any / list / mirror_request)` | derived from the methods the covering scope declares, plus the HEAD each covered GET answers; `allow_methods` overrides |
| `vary(list)` | derived; a declared header name is a `const`, so it is not a builder's to set |
| `allow_credentials(predicate)`, `max_age(dynamic)` | absent |
| `allow_private_network` | absent |
| `CorsLayer::permissive()`, `very_permissive()` | absent |

The derived and absent rows are decisions rather than gaps.

`allow_methods` is derived because the alternative is a second place to state
what the router already answers on the path, and two statements of one fact
drift. `vary`
is derived because `HeaderParams::VARIES` is a `const` the collision check
reads while the program is compiled; a value a builder set at run time is not
one the compiler can check two interceptors against.

A credentials predicate and a dynamic `max-age` are per-request decisions that
change what a *shared cache* may reuse, and neither varies on a field a cache
keys on. `allow_private_network` sends
`Access-Control-Allow-Private-Network`, a header from a draft that has since
been renamed; adding it is the same squatting the rate-limit headers above
refuse, and it stays out for the same reason.

`permissive()` is a one-line constructor for the configuration a service should
arrive at deliberately. `Cors::new()` permits nothing and every widening is a
call a reviewer can see.

### The cost of owning the common layers

Owning the common layers has an ergonomic dividend beyond correctness: it
removes `tower-http` version-skew pain, which is a real and recurring tax on
applications in this ecosystem.

The price is bus factor — every owned layer is ongoing maintenance.
The mitigation is to keep each one small enough that a single contributor can
hold it in their head and own it.
