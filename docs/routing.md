# Routing

## Path templates

[`PathTemplate`](../crates/kynos-openapi/src/model/paths/template.rs) is the
only parser for a path in the workspace. The route attributes call it rather
than reimplementing it, because two notions of "valid path template" that could
disagree is exactly the drift this framework exists to prevent.

What it enforces:

| Rule | Rejected as |
| --- | --- |
| The template begins with `/` | `MissingLeadingSlash` |
| Outside `{}`, no `?` and no `#` | `NotAPath` |
| Outside `{}`, only `pchar` and `/` | `IllegalLiteralCharacter` |
| A `%` introduces two hex digits | `MalformedPercentEncoding` |
| Braces balance; `{` inside a name is unbalanced | `UnbalancedBraces` |
| `{}` holds a name | `EmptyExpression` |
| No variable name repeats | `DuplicateVariable` |
| No segment is empty | `EmptySegment` |

`pchar` is RFC 3986 §3.3: ASCII alphanumerics, `-._~`, the sub-delimiters
`!$&'()*+,;=`, `:`, `@`, and percent-encoded triples. Every other character —
including every non-ASCII character — has to arrive percent-encoded. `/` is
permitted in a literal run because it is the segment separator rather than a
`pchar`, and segmentation is checked separately.

`?` and `#` get their own error rather than being reported as illegal
characters, because a template carrying one is more likely a whole URL pasted in
than a stray byte, and the diagnostic should say so.

Two properties are easy to get backwards:

**A trailing `/` is legal.** The grammar is
`path-template = "/" *( path-segment "/" ) [ path-segment ]`, so the final
segment is optional. `/users` and `/users/` are therefore *different paths* —
which is what makes trailing-slash handling an application-level policy rather
than a parse question.

**Variable names are barely checked at all.** Anything except a brace is
accepted, including a `/`. That is not laxity: the OpenAPI grammar admits it, and
`PathTemplate` is the document model's type, so it must be able to hold a
template that arrived in an externally authored description. Kynos's own
narrower contract is enforced elsewhere — see the next section.

[`normalized`](../crates/kynos-openapi/src/model/paths/template.rs) replaces
every name with `{}`. Two templates are the same path if and only if their
normalized forms are equal, which is what makes "two paths differing only in
variable name" a checkable violation rather than an opinion. `with_prefix`
concatenates, trimming a trailing `/` off the prefix, and re-parses — so a
prefix that collides with one of the template's variables is caught by
`DuplicateVariable` rather than by a separate rule.

## The routing contract is narrower than the model

Kynos does not route catch-alls. A path parameter value must not contain an
unescaped `/`, so `/assets/{*path}` has no OpenAPI equivalent: no path template
is true of it, and every `paths` key that could be minted would be a claim about
either the path or a parameter that the service does not honour.

That check does **not** belong inside `PathTemplate`, and its absence there is
deliberate. `{*path}` is a legal OpenAPI variable name, and the model has to
round-trip an externally authored description without rewriting it. Rejecting
the name at parse time would make the model lossy in order to enforce a routing
rule the model does not have.

The enforcement point is `Router::mount` and the composition methods that feed
it: a template whose variable name begins with `*` is refused there, before
`matchit` is asked to insert it, and the router reports it rather than serving
it. The same check refuses a segment carrying two variables — `/{a}-{b}` is a
legal OpenAPI template that `matchit` cannot take apart, so it too is a path the
router declines rather than one the model rejects.
[`architecture.md`](architecture.md#what-does-not-move-and-why) records the same
boundary from the dependency's side.

The escape hatch is
[`route_unchecked`](../crates/kynos/src/unchecked/route.rs), behind the `unchecked`
feature. It serves the route and gets no `paths` entry, recording it under
`OPAQUE_ROUTES_ANNOTATION` and stamping the document non-authoritative instead.

## Router, Group, and document scope

| Construct | Code scope | Document scope |
| --- | --- | --- |
| [`Router::mount`](../crates/kynos/src/router/mod.rs) | operations at the root | those operations' `paths` entries |
| [`Group`](../crates/kynos/src/router/group.rs) | one prefix, any number of tags, shared interceptors | prefix joins each path; each tag lands on each operation; each contribution merges into each operation |
| [`Router::nest`](../crates/kynos/src/router/mod.rs) | another router under a prefix | the prefix joins every path beneath |
| [`Router::merge`](../crates/kynos/src/router/mod.rs) | another router at the same level | the two operation sets union |
| [`Router::intercept`](../crates/kynos/src/router/mod.rs) | every operation in the router | every one of their descriptions |
| `routes![op.intercept(..)]` | that one operation | its description alone |
| [`Router::observe`](../crates/kynos/src/router/mod.rs) | every operation in the router | nothing — observers change nothing |
| [`Router::docs`](../crates/kynos/src/router/docs/) | two operations, at the paths the `Docs` names — one, the description, for `Docs::description_only` | one `paths` entry per operation, rendered from the very document that describes them |

A route attribute also emits `relative_uri`, taking exactly the path and query
types that route extracts — so a link that no longer matches its target is a
compile error. It is *relative* because the attribute knows only its own path
template: a `Group` or `nest` prefix is applied here, while the router is built,
which is after the expansion and out of its reach. A handler that needs the URI
a route is actually served at extracts a `Link` to it instead; see
[Typed URIs](#typed-uris).

Document-level members are set on the router, never patched onto `openapi`'s
output (rule 11). The lists — `server`, `tag`, `security_scheme` — union across
`nest` and `merge`. The singletons — `info` and `external_docs` — cannot, so the
outer router's value is published when it sets one, and otherwise the first
absorbed router's.

A tag is applied at five scopes, and they add rather than override:
`Router::tag`, `Group::tag`, `EndpointBuilder::tag`, `tag = T` on the route
attribute itself, and [`Docs::tag`](../crates/kynos/src/router/docs/mod.rs) on
the operations a reference mounts. `tag = T` and `Docs::tag` are facts about
the operation rather than about what encloses it: `Docs::tag` adds the own tags
of the operations its reference mounts, which no `Group` reaches. Only
`tag = T` is readable without building a router — it becomes
[`EndpointMeta::TAGS`](../crates/kynos/src/router/endpoint/meta.rs). The
attribute names one tag; the enclosing scopes are how an operation acquires the
rest.

They add in one order: the operation's own tags first — the attribute's, then
any `EndpointBuilder::tag`, or for a reference's operations its `Docs::tag`
calls in call order — and then every enclosing scope, **outermost first**. A router's blanket tag therefore precedes the tag of a group inside it,
and a nested router's precedes its own groups'. Most generators bucket an
operation by its first tag, so an operation that tags itself wins its own
primary bucket; one that does not is bucketed by its outermost enclosing scope,
which is the router rather than the group. Every scope registers the tag's
metadata alongside its name, so no operation is filed under a heading the
document does not declare.

Scope in the document matches scope in the router, exactly. A group is the
recommended unit of API structure — one per resource — because attaching
authentication to a group documents it on every operation underneath, correctly,
without anyone maintaining that by hand. An interceptor only some of a
resource's operations need — a larger body limit on its one upload — goes on
those operations inside `routes!`, so groups stay one per resource rather than
one per limit. Nor does a group split by which operations read a body: an
interceptor whose work is the body, as `BodySize`'s is, says so with
`Interceptor::COVERS`, and runs and is declared only on the operations whose
body something beneath it reads: the handler's last argument, or an
interceptor beneath it whose `Interceptor::READS_BODY` says it may. A `DELETE`
or an action `POST` in the same group declares no 413 it could never send,
while a request printer beneath the limit keeps every body it buffers bounded.
`READS_BODY` defaults to `true`, so an interceptor that never says leaves a
limit above it covering too much rather than too little.

What reaches a router is anything implementing `IntoEndpoints<C>`: an
[`Endpoints<C>`](../crates/kynos/src/router/endpoint/), an
[`EndpointBuilder`](../crates/kynos/src/router/endpoint/), an
[`AssetSet`](../crates/kynos/src/router/assets/mod.rs), or a tuple, array or
vector of those. `routes![..]` expands to a tuple rather than an `Endpoints<C>`,
so each member keeps the interceptor types the mount site checks. There is
deliberately no blanket `IntoEndpoints` over `Endpoint`, because it would
conflict with every container implementation — a downstream crate may
implement `Endpoint` for a tuple of its own types, and coherence has to assume
it will. A hand-written endpoint implements it with `type Stacks = ();` — it
carries no interceptor of its own the mount site can check — and an
`into_endpoints` of one line, `sink.push(self)`.

`Endpoints` is opaque and append-only. The prefix, the panic policy and the
interceptors belong to whatever is mounting, not to the endpoints, so there is
nothing there for a caller to reach into.

A module hands its operations out from a function, not a macro, through
`Endpoints::from_routes(routes![..])`. The tuple's type names every handler
and cannot be written; `Endpoints<C, S>` can, and `S` keeps what the members'
own interceptors were, gathered into one `stack![..]` in the order `routes!`
names them, so the mount site still checks them. Erasing them instead would
leave an upload's own `BodySize` under a group's smaller one for the build to
refuse, where the compiler could have. A set with no such interceptor is
`Endpoints<C>`.

A module that also chooses the prefix and the tags returns a `Group` instead,
and there the signature is `Group<C>` whatever its operations hold: `mount`
checks them against the group's own interceptors and leaves them out of the
type, and building the router compares them with
[everything else that covers them](middleware.md#why-a-group-leaves-out-what-its-operations-hold).

### The description a router serves is the one it emits

`Router::docs` is the only mount whose *payload* is the document. The bytes
cannot exist before `build`, because the operations it registers are in the
document they serve — and the page's pointer cannot be settled earlier either,
since a `nest` prefix is applied while the outer router is built, after the
`Docs` value was constructed. Both halves are therefore rendered at `build`,
which is what makes the served description byte-identical to `openapi`'s and the
page's link true of the path the route actually got.

It follows rule 11 rather than bending it: what is served is `openapi`'s own
output, not a document patched on the way past.

That is also why a service no browser reads mounts `Docs::description_only()`
rather than serving the document from a handler of its own: the handler's bytes
are a second rendering, and the description it serves cannot describe the
handler's own route as `build` does. The page half — its template, its policy
and the CDN it loads from — is then never mounted, described or rendered, and
`at` and `title` do not exist on that `Docs`, so a page setting cannot be
written where there is no page.

Nor is describing the route in the API's own words a reason for a handler of
its own. `Docs::describe_description` and, where there is a page,
`Docs::describe_page` take a `DocsOperation` whose `summary`, `description`
and `operationId` replace the defaults field by field. An `operationId` set
there is used as written, without `operation_id_prefix` or the router's
`OperationIdCase`, and is held unique
like any other, so the identifier a client already calls survives moving onto
`Docs`. The defaults name nothing a client cannot see, since the document is
the client's to read.

The routes are not hidden from `paths`, though that widens the published
contract. A described route missing from the document is what the conformance
harness catches, and hiding one through `unchecked` would stamp the whole
document non-authoritative.

## `validate`, `openapi`, `build`

| Method | Consumes | Returns | Fails when |
| --- | --- | --- | --- |
| `validate(&self)` | nothing | every `Violation`, warnings included | the router cannot be described at all |
| `openapi(&self)` | nothing | the `Document`, at the lowest version expressing this API without loss | any violation is error-level |
| `openapi_as(&self, v)` | nothing | the `Document` at version `v` | as above, or the API uses a construct `v` cannot express |
| `build(self, context)` | the router | a servable `Service<C>` | any violation is error-level |

`validate` is the one to put in an integration test: it catches the mistakes
that only appear across a whole API — a duplicated `operationId`, two paths that
differ only in variable name, a security requirement naming a scheme nobody
declared. `build` runs the same structural checks, so an API that cannot be
described correctly fails at startup rather than at documentation time.

What each violation says is wrong is a `kynos::router::error::RouterError`. A
rule the document breaks arrives as `RouterError::Spec`, wrapping the
`SpecError` a standalone `kynos-openapi` validator would report; the other
variants are what no document can hold — a match-table conflict, an operation
mounted twice, a short circuit disagreeing with its responses, an operation's
interceptor colliding with a scope's, a policy set on an absorbed router, an
operation without the guard the rest of its group takes
([security.md](security.md#a-groups-operations-take-a-guard-or-declare-that-they-do-not)).
`kynos-openapi` stays the document's vocabulary alone.

### One router value, described and built

The three readers borrow and `build` consumes, so a context that needs the
document — to serve a post-processed copy of it, say — is built between
`openapi` and `build` on the same value. A function returning that value
returns it `seal()`ed, as a `kynos::router::sealed::Sealed<C>`: the same four
terminal methods, and a type naming only the context. Opaque parameters,
`-> Router<C, impl PanicPolicy, impl Sized, impl Sized>`, were the earlier
answer, and they fail once the function takes a reference: under edition 2024
each `impl Sized` captures its lifetime, so the router borrows an argument it
holds nothing of, and a call on a temporary is E0716 until both say `+ use<>`.
`Sealed` erases `I` and `S` rather than hiding them, which costs nothing, since
they are compile-time records only, and keeps the panic policy as the one fact
`build` reads from `P`. Nothing can be added to a `Sealed`, since no stack it
erased could be checked against another interceptor, so a sealed router is
finished, which is what such a function means.

### Editing the description

`map_openapi(edit)` registers an edit the four readers all run, after the
document is assembled and before it is checked. A post-processed copy of
`openapi`'s result reaches only that copy; the edit also reaches the document a
built `Service` holds, validates responses against in `assert_conformance` and
serves through `docs`. Validation reads the edited document, so an edit that
breaks it fails `build` like any other violation, and the version is chosen
after it, from what it uses.

An edit may describe an operation differently, but not change which operations
there are. The router mounted them and dispatches by what the document says of
each one, so adding, removing or moving one, changing its `operationId`,
adding or removing its security requirement, changing the media types its
`QUERY` body accepts, or removing its `x-kynos-opaque` marker is a
`RouterError::MappedOperation` violation. Security presence keeps the response
cache from sharing a response a guard admitted, and a `QUERY`'s media types are
the `Accept-Query` its 415 sends, so both must stay what the handler enforces. Edits run in call order. An edit sees the whole document, so it is
set on the root router: on an absorbed one it is a
`RouterError::NestedRouterPolicy` violation, like the policies
[below](#application-level-policies).

Edits read every response inline. A response two or more operations declare
under the same status key, alike up to the key order of a nested free-form
object such as an example, is moved under
`components/responses` and `$ref`ed from each only after the last edit and
after the description is validated, so an edit changing it at one operation
leaves it unshared there rather than changing it everywhere, a violation the
edit wrote into it is reported at each operation it wrote it at, and a
response component the edit declares is never
overwritten: a minted name passes over it, and over any name a response `$ref`
already gives, and a response alike to it up to that order refers to it.
[`schema.md`](schema.md#the-order-components-are-emitted-in) says how the
minted names are chosen.

No marker records that a document was mapped. The edit is the application's own
declaration, checked like the rest of the document, which `Opaque` marks are
not: they record what Kynos cannot check.

### Which version `openapi` emits

The lowest one that expresses the API without loss: 3.1 for an API using no
3.2-only construct, and 3.2 for one that uses a `QUERY` operation, an item
stream (`Sse` or JSON Lines), an `in: querystring` parameter or a cookie marked
`#[cookie(style = "cookie")]`. Lowest rather than highest, because
a description a consumer's toolchain can read is worth more than one
advertising a version number, and nothing is lost by saying 3.1 when 3.1 is
enough.

**Not the `openapi32` feature.** Cargo unifies features across a dependency
graph, so which version a document claims cannot follow a flag any crate in the
build might turn on — a program whose own API never changed would otherwise
start emitting `openapi: 3.2.0` because something unrelated enabled it. The
feature gates which constructs a program can *write*; `openapi` reads which it
actually *used*.

`openapi_as` targets a version and never degrades to one. A 3.2-only construct
requested as 3.1 is a hard error listing what blocks it: a Server-Sent Events
response has no `itemSchema` in 3.1 to describe it with, and Kynos would rather
not emit at all than emit a description with the stream quietly missing. Reach
for it when a consumer pins a version, and let `openapi` decide otherwise.

### A `QUERY` operation requires its content

RFC 10008 makes a `QUERY`'s content and its media type the query, and requires
a server to fail one without a `Content-Type`. Two checks hold that:

- **Build time.** Validation refuses a `QUERY` operation whose `requestBody` is
  absent or not `required` (`SpecError::QueryWithoutRequiredBody`). An
  `Option<Json<T>>` body is refused with it: the request that would leave it
  `None` is the one the next check fails, so describing the body as optional
  invites requests that can only fail.
- **Request time.** A routed `QUERY` with no `Content-Type` value is a 400
  problem in place of its operation, described or unchecked. The router's and
  its groups' interceptors still run around it; the operation's own, which run
  inside the operation, do not. A value that is present but unsupported or
  malformed is left to the body extractor's 415.

### A `QUERY` names the media types it reads

RFC 10008 section 3's `Accept-Query` is rendered once, at build, from the
operation's `requestBody` content keys: an RFC 9651 List of Tokens, or Strings
where a type is no Token, with each parameter as a structured-field Parameter.
A key with a wildcard other than `*/*` or `type/*`, or a parameter no
structured-field key can name, is left out whole. Two responses carry it, and
no others:

- **The body extractor's 415 for a media type.** Added before the router's and
  its groups' interceptors see it (the operation's own run inside the endpoint,
  and see it without), and declared on the operation's 415 as an optional
  header. The 415
  for a content coding and the 400 for a missing `Content-Type` carry none.
- **A plain `OPTIONS` on the path.** Where the path declares no `OPTIONS` of its
  own, it answers 200 with `Allow`, `Accept-Query` and `Content-Length: 0`,
  out-of-document like the `HEAD` a `GET` implies, through the root router's
  interceptors as the dispatcher's 405 does. Its `Allow`, and every 405 on that
  path, names `OPTIONS`, and the service counts `OPTIONS` as implemented, so a
  plain `OPTIONS` on another path is a 405 rather than a 501. A declared
  `OPTIONS` keeps its own answer.

## Typed URIs

A route attribute emits an inherent `relative_uri` constructor beside the
endpoint type it generates
([`route/uri.rs`](../crates/kynos-macros/src/route/uri.rs)). Its signature is
derived from the handler's own extractors:

| Handler has | `relative_uri` signature |
| --- | --- |
| neither | `relative_uri() -> Uri` |
| `Path<P>`, `P` a group or one value | `relative_uri(path: P) -> Uri` |
| `Query<Q>` | `relative_uri(query: Q) -> Uri` |
| both | `relative_uri(path: P, query: Q) -> Uri` |

The values are percent-encoded on the way in, so a path parameter holding a `/`
survives as `%2F` rather than silently becoming two segments —
[`tests/typed_uri.rs`](../crates/kynos/tests/typed_uri.rs) asserts exactly that.

A value encoding cannot save is refused instead, by a panic naming the
parameter: an empty one, which leaves a segment no variable captures, and one
that renders its segment as `.` or `..` — alone, or completing literal text
such as `.{name}` — which URI resolution removes (RFC 3986 §5.2.4) even when
written `%2E`. A value taken from a request is the caller's
to validate before it reaches `relative_uri` or `Link::uri`. For the same
reason a `PathParams` field cannot be an `Option`: the derive refuses it.

Three mismatches are compile errors rather than runtime 404s: a handler with
`Path<T>` on a route with no variables, a route with variables and no `Path<T>`,
and a `Path<T>` that does not bind the template's variables — the last through
a `const` assertion the attribute emits against `PathBinding::NAMES`.
Extracting `Path<T>` or `Query<T>` twice in one handler is also rejected, since
neither the URI nor the description could say which one won.

### One value or a group

`Path<T>` takes a [`PathInput`](../crates/kynos/src/extract/params/path.rs):
a `PathParams` group, whose field names must match the template's variables in
declaration order, or one `ParamValue`, which reads a template of exactly one
variable whatever it is called. `Path(id): Path<Uuid>` on `/sessions/{id}`
needs no one-field group, and the parameter is described under `id`, with
`Uuid`'s schema and no description of its own; a group's field doc comment is
where a parameter is described. A value carries no name, so a template of two
variables is refused rather than read by position: a group names each one.

The two bind through one trait because coherence allows one blanket
implementation of it: every `ParamValue` gets `PathInput` through it, so a
group is the one implemented directly, which `#[derive(PathParams)]` does. A
type cannot be both a group and one value.

The value's variable comes from where its template is known. The route
attribute checks the count at compile time. The description reads the
operation's own template, before any prefix, so a router refuses an operation
an `EndpointBuilder` mounted at a template of other than one variable with
`RouterError::LonePathValue`. A request reads the last variable the match
captured, which is the operation's own because every prefix's come first.

### Links to where a route is mounted

[`Link<E>`](../crates/kynos/src/extract/link.rs) is a handler argument naming
the route `E`, whose `uri` renders the same parameters into the template the
built router mounted `E` at, every `Group` and `nest` prefix joined. Both go
through the `EndpointUri` implementation the attribute emits, whose `Params` is
`()`, `P`, `Q` or `(P, Q)` by the table above, so the two cannot render
differently.

The argument contributes nothing to the description, but describing it is how
the router learns the link exists. `validate`, `openapi` and `build` all refuse
a router holding a `Link` whose target it does not mount, or whose target sits
under a prefix variable nothing `E` extracts could fill, with `Error::Link`.
That makes `uri` infallible, and it means a router linking across a `nest`
boundary validates only once nested. The target is found by `operationId`,
which a built router holds unique, and confirmed by its method and template.
A service where no operation links carries no link table, so a request pays for
links only where one is extracted.

`operationId` defaults to the handler's function name and is overridden with
`operation_id = "..."` on the attribute. Override it only to keep a generated
client's method name stable across a refactor.

`Router::operation_id_case` spells every identifier the framework derived in
one case — `OperationIdCase::LowerCamel` publishes `fn get_user` as
`getUser`, and the HEAD a bare `head` derives as `headUser`; an asset's and a
docs page's identifiers are derived too. An identifier written by hand,
`operation_id = "..."`, `head = "..."` or the builder's, is never recased, so
it stays the one exception a reader sees on the route. The default,
`AsWritten`, publishes the function's own name: a case is a choice about the
generated client, and a default that renamed every operation would surprise
anyone reading the handler. Everything downstream reads the recased name — the
document, interceptors and observers, a `Link`'s lookup — and uniqueness is
checked after recasing, so a derived `get_user` beside a written `getUser` is
a repeated `operationId`. Like the policies below, it is set on the root
router only.

## Application-level policies

[`FallbackPolicy`](../crates/kynos/src/router/policy.rs) and
[`TrailingSlashPolicy`](../crates/kynos/src/router/policy.rs) are set once, on
the root router, and have no per-route form.

Only the root router's policies apply, so a router that is nested or merged may
not set one: each of the three below, `trusted_proxies`
([`http::forwarded`](../crates/kynos/src/http/forwarded.rs)) and
`operation_id_case` (above), called on an
absorbed router is a `RouterError::NestedRouterPolicy` violation that fails
`openapi` and `build`. Setting the default counts too — the root's value would
override it just the same, and a setting that is silently dropped, a trusted
proxy above all, is worse than a refused one.

| Policy | Applies to | Values |
| --- | --- | --- |
| `not_found` | no route matched | `Problem` (default), `Empty` |
| `method_not_allowed` | path matched, method did not (405); no operation anywhere implements the method (501) | `Problem` (default), `Empty` |
| `trailing_slashes` | a request differing only by a final `/` | `Strict` (default), `Redirect`, `Lenient` |

None of them adds a `paths` entry. An unmatched path, a wrong method and a
trailing-slash variant are all outside the description, and settling them once
at the application level is what keeps the paths *in* the description exact.
The root router's own interceptors still run around each of those answers, and
every observer hears of them with no route; see
[`middleware.md`](middleware.md).

`Redirect` and `Lenient` both accept a second spelling of a path and differ in
whether the client is told. `Redirect` answers 308, so a client that follows it
learns the declared form. `Lenient` serves both spellings from the operation the
declared one names and never mentions the difference — reach for it where the
extra round trip is not available, such as a client that will not replay a
non-idempotent method, or a directory-style path genuinely reachable both ways.

Neither adds or removes anything but the final slash. Neither changes casing,
and neither normalizes an individual route.

`Lenient` registers the flipped spelling in the match table and nowhere else.
The consequences are all of one piece: `paths` still carries exactly the key
that was declared, `MatchedPath` still reports the declared template rather than
becoming one label per spelling, `Allow` is still computed from the declared
operations, and the synthesized `OPTIONS` still covers both. A route declared
both ways keeps both entries — the declared spellings are registered first, and
a flipped spelling that collides with one is discarded.

The `Allow` header on a 405 is derived from the operations actually declared on
that path, plus `HEAD` wherever `GET` is declared. RFC 9110 §9.3.2 defines a
HEAD as the GET without content, so a `get` operation answers both, and by
default no `head` is minted into the document; a declared `head` wins. No
response to a HEAD carries content, whatever answered it.

`#[kynos::get(.., head)]`, or `EndpointBuilder::describe_head`, describes that
HEAD as an operation of its own: the GET's, as the router finished it, with no
response carrying content and every header kept. Range handling is defined for
GET alone (RFC 9110 §14.2) and a HEAD's `Range` is ignored, so the GET's
`Range` and `If-Range` and its 206 and 416 are left out. A
[`map_openapi`](#editing-the-description) edit sees that HEAD. One it leaves
unchanged is derived again from the components the edits leave, so a `$ref` to
a response or parameter an edit declares is resolved as one the router
declared is; one it changes is the application's account of it, left as the
edit wrote it, content included. It is opt-in because
a default would add an operation, and an `operationId`, for every `GET` in
every document. A bare `head` names it after the handler (`get_file` describes
`head_file`); beside an explicit `operation_id` it is named, `head = "..."`.
It runs the GET's handler under the GET's chain, so `Allow`, the implemented
set and every CORS scope read as they do for an undescribed HEAD, while
observers and interceptors see it under its own `operationId`, as a declared
`head` would be. A path declaring a `head` beside a GET that describes one is
refused, `HeadDescribedTwice`: both were asked for, and one is a mistake.

A method no operation in the service implements is a 501 with no `Allow`,
decided before the 404 or 308 on an unmatched path and instead of the 405 on a
matched one: RFC 9110 §15.6.2 makes it a property of the server, so no 404 or
redirect precedes it. A method implemented on some other path is still a 405. A
CORS preflight is answered by the synthesized preflight on a covered path even
where nothing implements `OPTIONS` — see
[`middleware.md`](middleware.md#preflight).

## The `matchit` contract

`matchit` is the router, declared by `crates/kynos` and named only under
[`router/`](../crates/kynos/src/router/). What routing depends on it for:

- A `{param}` matches exactly one path segment and never crosses a `/`. That is
  the same rule OpenAPI's path templating has, which is why the two can share a
  syntax without a translation step.
- A capture is a borrowed slice of the request path, not an owned `String`.
  The routing path's allocation requirements in [`nfr.md`](nfr.md#routing) rest
  on this property: zero heap allocations is recorded there as `absent`, and
  as decided rather than open, since each block a static match still
  allocates is attributed and kept, and the enforced ceilings hold the path at
  that count.
- Catch-all patterns are understood by `matchit` and rejected by Kynos above it,
  which is why the anti-pattern and the crate can coexist.

**The allocation caveat.** The allocation requirement is scoped rather than
absolute, and the scope comes from the router's actual guarantees. `matchit`
captures parameters into a fixed inline buffer of three and spills to the heap
beyond it; backtracking out of a static segment into a parameter sibling
allocates once as well. Both are reachable through ordinary REST shapes, so the
requirement is written against routes of at most three parameters with no
static/dynamic sibling overlap. Widening it later is a measurement, not a
rewrite.

## Rules

The normative home for four of the [anti-patterns](../README.md#anti-patterns).

| # | Rule | Enforced by |
| --- | --- | --- |
| 3 | No wildcard or catch-all routes | `Router::mount`, above `PathTemplate`. [`router::assets`](../crates/kynos/src/router/assets/) is how static files are served *without* one: a fixed set is enumerable, so every path is a literal |
| 9 | No header-based API versioning | nothing mechanical |
| 10 | One application-level slash policy, or none | `TrailingSlashPolicy` has no per-route form |
| 11 | The emitted document is never hand-patched | `Router::openapi` returns an owned `Document`; nothing exposes the built service's document mutably |

**#9 has no enforcement point, and that is worth stating rather than hiding.**
OpenAPI expresses paths; a version carried in a header is invisible to `paths`,
so two versions of an operation collapse into one entry that describes neither
faithfully. Nothing in the type system can see a convention a service applies to
a header it never declared — and Kynos will not let that header be declared
either ([anti-pattern #5](handlers.md#rules)). Put the version in the path.

**#11.** `Router::openapi()` is the only supported path from code to
description. If it cannot express something, that is a bug worth reporting
rather than routing around: a document patched after emission is a document that
no longer follows from the types the server runs on, which is the one property
the whole design buys.

## Rationale

*Non-normative. This section explains the reasoning behind the rules above so
that revisiting them is possible on the merits.*

### Why the model is more permissive than the router

It would be simpler to reject `{*path}` in `PathTemplate::parse` and have one
rule in one place. The cost is that `kynos-openapi` stops being able to hold a
document it did not produce — and consuming an external specification in order
to *verify* code against it is a stated goal, not a hypothetical one
([`architecture.md`](architecture.md#invariants), invariant 3).

The general principle: the model's job is to be true of OpenAPI, and the
router's job is to be true of what Kynos can serve. Where those differ, the
narrower rule goes in the narrower layer. A parser that enforces a consumer's
policy is a parser that cannot be reused by a second consumer.

### Why route attributes do not restate the signature

An attribute DSL such as utoipa's `#[utoipa::path(responses(...))]` is written
by hand beside the code it describes, and nothing keeps the two in step — the
most common way a generated document ends up wrong. So `#[get]` and its siblings
carry only what the types cannot: the method, the path and prose. What they add
over the builder form is compile-time checking, chiefly that a path template's
variables match the handler's path parameters.

### Why fallbacks are not routes

Modelling a 404 handler as a route would put an entry in `paths` for a path that
does not exist, or a wildcard entry that claims every path exists. Both are
worse than the honest absence, and the honest absence costs a client nothing: a
consumer that meets an undocumented 404 has met the HTTP default, not a
surprise. The same reasoning is why `FallbackPolicy` chooses only the *shape* of
the body — an RFC 9457 problem document or nothing — and not its status.

### Why no served operation is left out of `paths`

An operation the application would rather not publish, such as a `/metrics`
scrape, is still one the listener serves, and a document leaving it out is no
longer true of that listener. Recording the omission in an annotation would not
restore that: every consumer that does not read it sees a service with one
operation fewer than it has. So no route attribute omits a typed operation, and
`route_unchecked`, which serves a route with no `paths` entry, stamps the whole
document non-authoritative in exchange: it exists for routes Kynos cannot
describe, not for one it would rather not publish.

The document describes a router, so an operation leaves a document by leaving
its router. An internal operation goes on a second router, served on a second
listener the public cannot reach, where its own document describes it;
[production.md](production.md#internal-operations) shows the two sharing a
context and one shutdown. Where only one listener is available, the operation
stays in the public document under an `internal` tag, which client generators
can filter on.
