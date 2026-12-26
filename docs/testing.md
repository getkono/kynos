# Testing

What each kind of test can prove that no other kind can, where it lives, and
which kind a given module owes. [`nfr.md`](nfr.md) records which guarantees
these are asked to enforce; this document is about the mechanics.

## The taxonomy

| Kind | Lives in | Runs under | Proves | Status |
| --- | --- | --- | --- | --- |
| Unit | a sibling `tests.rs`, or an inline `mod tests` while the module is one file | `cargo nextest` | internal logic, including private items | in use |
| Doctest | the item's own documentation | `mise run test:doc` | that documented code compiles, and that undocumentable code does not | in use |
| Integration | [`crates/kynos/tests/`](../crates/kynos/tests/) | `cargo nextest` | that the public surface composes as a user would compose it | in use |
| UI snapshot | `crates/kynos/tests/ui/` | `trybuild` | the exact text of a diagnostic | in use |
| Property | `crates/kynos-openapi/tests/`, over `support/`'s generators | `proptest` | round-tripping, determinism and totality over generated documents | in use |
| Conformance | a harness over a fixture app | `TestClient` over live responses | against a running service, that each observed status is declared, its body validates against the declared schema or is absent where none is declared, and every declared required header was sent — undeclared headers are not reported | in use |
| Fuzz | [`fuzz/fuzz_targets/`](../fuzz/fuzz_targets/), over a committed corpus | `cargo fuzz`, on the latest nightly | that a parser of untrusted input neither panics nor breaks its round trip or oracle on inputs nobody wrote — see [Fuzzing](#fuzzing) | in use |

Tests move to a sibling `tests.rs` once a module passes ~400 lines, whether or
not that module also becomes a directory — the two halves of the layout rule are
separate, and [`nfr.md`](nfr.md#the-module-size-budget) says why the second one
is a prompt rather than a trigger. That is why unit tests appear at
[`error/rejection/tests.rs`](../crates/kynos/src/error/rejection/tests.rs) beside
a module well past that line — every rejection type, and a size that moves
whenever one of them gains a status — and at
[`middleware/compression/tests.rs`](../crates/kynos/src/middleware/compression/tests.rs)
beside another, rather than inline.

The sibling file is the settled shape here even below that line — `di/`,
`schema/` and `response/negotiate/` all keep one while sitting well under 400 —
so what the rule really fixes is the point past which staying inline stops being
a choice. No library module in the workspace holds an inline `mod tests`.

Each integration file exists for one reason. `hermeticity.rs` and `ui.rs` are
different kinds of thing and are covered below.

`alloc.rs` is a third: it asserts a cost rather than a behaviour, and the kind
it belongs to is allocated by [`performance.md`](performance.md#the-taxonomy)
rather than by the table above. The two documents divide by question — this one
says what a guarantee owes, that one says what a *feature costs the request
path* — and `alloc.rs` is filed here as well because the inventory above claims
to be every integration target, and a claim of completeness is worth only as
much as its exceptions. [`alloc_body.rs`](../crates/kynos/tests/alloc_body.rs),
[`alloc_codecs.rs`](../crates/kynos/tests/alloc_codecs.rs) and
[`alloc_serve.rs`](../crates/kynos/tests/alloc_serve.rs) are filed here
under the same exception and for the same reason: they assert a cost too, and
each is a target of its own rather than more rows in `alloc.rs` because a
`#[global_allocator]` measures the whole binary it is installed in, so a body
constructor's number, a codec's and a served request's cannot share a file with
the routing path's.

| File | Asserts |
| --- | --- |
| [`pipeline.rs`](../crates/kynos/tests/pipeline.rs) | an `async fn` is a `Handler`, `routes!` collects it, `Endpoints` accepts it, mounting reaches the context that supplies its dependencies, each route attribute writes its own method, and both ends of the arity list typecheck |
| [`derives.rs`](../crates/kynos/tests/derives.rs) | every derive expands to a well-formed implementation of the trait it claims, and what the code a derive generates does at run time — the query, path, header and cookie decoders, `ParamValue`, `Reply`, `ApiError`, and a carrier reading its `reads` group — the recorded exceptions to a derive being a type-level surface |
| [`flatten.rs`](../crates/kynos/tests/flatten.rs) | that a flattened field's description agrees with the JSON its type writes and reads, held to serde's own read by a real JSON Schema validator over the emitted schema. Behind `macros` and `test-util`, which carries the validator |
| [`aliases.rs`](../crates/kynos/tests/aliases.rs) | that a name serde reads under an `alias` means to a validator what it means to serde, for the bounds no `flatten.rs` case reaches, held to serde's own read rather than to the emitter's JSON `derives.rs` pins. Behind `macros` and `test-util` |
| [`constraints.rs`](../crates/kynos/tests/constraints.rs) | that each extractor enforcing the `#[schema(...)]` bounds the description emits — `Json<T>`, a `JsonLines` or `JsonSeq` record, a `QueryString<T, Json>`, `Form<T>` and `MultipartForm<T>` — agrees with a draft 2020-12 validator over the schema `T` emits on what it admits, and refuses at the pointer of each member that broke a bound. A recorded exception to a derive being a type-level surface, as `derives.rs`'s decoders are. Behind `macros`, `json` and `test-util`, with `form` and `multipart` for those bodies and `openapi32` for the records and the query string |
| [`errors.rs`](../crates/kynos/tests/errors.rs) | each extractor rejects with the rejection type its signature names — and "each" is counted against the source: a sweep reads every `FromRequest`, `FromRequestParts` and `Guard` implementation out of `src/` and compares the types it finds with the ones witnessed, so an extractor added without a witness fails the build |
| [`extractors.rs`](../crates/kynos/tests/extractors.rs) | what the extractors deciding from more than one input read, refuse and describe, each driven through the public trait and held to the exact rejection: which side of a `OneOf` its `Content-Type` selects, and that a malformed side fails as itself; that an `Option` body is absent only without a `Content-Type` and an octet of content, and that content without one is a 415 naming no type; the closed table of parameters each text codec accepts after its media type, that a media type marker carrying a parameter is matched by type and subtype and accepts exactly the parameter it declares, and that multipart reads `boundary` and no other parameter, alone and as a `OneOf` side; and that a `QueryString` is percent-decoded and read as one JSON document. Each beside the request body or parameter the same type describes. Behind `macros`, `json` and `form`, with the multipart cases behind `multipart` and the `QueryString` cases behind `openapi32` |
| [`reporting.rs`](../crates/kynos/tests/reporting.rs) | every public error type `kynos`'s own source declares — the build and startup failures an application reports from `main`, the rejections, and the refusals a constructor or reader returns — is `Error + Send + Sync + 'static`, and "every" is counted against that source: a sweep reads each `thiserror::Error` derive and `impl std::error::Error for` out of `crates/kynos/src/` and compares the types it finds with the ones witnessed and the private ones no caller can hold, so an error type added without a witness fails the build. The `kynos-openapi` error types re-exported as `kynos::openapi` are outside the sweep, which counts only `kynos`'s own declarations |
| [`typed_uri.rs`](../crates/kynos/tests/typed_uri.rs) | a route attribute's `relative_uri` percent-encodes its parameters, refusing — by panic — an empty value and one that renders its segment as `.` or `..`, alone or with the template's literal affixes, `%2E` included, while rendering dots that make no dot segment; and that the hand-written fixture it encodes with describes what it encodes — a `Schema` body nothing executes cannot disagree with the `encode` beside it; and that a `Link` renders the same parameters under every prefix its target was mounted beneath, from a scope that is not the target's, and finds a target whose `operationId` the router recased, while a router linking to an operation it does not mount, or through a prefix variable, refuses to build |
| [`size.rs`](../crates/kynos/tests/size.rs) | a build failure does not inline a `Violation`, a `Result` costs no more than it, and which of the three bodies Kynos erases are zero-sized — the reasons `alloc_body.rs`'s counts read the way they do, filed here because a `size_of` needs no allocator |
| [`alloc.rs`](../crates/kynos/tests/alloc.rs) | what the routing path allocates per route shape, that a replayed request costs what the first one did, and what one interceptor adds to a request, at stack depth 0/4/8, with the width of the future dispatch returns guarded beside it, and one characterization of a dependency rather than of Kynos: that `http`'s header map costs the same two blocks presized as grown, the premise for responses growing theirs. It owns a `#[global_allocator]`, which is why it is a target of its own rather than a sibling `tests.rs`: installed in the library's unit-test binary the counter would reach every unit test in it. Its counting harness is [`tests/support/counting.rs`](../crates/kynos/tests/support/counting.rs), included by `#[path]` so a second counting target can own its own allocator without a second copy of the rationale. It also carries the two assertions that hold the *instrument* rather than the router, once for both counted targets — that a count is the measuring thread's alone, and that a driver which stopped counting reallocations, or fresh allocations, goes red |
| [`alloc_body.rs`](../crates/kynos/tests/alloc_body.rs) | what erasing a body through `UnsyncBoxBody` costs: nothing for an empty body, which erases a zero-sized type, and one allocation for any body that does not. A second `#[global_allocator]` target, for the reason the first one is one; the zero-sized facts behind both numbers are size guards and live in `size.rs` |
| [`alloc_codecs.rs`](../crates/kynos/tests/alloc_codecs.rs) | what each opt-in payload codec adds to an operation that mounts it, against the same service's bodyless and transport floors — and how compression's cost grows with the body it holds. A further `#[global_allocator]` target rather than a second module of `alloc.rs`, because a `#[global_allocator]` is per process and each integration target is one process, installing the same counter `alloc.rs` does by including [`tests/support/counting.rs`](../crates/kynos/tests/support/counting.rs), so one driver decides what both files' numbers mean. It deliberately does not restate `work_on_another_thread_is_not_counted` |
| [`alloc_serve.rs`](../crates/kynos/tests/alloc_serve.rs) | what a request served through `Server::serve_io` over a duplex costs — the second on a kept-alive HTTP/1.1 connection, without a body and with one — held exactly beside the same request's in-process count, so the server path's body erasure, which `alloc_body.rs` cannot reach behind `pub(crate)`, is gated. Another `#[global_allocator]` target, including [`tests/support/counting.rs`](../crates/kynos/tests/support/counting.rs) for its in-process half; its served half is driven by `block_on` on a current-thread runtime, because the counter is per-thread and a connection is never ready on one poll |
| [`conformance_corpus.rs`](../crates/kynos/tests/conformance_corpus.rs) | that the committed corpus is what this build emits, and that it still carries the 3.2 constructs it exists to pin — asserted against the committed *text*, since what a downstream repository reads is the file |
| [`conformance.rs`](../crates/kynos/tests/conformance.rs) | that the responses a suite observed match what the document promises, and that every declared response was exercised, by one client or by several sharing a `Coverage` or clones of one bound to its document, or only by the operations a predicate selects, refusing one that selects none, or by all but the responses an `Exemptions` names by exact key, range or `default`, refusing an exemption that names no declared response, says which, or names one a test exercised, and refusing one written without a reason, twice, or under no response key, that a shared `Coverage` checks every client's responses for conformance in one assertion, with exchanges recorded into it by hand, or through a configured server whose own request-body idle timeout answers a stalled body |
| [`matrix.rs`](../crates/kynos/tests/matrix.rs) | the same two assertions over the operations, a guard, the response shapes and the interceptors that need no target of their own — the only place a wrong *document* fails against responses that actually happened. A static assertion about the document belongs in `description.rs` even when the matrix found it — see [below](#the-sweep-and-the-matrix-assert-one-property-over-two-sets) |
| [`dispatch.rs`](../crates/kynos/tests/dispatch.rs), [`routing.rs`](../crates/kynos/tests/routing.rs), [`panics.rs`](../crates/kynos/tests/panics.rs) | every outcome one request can reach, the routes the router declines, that recovery happens only where it was asked for, that a recovered panic is reported to observers once, whichever scope recovered it, and that an operation's own interceptors are told the `operationId` the router published, recased, as its observers are |
| [`collisions.rs`](../crates/kynos/tests/collisions.rs) | that an interceptor an operation holds and one a scope enclosing it applies, where no type carried both, are refused at build when they add the same response header or answer with the same status, at the operation's location, a group's interceptor scoped away from the operation's method included — through an `Endpoints` filled with `push`, and through a group, whose type leaves out what its operations hold, under an interceptor of the group's applied after the mount or a router's in either order, nested or merged; and that two rate limits are refused only where their spelling or problem type differs |
| [`limits.rs`](../crates/kynos/tests/limits.rs), [`interceptors.rs`](../crates/kynos/tests/interceptors.rs), [`middleware.rs`](../crates/kynos/tests/middleware.rs), [`cors.rs`](../crates/kynos/tests/cors.rs) | each interceptor doing what it declares, setting only what it declared, and declaring it on exactly the operations it covers, read off the wire field for field. `interceptors.rs` also holds each one Kynos ships touching the head alone to leaving an interceptor covering only bodies above it off an operation reading none, in the description and on the wire, and a sweep over `src/` fails when an implementation's `READS_BODY` has no such case or changes. `middleware.rs` also holds that compression leaves alone anything a byte range is calculated against |
| [`guard_first.rs`](../crates/kynos/tests/guard_first.rs) | where a guard runs once a scope calls `guard_first`: between the interceptors applied either side of the call, its own 401 answered before a `BodySize` reads the body, the credential checked once and handed to the handler's argument, absence included, the guard reading no body for an interceptor covering only bodies above it, an operation with no guard left alone, the outermost point winning across a router and a group and surviving a nest, an endpoint's recovery still covering it, and the description unchanged |
| [`description.rs`](../crates/kynos/tests/description.rs) | that scope in the router is scope in the document: which operations an interceptor's declaration reaches; which statuses a response field is declared on, a field the handler never writes and a status two contributors reach included, and the 500 of a panic recovered around the interceptor excluded; that `#[deprecated]` on a handler reaches every place a description says `deprecated`, and its doc comment the operation's `summary` and `description`; that each of the four tag scopes puts its name on the operations it covers and its metadata in the document's `tags`; what a 403 publishes under each scope set; what `deny_unchecked_schemas` reaches below a `$ref`; which version the description claims; what `server` and a nested router's `info` reach; the 400 an interceptor's `Reads` answers with; that a named instantiation a nested router declares names its component across the document; that the HEAD a `GET` describes is that `GET` without content, the same from the attribute as from the builder, and refused beside a declared `head` or from any other method; and that an `OperationIdCase` recases every `operationId` the framework derived and none written by hand, checked for uniqueness once recased; and that a problem the framework writes at two operations, `catch_panics`'s 500 and a derived `ApiError`'s, is one named `components/responses` entry both refer to |
| [`sse.rs`](../crates/kynos/tests/sse.rs) | over a real socket, the `Cache-Control: no-cache` and `X-Accel-Buffering: no` an event stream is sent with, against one whose header group replaces the first; what it sends while nothing else happens: the configured keep-alive comment, none where none was configured, and a departing client both releasing the handler's stream and being reported to observers once, against a client that read a finished stream to its end; and a stream ended on shutdown closing after its last event once the drain begins, against one that holds the drain to its timeout |
| [`rate_limit.rs`](../crates/kynos/tests/rate_limit.rs) | the shipped limiter over a store: one quota and several, burst, keying, exemption, and both failure policies — and, since an application may replace the algorithm outright, that a `RateLimitPolicy` Kynos does not ship reaches the wire with its own `Retry-After`; and two limiters on one route, each response carrying the refusing limiter's fields or the tightest allowance, a handler's refusal included, declared once, with a client limit ahead of the guard counting what the guard refuses — behaviour that is a property of a *sequence* of requests rather than of any one |
| [`client.rs`](../crates/kynos/tests/client.rs) | the `TestClient`'s own surface rather than the harness's: every method the router accepts, typed or named as text, a query string, a cookie jar, a peer address, a peer and header fields set once on the client that reach every request until a request's own peer or `Cookie` jar replaces them, a trusted-proxy policy trusting loopback reading the forwarding field a `new` client relays and resolving 127.0.0.1 without one, the three body setters, a multipart body assembled part by part or written from the type its handler reads, each read back by `MultipartForm` (behind `multipart`), a streamed body and a declared length that ends or fails it, a `stalled_body` answered 408 at once in process and at the server's own limit through one, a body stalled after its first octets held in process to a server's default idle timeout, to the one the client was given, or to none, so an operation's longer deadline answers only where a server's would, and timed on a paused clock to its deadline or to a refusal from the head, a response naming the request it answers and a failed assertion opening with it, a request sent through a server carrying its fields, body and peer, the same loopback peer by default whether sent directly or through a server, a short body there breaking the message off, and a server `serve_io` refuses refused when the client is built, a request sent over a spawned server's real socket carrying its fields and body from that socket's own loopback address and conforming to the description `Running` lends, and one sent once that server shut down refused, a head stalled short of its blank line closed silently at the header-read timeout through a server, on the paused clock, and over a socket, a head past the server's buffer answered 431 and reset, and a stalled head refused once its server shut down, on a client with no connection, or with a body set, and the three assertions a suite would otherwise hand-roll — a 206 checked as a `Content-Range` *and* a body that fills it, a finite event stream read as its events, and a problem the framework renders asserted whole and its `errors` extension read as `PointerError`s; and the body refusals an operation declares, sent from one template carrying its fields and answered as declared problems, the 413 past an operation's own limit above the default, in process, through a server and over a socket, a named 422 body, and a template missing a field or an operation reading no body failing. Which requests are planned off the description is `src/test/tests.rs`'s |
| [`test_util_streaming.rs`](../crates/kynos/tests/test_util_streaming.rs) | `TestRequest::send_streaming` over both transports, against an event stream that ends only when the test says: an event read before the stream ends, the same client answering another request while it is open, the end read as `None`, a dropped stream releasing the operation's stream, which it had not while held, a stream dropped unread counted by the client and a shared `Coverage` from its head, and `finish` returning the whole body, events already read included. How a body split anywhere into frames reads, and when it is filed for conformance, in the client's record and a shared `Coverage`, are `src/test/tests.rs`'s |
| [`cookies.rs`](../crates/kynos/tests/cookies.rs) | `SetCookies` wired through the router: that two `Set-Cookie` fields reach the wire as two, that a cookie may depend on the request that asked for it, and that one that cannot be a field answers 500 with none of the others; and a handler's own `SetCookieHeaders`, built from the cookie it minted, reaching the wire with no interceptor |
| [`problem_policy.rs`](../crates/kynos/tests/problem_policy.rs) | that the type, title and members the policy `Router::problems` installs reach every refusal an operation declares, each validated by `assert_conformance` against the schema that narrows its `type` and requires the members, the members read from the request they answer, reach the router's own 404 and 405 with its `Allow` kept, are declared nowhere and sent nowhere unless installed, and are refused when they shadow a member a problem already sends or are set on a nested router — the one property neither the wire nor the description shows alone. Behind `macros`, `json`, `test-util` and `openapi31` |
| [`localization.rs`](../crates/kynos/tests/localization.rs) | that a negotiated language reaches the wire and that `Vary` accumulates rather than replaces when a second interceptor also varies — the two properties neither end can see. Two `Accept-Language` field lines are read as one list, which no test of the parser can reach because only a request carries two; and a localized response paired with `Compression` carries both `accept-encoding` and `accept-language`, where either interceptor alone would see only its own contribution |
| [`unchecked.rs`](../crates/kynos/tests/unchecked.rs) | that the escape hatches serve, that the router's own machinery still covers them, and what the waiver leaves on the document — and, over a real socket, that an `upgrade_unchecked` handler's connection carries the new protocol after its 101 |
| [`assets.rs`](../crates/kynos/tests/assets.rs) | both asset modes, and the stored-coding surface — that two representations get two strong tags, that a resume across them is refused, that a 304 answers per representation, and that `Vary` is sent only by the files that negotiate: what an embedded set describes, what a served directory records instead, that traversal is refused end to end, and the whole range surface a file answers with — the 206 carrying exactly the octets its `Content-Range` names, the 416 stating the complete length, an unusable field ignored, and `If-Range` and `If-None-Match` deciding which of the two a client gets — and, before either, a failed `If-Match` answered 412 under the strong comparison, which a served directory's weak tag never passes except as `*` |
| [`docs.rs`](../crates/kynos/tests/docs.rs) | that a mounted reference is two described operations and not a waiver: what the two routes register, that the description served is byte-for-byte the one `openapi` emits, and that a nested mount moves both routes *and* the pointer the page carries — the one property that cannot hold unless both halves are rendered after the prefix is known. Which of the two titles the page carries is here for the same reason: it is resolved against the finished document, so no test of `page::render` has one to default to. So is a clone of a built service: one build serving its reference in process through the clone and over a socket through the original, and `into_tower_unchecked` refused while a clone shares the reference and allowed once it is alone, against a router with no reference whose clones each keep their own document. The same refusal of mutual TLS is `src/server/tests.rs`'s |
| [`if_match.rs`](../crates/kynos/tests/if_match.rs) | `If-Match` evaluated by a handler through `Headers<IfMatch>`: the current tag, `*` or no condition letting the write through, another tag or a weak one answered with `PreconditionFailed`'s 412 problem, a handler comparing the listed tags itself accepting the weak one, `*` refused where no representation exists, the field and the 412 declared on exactly the operations reading and refusing with them, and an `ApiError` holding the 412 transparently answering and declaring it under its own type. How each line and tag is read and compared is `http/if_match/tests.rs`'s |
| [`ranged.rs`](../crates/kynos/tests/ranged.rs) | ranged delivery over a `ByteSource` that is not a filesystem: every status sections 13 and 14 allow, that a failed `If-Match` or `If-Unmodified-Since` is a 412 before any other condition or the range is read, that a matching condition beats a range, that a tag outranks a date, that HEAD carries every field and no content, and that a source answering past its span is cut to exactly the octets the `Content-Range` and `Content-Length` it already sent name |
| [`determinism.rs`](../crates/kynos/tests/determinism.rs) | that one API emits one description whatever process emits it, by re-executing the test binary three times and byte-comparing — and that a component is registered after everything it refers to |
| [`cache.rs`](../crates/kynos/tests/cache.rs) | properties of a *sequence* of requests, one clause per section: that a hit is served, replaying every field it stored, while a response stating no lifetime is not, a stale one is stored and not served, and an unsafe method is neither; that a 204 carrying a matched validator stays a 204 over a hit; that a write invalidates its own host's stored copy while a failed one and a `QUERY` leave it; that a stored response answers only its host, namespace, query and selecting fields, and a request saying `no-cache` is answered by the handler; that an unreadable, repeated or past lifetime is stale under a default, while an `Expires` alone or a quoted `max-age` is reused; that a guarded operation's response — keyed by a header other than `Authorization`, under a router- or an endpoint-scoped cache, or anonymous beside a credential the operation also honours — is neither stored nor served to another caller; that `Age` is declared and not described, and a derived tag is described and stable across a hit; that a response it declines to store is forwarded unchanged, a body failing part-way is handed on failing and not stored, and a `BodyTimeout` beneath it bounds the buffered read; that a `Conditional` over a `Cache` answers a hit with no body; that `SecurityHeaders` outside a `Conditional` and a `Cache` leaves the cache storing while the miss, the hit and the 304 all say `no-store`, and inside one leaves it nothing to store; and that a cache outside `Cors` keeps one entry per origin, while a CORS response varying on nothing is never stored |
| [`connection_adversarial.rs`](../crates/kynos/tests/connection_adversarial.rs) | that a hostile client holds no server resource by doing nothing, over a real socket and the public server surface: a listener run out of file descriptors under a lowered `RLIMIT_NOFILE` keeps its queued connection and serves it once they are freed (on macOS, where the kernel drops a connection it cannot accept, it survives to serve the next one), and a client that never starts its TLS handshake is let go at the handshake timeout. The cases that reach server internals are `src/server/tests.rs`'s |
| [`serve_io.rs`](../crates/kynos/tests/serve_io.rs) | that `Server::serve_io` serves one connection over an in-memory duplex as a listener's would: an HTTP/1.1 request and a prior-knowledge HTTP/2 request each answered, with the handler seeing the peer and local address of the `Connection` it was handed and a connection that is not in-process, and the connection ending cleanly once the client closes; that over a real Unix socket pair, on Unix, the handler sees an unnamed Unix peer and `ConnectInfo` answers its declared 500; that a `Connection` recorded through `from_tls_peer` reaches the handler with its SNI name, ALPN protocol and peer certificates, and that its ALPN pins the protocol against first bytes that would sniff the other one; that a client sending bytes that are not HTTP resolves the connection future with an error; and that a configuration `prepare` refuses, or TLS, is refused before the stream is read |
| [`compile/panic_recovery.rs`](../crates/kynos/tests/compile/panic_recovery.rs) | `catch_panics` refuses to compile under `panic = "abort"` |
| [`readme_quickstart.rs`](../crates/kynos/tests/readme_quickstart.rs) | that the README's Quickstart compiles in a package outside the workspace whose dependencies are exactly what its Install block adds, checked offline against the workspace's lockfile — a doctest or an example sees every dev-dependency, so neither can notice a crate Install omits — and that the crate README installs the same |
| [`metaschema.rs`](../crates/kynos/tests/metaschema.rs) | that an emitted document validates against the OAI's own published meta-schema, read from `references/` — the one assertion this repository does not write itself |
| [`ledger.rs`](../crates/kynos/tests/ledger.rs) | the derives and route attributes `kynos-macros` declares, counted against the sets `derives.rs` and `pipeline.rs` witness; and each attribute the `Schema` derive's rustdoc lists as refused, named against its `ui/macros/` snapshot; and the `ApiError` derive's slug rule, compiled from its file, against the `const` port `problem_type!` checks its slug by; and the `HeaderParams` derive's fixed-value rule, compiled from its file, against the `const` port a `value` naming a constant is checked by |
| [`src/server/tests.rs`](../crates/kynos/src/server/tests.rs) | the runtime-I/O row's allocation: a real socket, over accept, shutdown, drain and TLS. It is a sibling `tests.rs` rather than an integration target because it reaches internals no public path exposes |

`metaschema.rs` and `ledger.rs` are the two targets `crates/kynos/Cargo.toml`
excludes from the published archive. Both read something above the package root
— the OAI's vendored schemas, and the macro crate's own source — and
`cargo package` carries a package directory and nothing beside it, so an archive
holding either would hold a test that could only fail. Each is a property of the
workspace, and stays where the workspace is; `containment:check` fails a build
where any *published* file reaches out the same way.

`crates/kynos-openapi/tests/` holds five more: `properties.rs` and
`templates.rs` for the document and path-template properties, `wire.rs` for the
per-type wire shapes, its own `size.rs`, and its own
[`alloc.rs`](../crates/kynos-openapi/tests/alloc.rs) — what one `to_json` and
one `emit` allocate at 10, 100 and 1000 operations, that each decade's growth
factor is below the quadratic one in allocations and in output bytes alike, and
that a repeated emission costs what the first one did. Why it is a target of
its own, and one per counting crate, is
[`performance.md`](performance.md#the-taxonomy)'s. `support/` beside them is not a target — it is the generator module the
property files share, included by `#[path]` for the same reason.

`crates/kynos-profile/` is a fourth member and holds no integration target:
its benchmark runs only under gungraun and Valgrind, so nextest's default filter
leaves it out, and its sibling `tests.rs` holds the one thing that can go wrong
without either — a scenario answered with a status other than the one its
count is meant to be of, a payload no longer the size `kynos-bench` names, or a
compression row answered in a coding other than the one it asked for.
The count itself is [`performance.md`](performance.md#the-taxonomy)'s.

`crates/kynos/tests/support/` is the same idiom: the fixture app the runtime
targets drive, one request builder over the public `Service::call`, the
driver `panics.rs` and `unchecked.rs` share for a request that may unwind, and
`counting.rs`, whose `#[global_allocator]` line a target installs
process-wide by including it — so that module belongs only to a target that
wants the counter, and carries its own request builder for the same reason. Over
`Service::call` rather than [`TestClient`](../crates/kynos/src/test/mod.rs),
because `test-util` is not a default feature — a target reaching for the client
compiles to nothing under `mise run test:baseline`, and that task is only a
baseline while the feature stays off. `conformance.rs` deliberately keeps its
own fixture: it is described in two places as the runnable form of
`examples/testing.rs`, and a reader checks that correspondence by eye.

`panic_recovery.rs` is a `harness = false` test target rather than an ordinary
one, because [`mise run panic:check`](../mise.toml) asserts that *building* it
fails and greps the compiler's message. A passing build is the failure
condition.

The UI suite does not run under coverage instrumentation, for the reason
[`mise run ui:check`](../mise.toml) gives. The exclusion belongs on the coverage
command rather than on the nextest profile, because a profile-wide filter would
remove the suite from every job that sets `NEXTEST_PROFILE`.

That child `cargo` is not free of this repository's configuration, which is the
half a snapshot's author has no reason to expect. `trybuild` generates a
standalone workspace under `target/tests/trybuild/` and its manifest carries no
`[profile]` section, so a profile written in the root `Cargo.toml` never reaches
the fixtures — but cargo discovers *configuration* by walking up from the
working directory, and that generated project sits inside this repository, so
[`.cargo/config.toml`](../.cargo/config.toml) does reach it. The fixtures build
at the dev profile declared there rather than at cargo's default, which is why
`target/tests` is 2.3 GiB and not 11. Debug information is not what a snapshot
records, so nothing about the suite's output turns on it; a change to that file
that did reach the output would show up as every snapshot moving at once.

Both coverage tasks carry it.

## The allocation

The taxonomy says what each kind of test proves. This says which kind a module
owes — and, in the last column, which kinds it does not.

That last column is the one that keeps a suite affordable. Without it,
"test thoroughly" reads as "test every way you can think of": the same property
gets asserted three times in three styles, and a module nobody happened to think
about gets nothing. Both failures are invisible in a coverage number.

Five kinds of code account for the workspace.

| Kind | Recognised by | Owes | Does not owe |
| --- | --- | --- | --- |
| Value type | a `Serialize`/`Deserialize` derive, and no logic beyond builders and accessors | the crate's round-trip and determinism properties, reached through a shared generator; and one exact-JSON case fixing its wire shape | per-field tests, accessor tests, a hand-written round-trip |
| Closed enumeration | an enum or `const` table mirroring a fixed list in the specification | one table test whose closure fails when a variant is added | cases covering some of the variants |
| Parser | an open input space — a `&str`, arbitrary JSON, a whole document | a property against an independently constructed oracle; and one case per error variant, counted against the source; where it is hand-written and reads a request, a `fuzz/` target | round-tripping alone |
| Type-level surface | a trait, a bound, an arity impl, a derive, or a rule that something must not compile | a doctest for the rule, a `.stderr` snapshot for its wording, a witness fn for the bound | running it |
| Runtime I/O | a socket, a timer, a task or a signal | an integration test over a real socket | a mock of the runtime |

A value type owes two things because neither implies the other. A round-trip
proves that `parse ∘ emit` is the identity, and a misspelled field name satisfies
that perfectly: nothing in the model sets `deny_unknown_fields`, so `descripton`
is absorbed by the flattened `Extensions`, written back unchanged, and compares
equal — while the real `description` stays `None` from end to end. The round-trip
proves nothing was lost. The exact-JSON case is what holds the shape to the
specification.

A closed enumeration is checked across the whole set because a sample of it
reads as the whole set and is not. `the_style_location_table_is_closed` asserted
five of forty style/location pairs, and `explode_defaults_to_true_for_the_two_styles_that_pair_names_with_values`
asserted two of eight — and the six it skipped included `cookie`, which 3.2
gives the same `explode` default as `form` and which the model answered `false`
for. The name claimed closedness; the body sampled.

*Independently constructed* is the whole of the parser rule. An oracle derived
from the parser under test agrees with it by construction, including wherever
both are wrong. `TemplateCase` in
[`tests/support/`](../crates/kynos-openapi/tests/support/mod.rs) is the shape to
copy: it carries the normalized form and the variable list that `build_template`
recorded while assembling the string, so the property compares the parser against
something that never consulted it.

A *property* is not the only shape that rule takes. Where the input space is
finite and small, enumerating it is the stronger statement, because a sweep is
total where a draw from the same space is a sample of it.
`wildcards_cover_their_class_and_nothing_else` sweeps all of `100..=599` against
a transcribed table, and
`every_arrangement_of_blank_lines_splits_without_losing_a_word` in
[`route/tests.rs`](../crates/kynos-macros/src/route/tests.rs) sweeps all
thirty-two arrangements of five lines. Read the Parser row as asking for an
independent oracle rather than for `proptest` specifically: a generator over a
space small enough to close is the weaker of the two.

An attribute grammar is not a parser in this sense. `RouteArgs::parse` reads
four keys and `wire_name` resolves three sources in precedence order: the input
space is the key set rather than the token stream, and generating over it
re-derives the match arms it was meant to check. Such a grammar owes what a
closed enumeration owes — one case per diagnostic, counted against the source —
with the wording left to a `.stderr` snapshot, where a reader sees it rendered.

### A rule that is not a code kind

**Conformance has an outward-facing half, and Kynos owns it.** The harness
checks a running service against its own description and exports nothing, which
answers "does this service keep its promises" and not "are the promises the ones
a client generator was built against". Neither repository can check the second
from its own side, so the checkable thing between them is a committed corpus:
[`tests/fixtures/conformance/`](../crates/kynos/tests/fixtures/conformance/),
regenerated with `mise run fixtures:generate` and compared on every run.

Ownership was worth settling rather than assuming. Kynos emits the contract and
a generator consumes it, so the fixtures belong on the emitting side: they are
the contract written down, and only the side that writes it can say when it
changed. The
corpus carries the constructs a 3.2 generator is forked to understand and a 3.1
one cannot express: `itemSchema`, `contentMediaType`, `contentSchema` and the
SSE envelope.

It is only sound because emission is byte-stable. Without
[`determinism.rs`](../crates/kynos/tests/determinism.rs), "the committed file
equals a freshly generated one" would be a statement about the order two
`HashMap`s happened to iterate in.

**Conformance is a system obligation, not a module one.** No allocation above
substitutes for it, which is why it has a row of its own. The parsing half still
has a corpus waiting: the three active references carry several hundred official
example documents in fenced blocks — 66 JSON and 83 YAML in `3.1.2.md` alone —
and extracting them is the intended source for
[`nfr.md`](nfr.md#document-model)'s *emitted documents validate against both 3.1
and 3.2 validators*. Most fences hold a single object rather than a whole
document, so the extractor is a piece of work in its own right.

### Where the macro crate's tests live

`kynos-macros` cannot depend on `kynos`, so anything needing the facade — a
derive's *expansion* compiling, a diagnostic's wording — lives in
`crates/kynos/tests/`. What stays in the macro crate is what can be checked
without it: the attribute grammars, the shape checks the derives share, and
both the signature and the documentation the typed-URI emitter writes.

Its diagnostics are held twice on purpose, and the halves do different jobs.
Each module's ledger asserts *which* rule fired, counted against the
`syn::Error::new` sites (and emitted `compile_error!` guards) of the files it
names; a row reaching a refusal the grammars share in `derive/attribute.rs`
stays in its grammar's ledger and is counted once, at that site. A sweep in
`src/tests.rs`
fails a file raising one that no ledger names, so a rule added without a case
fails the build;
`tests/ui/macros/` asserts what that rule *says*. Neither substitutes for the
other: a count cannot read a message, and a snapshot suite cannot notice a rule
nobody wrote a case for. `every_ledgered_diagnostic_has_a_snapshot` in
[`tests/ui.rs`](../crates/kynos/tests/ui.rs) joins them: each ledger row's
fragment must appear in some snapshot, save a row built only with a feature off
and the few it lists as out of a case's reach.

Nothing here renders the documentation that emitter writes, and nothing here
can: rendering it needs the facade, and this crate cannot depend on it.
Nothing in `crates/kynos` renders it either, but that is a fact about the tree
rather than a property of it — route attributes appear in `crates/kynos/src`
only inside doctest fences, rustdoc does not extract doctests from doctests,
and `examples/` and `tests/` are never doctested, so `test`, `test:doc` and
`docs:check` today pass whether or not a macro's emitted rustdoc is
well-formed. One route attribute on a documented public item would change
that.

Until one exists, the sweep in `route/tests.rs` stands in for the render by
asserting the property CommonMark's indented-code-block rule makes
load-bearing: no emitted line's leading whitespace reaches four columns,
counting a tab to the next stop as CommonMark does. It is a string check
rather than a render, so every other way to break emitted documentation — an
unannotated fenced block, a broken intra-doc link, a `#` colliding with a
heading — remains unobserved, and it covers the typed-URI emitter alone.

### Cross-cutting

Three obligations hold whatever the kind.

**Every test target compiles and runs at baseline, not only under
`--all-features`.** [`mise run test`](../mise.toml) passes `--all-features` and
`features:check` passes `--no-dev-deps`, so
[`mise run test:baseline`](../mise.toml) is the only task that builds a test
target with optional features off: it builds each crate's default set, in which
`openapi32` and every flag outside the defaults are off — so against every
`openapi32` `#[cfg]` site in `kynos-openapi/src`. A feature gate no test build
exercises is a gate whose off-state is unknown, and a suite that merely happens
to pass at baseline holds by luck rather than by check.

That leaves two shapes a test target is built at — every feature on, and the
default set — and a target gated on one optional feature apiece is at neither.
[`alloc_codecs.rs`](../crates/kynos/tests/alloc_codecs.rs) is that target: five
modules, one codec each, over a shared harness gated on their disjunction, and
[`cost/codec.rs`](../crates/kynos/cost/codec.rs), the fixture
[`performance.md`](performance.md#the-taxonomy)'s codec sweep weighs, is
measured at the same sets. [`mise run lint:codecs`](../mise.toml) lints the six
`openapi31 + macros + F` sets. No other task builds them: `features:targets`
lints every target with warnings denied at `openapi31` plus one flag at a time, so `macros` and a codec never meet, and every other
test build is the default set or every feature. What a gate gets wrong there is
a dead item or an unused import — a compile-time finding, hence Clippy rather
than a test run.

A fourth shape is a *dependency's* feature forced on: one no manifest in the
workspace asks for, and that Cargo unifies in anyway from whatever graph a
downstream program builds. [`mise run test:arbitrary-precision`](../mise.toml)
runs `kynos-openapi`'s suite with `serde_json/arbitrary_precision` on, under
which every `serde_json::Number` serializes as a one-field struct. It excludes
by exact name the two oracles holding `to_yaml` to `serde_norway`, which
differ by design under the switch, and forces the feature per invocation: a
dev-dependency would unify it into every `--all-targets` build and leave the
default number path untested. [`mise run test:preserve-order`](../mise.toml)
does the same for `serde_json/preserve_order`, under which a `serde_json::Value`
keeps insertion order rather than sorting: only there does
`to_canonical_json`'s own sort decide its output, so only there can its
exact-bytes test fail. It also runs `kynos`'s `router::hoist` tests, whose
key-order cases share responses by the same sort and likewise only fail
there.

**A gap [`nfr.md`](nfr.md) documents is characterized.** Excluding a known-lossy
shape from a generator keeps the property honest, but on its own it leaves the
behaviour unrecorded: closing the gap turns nothing red, and widening it turns
nothing red either. Each exclusion pairs with a test asserting what happens
today, named so it reads as a record rather than an endorsement, and each side
points at the other.

**Exhaustiveness is asserted, not intended.** Wherever a closed set has one case
apiece, a test counts the set against the cases and fails when the two part
company. `every_rejected_schema_type_has_a_case` in
[`tests/ui.rs`](../crates/kynos/tests/ui.rs) was the first; the model's wire
shapes and `SpecError`'s variants are counted the same way. A reviewer cannot
see the case that was not written.

**Name the set where the set has names.** Counting is the weaker form of the
same check, and `every_interceptor_kynos_ships_is_accounted_for` in
[`tests/interceptors.rs`](../crates/kynos/tests/interceptors.rs) is where the
difference showed. A count reports that two numbers differ; a set of type names
reports *which* interceptor nothing accounts for. It also stops two branches
each adding one from colliding, since an alphabetical insertion puts them on
different lines where a shared count puts them on the same one. The same file
now names the `ShortCircuit` set the same way, after eight of its ten members
were found describing a response with no content while sending a problem
document. Eight hand-written cases would have been eight places for a ninth
implementation to be missing from, which is why the set is asserted and the
sweep derives what it must drive from it.

The declared side of each of the three is read off disk, walked rather than
transcribed, over the whole of `crates/kynos/src`, since implementations live
outside `src/middleware/`: `Infallible` implements `ShortCircuit` in
`src/response/mod.rs`, and the `guard_first` guard implements `Interceptor` in
`src/router/endpoint/mod.rs`. A transcribed list would be a third place the set
is written down, and an implementation in a file it omits would be counted by
nothing while both counters kept passing. Walking the directory removes the list rather than
maintaining it, and lets the check hold at baseline features too, since source
text exists on disk whether or not the feature that compiles it is on.

The interceptor set goes one step further on the witnessed side: it is named by
the cases themselves rather than a list beside them. Each interceptor is held to
its `READS_BODY` by a case that mounts it, or, where no exchange can tell the
value, by one asserting why it is moot, so the sweep pairs every
implementation with the value it declares and fails when either an
implementation or a value has no case.

### The sweep and the matrix assert one property over two sets

`every_short_circuit_declares_the_content_it_sends` and the conformance matrix
both hold a description to the exchange it describes, and both are kept,
because neither set contains the other.

The sweep drives a value of every short circuit this build compiled and can
construct — nine of the ten with every feature on, six at the default set — and
compares what `into_response` wrote against what `Responses` declared, with no
document, no client and no route in between. `Infallible` has no value to hand
it, and `NotAcceptable`, `Undecodable` and `NotModified` are not compiled
without `compression` and `cache`; all ten are held by name in
`every_short_circuit_kynos_ships_is_accounted_for`, which asserts the set rather
than the agreement, so an implementation added without a case fails there
whatever the build compiled. The sweep reaches the 406 in
`compression` and the 400, 413 and 415 in `decompression`, none of which any
fixture app in the suite provokes. The matrix is the other direction: it holds
whatever actually happened on a live exchange, which includes an application's
own short circuit and a handler — code the sweep cannot enumerate, because its
set is what Kynos ships. The overlap has a measured direction: of the eight
implementations that were declaring nothing while sending a problem document,
the matrix reached five and the sweep reached all eight.

That is also why the sweep stays in `interceptors.rs` rather than moving to
`description.rs` under the rule in the table above. That rule routes static
assertions about a *document* — which statuses and fields an operation
declares. The sweep asserts nothing about a document: it reads two associated
items off one value, and it derives what it drives from the `ShortCircuit` set
asserted a few lines above it in the same file.

## The off-path proof

[`performance.md`](performance.md#the-allocation) grades the document model, the
emitters, the validators and `describe` as *off-path elements*, and an off-path
element owes "a proof it is unreachable from the request path" rather than a
measurement. Zero is not something a counter reports convincingly: a replay that
never exercised the feature counts nothing either, and reads the same.

The proof is stated negatively, because a request path is not a set of files.
Walking `crate::` mentions out of `router/dispatch.rs` does not enumerate one:
`Describe` and `Schema` implementations sit in the same files as the
`FromRequest` and `IntoResponse` implementations beside them, so a file-level
closure either drags in the builder — and fails on `describe` itself — or stops
short and passes vacuously. What is enumerated instead is the off-path side:
each element, the identifier that names it, and the sites allowed to name it.
Every other file is on the request path by default, so a new site is a failing
build until someone adds it to a row and says why a request cannot reach it.

Two things are graded off-path and each gets rows here. The first four rows are
*elements*: the document model, the registry that mints its schemas, the
validators, and the JSON Schema interpreter.
[`performance.md`](performance.md#the-allocation) names four in its shape table
and this is not that list. Three of its four are here — the document model, the
validators and, held by the `yaml` row's emitter site further down rather than
by one of these four, the emitters. The fourth, `describe`, is the one shape no
row holds and cannot be: it is the site allowed by each of the rows whose
element it builds, so a row naming it would be circular. What puts it off the
path is that `Router::build` has returned before a service exists. Going the
other way, the registry is in no shape-table row — it is here because it is what
mints a schema, and the mint site is the stronger claim — and neither is the
JSON Schema interpreter, whose row is the one the README's claim is about and
allows `test/conformance.rs` alone: `describe` does not build it, and nothing on
either side of that row names the other.

The ten rows after those are the *flags*
[`performance.md`](performance.md#the-feature-grading) grades `Off-path proof`,
which owe the same argument one at a time. A flag is a weaker thing to hold than
an element — it names no type — so what a row holds is where the flag is
*written*: the crate its gated code calls, and the `#[cfg(feature = "…")]` that
compiles it. That is enough for the claim being made, and the ten fall into four
kinds. Six compile the code the proof has to keep a request away from: `uuid1`
and the four `time`/`decimal` backends contribute `Schema`
implementations, which need the `&mut Registry` only `describe` mints, and
`yaml` contributes an emitter method on a document a request never holds.
`test-util` compiles the conformance harness behind one gate on `pub mod test`,
whose interpreter is the `jsonschema` row above. `time` and `decimal` compile
nothing on their own — each is a `compile_error!` without a backend, which
[`features:check`](../mise.toml) probes — so their rows hold the two files that
say so, and their real cost is their backends' rows. `openapi31` compiles
nothing conditionally at all, which its row states. In every case a gate written
outside the sites its row allows is the first sight of that stopping being true,
and it fails the build.

`macros` is the eleventh flag performance.md could have graded here and does
not: it is graded a full battery, because a derive is a type-level surface that
owes a codegen delta, which an off-path proof does not include.

Which flags belong here is not this document's to decide, and is not
transcribed. `containment.py` reads the `Off-path proof` row of performance.md's
grading table and requires every flag in it to appear in an *Element* cell of
the table below, so regrading a flag into that column is a failing build until
its row exists. That closes the one drift the grading table cannot see on its
own: a full battery either runs or does not and an aggregate owes nothing, but a
proof is an argument, and an argument that was graded and never written reads
exactly like one that was written and holds. The check is forward only — a row
for a flag graded elsewhere is not an error, since an element may be worth
holding under any grade.

**Fifteen rows, and the count is the check.** A row deleted or truncated
away would otherwise leave the gate reporting that every rule holds while the
element it named went unchecked, which is the one failure a gate must not
have. The count is stated here for the reason `architecture.md` states its
allowance count: a table nothing sizes is a table a blank line can silently
halve.

| Element | Named by | Named only in | Why a request cannot reach it |
| --- | --- | --- | --- |
| the emitted document | `Document` | `router/describe.rs`, `router/docs/render.rs`, `router/install.rs`, `router/map.rs`, `router/mod.rs`, `router/referred.rs`, `router/sealed.rs`, `router/service.rs`, `server/describe.rs`, `server/tls/document.rs`, `test/conformance.rs`, `test/document.rs`, `test/mod.rs`, `test/rejections.rs`, `unchecked/describe.rs` | every site builds it, annotates it, hands it back to the application, or takes it from a test to assert against; `router/map.rs` runs the application's `map_openapi` edits on it inside `describe`, and `router/referred.rs` then files on it each interceptor header an operation placed on a `$ref`. `docs::render::render` serializes it while the router is built, and `Published::publish` again after each `openapi_mut` edit, so the endpoint serving a description holds finished bytes rather than a `Document`. `router/build.rs` builds the per-request closure where the document is in scope and moves only the dispatch table into it, and is not a site: it never names the type, only moving the value `describe` returned into `Service`. One site also serves a request, so for it the reason is an argument the rule does not check: `router/service.rs`'s `Service` owns the document, hands it to the application only through `Service::openapi`, and edits it only through `openapi_mut` -- at bind and at the tower conversion, both of which take the service by value, so no request is in flight |
| the schema registry | `owned Registry` | `router/describe.rs`, `schema/registry.rs` | the one registry a build mints is consumed by `describe`, which has finished before a service exists to accept a request. `schema/registry.rs` defines the type and its two constructors, `new` and the derived `Default`, and holds no registry of its own |
| the document validators | `Validator` | `router/describe.rs` | a description is validated where it is built. The build either fails or drops the validator, and nothing on the request path holds one to run |
| the JSON Schema interpreter | `jsonschema` | `test/conformance.rs` | it is behind `test-util` and exists to check an observed response against the description. The request parser is the other projection of the same declaration and interprets no schema |
| the `openapi31` feature | `not(feature = "openapi31")` | `lib.rs`, `crates/kynos-openapi/src/lib.rs` | nothing is conditional on it. Both sites are the `#[cfg(not(feature = "openapi31"))] compile_error!` that refuses a build without it, and the 3.1 object model it names is compiled unconditionally. What that model does is held by the document, registry and validator rows above, and a request reaches none of the three |
| the `yaml` feature | `serde_norway`, `YamlError`, `feature = "yaml"` | `crates/kynos-openapi/src/emit/{mod,yaml}.rs`, `error/mod.rs` | `Document::to_yaml` is a method on the emitted document, reached only through `Service::openapi` after the build has finished. `Error::Yaml` carries the `YamlError` that emitter produced, and no framework site makes one otherwise |
| the `test-util` feature | `feature = "test-util"` | `lib.rs`, `http/media.rs`, `server/connection.rs`, `server/mod.rs`, `server/request_body.rs` | one gate, on `pub mod test`. What it compiles is the conformance harness, whose interpreter is the `jsonschema` row above. The second gate, on a crate-visible module of `server/connection.rs`, compiles the client half of `TestClient::through_server` and `TestClient::connect`, and, with `http1`, the half of `TestRequest::send_stalled_head` that writes its head and reads the close, there because hyper and the runtime are named nowhere else; only those constructors' clients call it, so no served request does. The third, on one function of `server/request_body.rs`, compiles the paused-clock half of `TestRequest::send_timed`, there for the same reason; only that method calls it. The fourth, with `tls`, on one field of `server/mod.rs`'s `Running`, keeps whether its listeners speak TLS, which only `TestClient::connect` reads to refuse them; a served request never reads the handle. The fifth, on `http/media.rs`'s `is_json`, compiles the JSON media type test `TestClient::assert_body_rejections` chooses its 400 and 422 bodies by where neither `json` nor `openapi32` does; without them no served request calls it |
| the `uuid1` feature | `uuid1`, `feature = "uuid1"` | `schema/impls/{mod,identifier}.rs` | its whole contribution is `impl Schema for Uuid`, whose `Schema::schema` takes the `&mut Registry` that only `describe` mints, and `impl ParamValue for Uuid`, a marker with no items |
| the `time` feature | `feature = "time"` | `lib.rs`, `schema/impls/mod.rs` | it carries no types: enabled without a backend it is a `compile_error!`, which `features:check` probes. The two sites are the gate that says so and the module it would open; the cost is its backends' rows |
| the `time-chrono04` feature | `chrono04`, `feature = "time-chrono04"` | `lib.rs`, `__private/temporal.rs`, `schema/impls/temporal/{mod,chrono}.rs` | `Schema` implementations for the crate's date and time types, behind the `&mut Registry` only `describe` mints, and `ParamValue` for two of them, a marker with no items. `__private/temporal.rs` gates only a `#[deprecated]` attribute on a unit constant, which expansions name to warn at compile time |
| the `time-jiff02` feature | `jiff02`, `feature = "time-jiff02"` | `lib.rs`, `schema/impls/temporal/{mod,jiff}.rs` | the same, for the other backend: `Schema` implementations reachable only through a registry a build has already consumed, and `ParamValue`, a marker with no items |
| the `time-jiff1` feature | `jiff1`, `feature = "time-jiff1"` | `lib.rs`, `schema/impls/temporal/{mod,jiff}.rs` | as `time-jiff02`, through the same macro body for jiff 1's types |
| the `decimal` feature | `feature = "decimal"` | `lib.rs`, `schema/impls/mod.rs` | as `time`: no types of its own, a `compile_error!` without a backend, and the two sites are the gate and the module it opens |
| the `decimal-rust1` feature | `rust_decimal1`, `feature = "decimal-rust1"` | `lib.rs`, `schema/impls/decimal/{mod,rust_decimal}.rs` | `Schema` implementations for the crate's decimal type, behind the `&mut Registry` only `describe` mints, and `ParamValue`, a marker with no items |
| the `decimal-big04` feature | `bigdecimal04`, `feature = "decimal-big04"` | `lib.rs`, `schema/impls/decimal/{mod,bigdecimal}.rs` | `Schema` implementations for the crate's decimal type, behind the `&mut Registry` only `describe` mints |

How [`containment.py`](../scripts/containment.py) reads a row is documented on
its `token`, `Gate`, `allowed_sites` and `scanned`; what a row's writer needs is
this:

- A site is relative to `crates/kynos/src/` unless it starts at `crates/`. A row
  is scanned over that home tree plus each sibling crate one of its own sites
  names, so a row reaching into another crate says where, and a site naming a
  crate that does not exist fails the row.
- A *Named by* cell is a comma-separated list of backticked spellings: an
  identifier or path, brace-expanding like the sites; `owned T`, the type `T`
  wherever it is named other than behind `&` or `&mut` or in a `use`; or a
  `feature = "…"` gate, read as the `cfg` predicate around it — `cfg!`,
  `std::cfg!` and `core::cfg!` included, since each compiles in every build and
  branches at run time.
- A gate written `not(feature = "…")` holds only what the flag compiles by being
  off, which is the `openapi31` row's case. The offender scan is
  polarity-blind: a disallowed site naming the flag either way fails.
- Spellings are matched over source with comments and inline `#[cfg(test)]`
  modules stripped — identifiers with string literals stripped too, gates with
  them kept — so a mention no build compiles holds nothing. A literal that is a
  path spelt as a string, such as `#[serde(with = "…")]`, is code and is kept
  for identifiers as well.
- Each spelling must name something in scope on its own, so a rename or a typo
  fails the build, and so does a cell the rule cannot read.
- Name the shortest spelling unique in the workspace: an import removes a
  qualified path. Uniqueness is the writer's judgement, not the rule's.

The registry row is held by the type, owned. `Describe::request_body` takes
`&mut Registry`, which puts the name in some eighty files by design, and a row
admitting all of them would admit anything; a borrow holds a registry minted
elsewhere, so it is not a site. Naming the constructors instead missed every
mint that does not spell one — `Default::default()` into a `Registry` binding,
or a derived `Default` on a struct holding one — and each of those writes the
type by value somewhere. What no text rule sees is a mint the compiler infers
into a borrow, `&mut Default::default()` passed where `&mut Registry` is taken;
that is review's.

The two rules above are the ones this instantiates. **The set is named where the
set has names**: a failure reports which file names an off-path element, not
that two counts differ. **The declared side is read off disk**: the rule
computes the real set of naming files from the stripped source — whichever of
the two strippings the token kind asks for — so the only hand-written thing in
a row is the reason, which is exactly what a reviewer is being asked for when a
build fails here.

The rule cannot see the whole path on its own. `Dispatch` hands every request to
a trait object — `dyn ErasedTerminal`, `dyn ErasedInterceptor`, `dyn Observer`,
`dyn ErasedLayer` — and what sits behind one is declared in another file, which
a naming rule reads as an allowed site rather than as the request path. The
other half is a witness fn:
[`router/dispatch/tests.rs`](../crates/kynos/src/router/dispatch/tests.rs)
destructures `Dispatch`, `PathEntry` and `Served` exhaustively, so a field added
to any of the three stops the crate compiling until someone writes it into the
pattern. Nothing the dispatch table hands to an erased callee *that it stored
while the router was built* is something those three do not carry.

The qualifier is load-bearing and the unqualified form is false: `serve` hands
the callee the `Request`, and an `Observer` is handed a `Duration` and a
`&Response`, none of which is a field of any of the three. What the witness
pins is the stored half — the table's own shape — and that is what a new field
on it would change.

A module that both serves requests and describes them keeps the two halves in
separate files, and the `Document` row allows only the describing one:
`unchecked/describe.rs`, `server/describe.rs` and `router/docs/render.rs`, not
`unchecked.rs`, `server/mod.rs` or `router/docs/mod.rs`. So a `Document` beside
the code that answers `/openapi.json` fails `containment:check`; the endpoint
holds finished `Bytes`, and the function that produced them is somewhere the
endpoint is not.

Neither the rule nor the witness checks that the describing halves themselves
serve no request. None of the three holds a handler, a layer, an endpoint or an
accept loop, but that is the row's reason, argued: the rule flags only a file
the row does not list, and the witness sees only the table's fields. So it does
not compose into "a request cannot reach a `Document`", and the gap is the
granularity rather than the sites. Each describing half is kept to the members
the row is about so that the argument stays one reading long, but a
request-serving item added to one of them would be allowed by the row exactly
as before. Narrowing the allowance below file granularity would close that, and
needs the rule to parse Rust rather than grep it. Read the two together as what
they are: a per-file naming rule that fails every file in its scope that names
an element without being one of that element's allowed sites, plus a ratchet on
the dispatch table's fields. The allowed sites are not all files that describe
and do not serve — the `Document` row names one that also serves a request, and
argues it in its reason.

That is narrower than "nothing reaches an erased callee", and deliberately.
`Service` is above the table: it owns the `Document` and hands the request to a
`dyn ErasedService` built where the document is in scope, so no field of the
three types witnesses it. That seam is held by the document row instead —
`router/service.rs` is one of the sites it allows, `router/build.rs`, which
builds that callee, is not, and the row's reason is the argument for both. The
two halves meet there: a witness
where a field carries something to an erased callee, a row where a file names
something the witness cannot see.

## The pass-control rule

**Every compile-fail case gets a sibling passing case that differs in exactly
the property under test.**

A negative on its own cannot distinguish "the rule holds" from "the surface is
unusable". `compile_fail` asserts only that the block does not compile, so it
passes for the wrong reason whenever anything in the block is broken —
a missing implementation, a renamed module, a feature that happens to be off.

This is not hypothetical. Before the `Schema` implementations landed, the
compile-fail doctests in this crate were passing because *nothing* in a handler
signature typechecked, not because the rejections worked. The failure is silent
by construction: a test that asserts absence cannot report that it found too
much absence.

`tests/ui/` holds four groups: `macros/` for the attribute grammars, `schema/`
for the refusal table, `antipattern/` for the README's list, and `traits/` for
the bounds whose diagnostics have no other home.

Every case in `tests/ui/` obeys the pass-control rule: `tests/ui/pass/` holds
one control per negative, and a case whose control cannot be written does not land — it goes in
[`PENDING.md`](../crates/kynos/tests/ui/PENDING.md) with the blocker named.

This rule is upheld by review and by that ledger, not by a counter — which
makes it the one exhaustiveness claim here that is *intended* rather than
asserted, against what "exhaustiveness is asserted, not intended" asks of the
rest. [`tests/ui.rs`](../crates/kynos/tests/ui.rs) says so where it
counts the schema table. Wiring it means reconciling the negatives against the
controls first — nothing has ever held the two counts equal — and the pairing
is by meaning rather than by filename, so nothing on disk says which control
stands alone or which negative lacks one.

That ledger is where the rule earns its keep. `#[kynos::operation]` was
scheduled for two negatives, both of which produced exactly the right
diagnostic; no control could be written for either, because the attribute was
broken and *no* program using it compiled. Nothing else in the suite would have
noticed.

The `compile_fail` doctests that remain are a separate matter. Most have a
control beside them and some do not — a count nothing asserts, which is the
same gap as above rather than a second one; each is a single rule stated where a
reader needs it, and the tabular ones — the path-template rejections and the
`Schema` refusal table — have moved into the suite, where exhaustiveness can be
checked. `every_rejected_schema_type_has_a_case` in
[`tests/ui.rs`](../crates/kynos/tests/ui.rs) counts the refusal table's rows
against the cases, so a row added without one fails the build.

The `Provides` case has a positive control in
[`di/tests.rs`](../crates/kynos/src/di/tests.rs) rather than in the doctest.
That is weaker than a sibling block: a unit test and a doctest can drift apart,
and the reader of the compile-fail case does not see the control.

## Hermeticity

Tests are hermetic by construction, not by convention.

| Mechanism | Where |
| --- | --- |
| One process per test | `cargo nextest` |
| `retries = 0` | [`.config/nextest.toml`](../.config/nextest.toml) |
| `slow-timeout` terminating after four periods | same |
| `leak-timeout` failing the test, off macOS | same |
| A guard test that fails under a shared process | [`tests/hermeticity.rs`](../crates/kynos/tests/hermeticity.rs) |

`hermeticity.rs` is the interesting one: its two tests observe the same `static`
and both assert they saw its initial value, which is only possible when each
runs in its own process. They pass under `cargo nextest run` and fail under
`cargo test`. That converts "we use nextest" from a README claim into a test.

[`alloc.rs`](../crates/kynos/tests/alloc.rs) does not rest on it: its counter
counts per thread, for the reason
[`architecture.md`](architecture.md#dependencies) gives, so the file passes
with each of its tests on a concurrent thread of one process.
[`work_on_another_thread_is_not_counted`](../crates/kynos/tests/alloc.rs) is
the assertion that holds the counter to it, once for both counted targets: the
property is `alloc_counter`'s rather than any fixture's.
`the_counter_reports_every_heap_operation_in_the_region` is filed beside it for
the same reason, and holds as much of the other half as a fixture can reach:
that a driver which stopped counting one of the two kinds of heap operation —
fresh allocations, reallocations — goes red. A driver under-reporting both
alike is cancelled by the delta it is asserted over, and is recorded in that
test's docblock rather than held. Both are properties of the counter and of the
one driver both targets share, so `alloc_codecs.rs` restates neither.

A flake is an isolation bug. Retrying one hides the bug and keeps the suite
green, which is why `retries = 0` is in the config rather than left to a flag
someone might pass.

The commit-gate suites run hk, so loading its configuration is held to the same
rule. [`hk.pkl`](../hk.pkl) amends the copy of hk's schema under
[`.config/hk`](../.config/hk) rather than the release's `package://` URL. hk
1.53.0 evaluates that URL with its built-in evaluator (`pklr` 1.2.0), which
downloads the package into memory, refuses only a 4xx or 5xx, and unzips the
rest: any other status carrying less than a whole zip ends hk with `zip error:
invalid Zip archive: Could not find EOCD`. That includes the 618 page GitHub's
CDN answers some downloads with, which is the likelier body behind the failures
seen, though none was recorded. It keeps no zip on disk, so there is no cached
one to race on or to find corrupt. hk does cache the evaluated result, but keys
a configuration amending a URL by its path as well as its content, so a fresh
clone, a CI runner and every `commit_gates_test.py` fixture that installs the
hooks each made the request.
[`commit_gates_test.py`](../scripts/commit_gates_test.py) installs the hooks
against a server answering 200 with a body that is no zip and asserts it was
never asked. `mise run
references:verify` holds the copy to its digests, to the hk version `mise.toml`
pins, and to being what `hk.pkl` amends, since hk ignores an `amends` naming no
file. That holds for what the repository commits. A developer's own
`~/.hkrc.pkl` or `~/.config/hk/config.pkl` is evaluated on every load too, and
one amending a URL makes the request again in their hooks. Neither reaches the
suites, which give hk a home and a cache of their own: without one, an entry any
other checkout cached under the same content key would answer for the fixture.

## Mutation testing

Coverage says a line ran. A mutant says whether anything would notice it being
wrong: cargo-mutants replaces a function body or an operator, runs the tests,
and reports the mutant *caught* when one fails and *missed* when none does.
*Unviable* is a mutant that does not compile, and is neither.

| Command | Mutates | Where it runs |
| --- | --- | --- |
| `mise run mutants [crate] [--shard k/n]` | one crate, or all three | locally; nightly in [`mutants.yml`](../.github/workflows/mutants.yml) |
| `mise run mutants:diff [--shard k/n]` | lines changed since the merge base | a pull request labelled `ci:full`, which fails on a survivor |

The nightly job runs one seventh of the workspace, as 16 of 112 shards picked
by the UTC weekday, so a week covers every mutant. A shard is a slice of the
current list, so a week in which the list changes may test a mutant twice or
not at all.

[`.cargo/mutants.toml`](../.cargo/mutants.toml) holds the settings, for these
reasons. Tests run under nextest, because `hermeticity.rs` fails under
`cargo test`. Every feature is on, because a mutant in uncompiled code is
reported missed. `kynos`'s suite runs for every mutant, because it is where
most of the other two crates are witnessed: a proc macro's expansion runs only
in a crate that uses it. The per-mutant timeout has a floor, because
cargo-mutants derives it from a baseline that runs only the mutated crate's
tests. Some tests are left out because a mutant would decide their verdict for
the wrong reason: token-counting tests change their count under any body
mutant, allocation budgets fail a mutant for its cost, and the determinism
suite catches an unordered walk only by the luck of its hash seeds. Some code
is not mutated, each for its own reason:

- `kynos-profile`, an unpublished measurement harness nothing depends on.
- `server/shutdown/signal.rs`, whose arms are `cfg(unix)`, `cfg(windows)` or
  neither, so on any one platform two are uncompiled and their mutants missed.
- The proc-macro entry points in `kynos-macros/src/lib.rs`, which only forward
  to a mutated `expand` function. Their mutants are viable, but each one empties
  an expansion every test using that macro fails on, so mutating them buys
  nothing.
- The fuzz entry points in `__private/fuzz.rs`, which are `cfg(fuzzing)` and
  so never compiled by a test build, and only forward to a mutated parser.
- Hand-written `Debug` impls, which hold no contract a mutant can break: a
  redacting one is tested, but a mutant only prints less.

**What it does not see:**

- The `cfg(not(feature = ...))` arms. With every feature on they are never
  compiled, and no mutant falls inside one. `test:baseline` tests them.
- Doctests, which nextest does not run.
- The compile-fail suite, which is excluded for its cost.

So a survivor is a candidate, not a finding. Before filing it, check it
against `mise run test:doc` and, where it removes a compile-time refusal,
`mise run ui:check`. `PROPTEST_RNG_SEED` is fixed by both tasks, so a rerun
draws the same cases.

A survivor is resolved by a test that would catch it, or by declaring the
function unmutatable with `#[cfg_attr(test, mutants::skip)]` and a comment
giving the reason. The attribute needs `mutants = { workspace = true }` under
the member's `[dev-dependencies]`. Add that line the first time a member uses
it. An exclusion that covers a whole kind of code belongs in `exclude_re`
instead, with its reason beside it.

## Fuzzing

A property test draws from a generator someone wrote, so it reaches the inputs
its author imagined. A fuzzer is guided by coverage instead, which is what
finds the input a hand-written parser of request fields was never shown.

| Command | Does | Where it runs |
| --- | --- | --- |
| `mise run fuzz [target] [--seconds n]` | searches one target, or each in turn, for `n` seconds | locally; nightly in [`fuzz.yml`](../.github/workflows/fuzz.yml), twenty minutes per target |
| `mise run fuzz:check` | refuses a stale `fuzz/Cargo.lock`, then builds every target and replays [`fuzz/corpus/`](../fuzz/corpus/) | [`full.yml`](../.github/workflows/full.yml): the release pull request, one labelled `ci:full`, and master |
| `mise run fuzz:lock` | brings a stale `fuzz/Cargo.lock` up to the workspace, moving no other version | locally, when `fuzz:check` refuses it |

[`fuzz/`](../fuzz/) is a workspace of its own: `cargo fuzz` needs a nightly
toolchain, the floating `KYNOS_NIGHTLY` in both tasks, and a member would
break every stable `--workspace` gate. A parser with a public path is fuzzed through it; the rest
are reached through `kynos::__private::fuzz`, which exists only under the
`cfg(fuzzing)` `cargo fuzz` sets.

| Target | Parser | Asserts beyond no panic |
| --- | --- | --- |
| `accept` | `Accept::parse`, and the qvalue reader in `http/quality.rs` | the qvalue reader agrees with section 12.4.2's grammar, transcribed by character class |
| `basic` | `security::carrier::basic`, and its base64 decoder | the credential read is the one the `base64` crate's strict engine decodes, or neither reads one |
| `cache_control` | `Cache`'s reading of a request's `Cache-Control`, in `middleware/cache/freshness.rs` | reuse and storing are forbidden exactly when a comma-separated member of a readable line is `no-cache` or `no-store` in any case, whatever the order of the lines, and a further `No-Store` line forbids storing alone |
| `coding` | the `Accept-Encoding` reader in `http/coding.rs` that `Compression` and the embedded assets choose a coding with | every weight is a qvalue and reads the same from the field in any case; the coding chosen is acceptable, weighted at least as identity, outranked by no coding offered and tied by none before it, and where none is chosen no coding offered beats identity |
| `cookie` | `http::cookie::jar` and `value_of` | the jar is exactly the ASCII pairs a split of the raw octets finds, and `value_of` answers any ASCII name with the first pair filed under it, `Unreadable` where that one's value is not ASCII |
| `cors` | `Cors`'s reading of `Origin`, and the preflight answer in `middleware/cors/preflight.rs` | an origin is permitted exactly when it is text equal to the listed one in any case or accepted by the predicate, and is then echoed octet for octet; a preflight is a 204 varying on all three fields, granting only a permitted origin a covered method, compared in any case, and advertising only the covered methods and the configured request headers; an `OPTIONS` that is not a preflight carries no CORS field |
| `csrf` | `Csrf::permits`, over `Sec-Fetch-Site`, `Origin`, `Host` and the target's authority | the decision is the one the type's five documented rules make, transcribed in order |
| `date` | the HTTP-date reader and writer in `http/date.rs` | whatever the reader produces the writer renders back to it, and every instant before the year 10000 renders as the date a calendar counted a year and a month at a time names, and reads back to itself |
| `decompression` | `Decompression`'s bounded decode of a whole body, in `middleware/decompression/mod.rs` | a coded body is handed on no longer than the limit nor `max_ratio` times what arrived, and an uncoded one as it arrived; a payload coded by the `flate2`, `brotli` and `zstd` reference encoders decodes back to itself unless a layer passes that bound, and a byte after the coded stream is refused |
| `disposition` | a multipart part's `Content-Disposition` reader in `extract/body/multipart/disposition.rs` | the response writer's quoting of the `name` and `filename` it reads reads back to them, for values without the `\`, CR and LF the writer drops |
| `etag` | the entity-tag list reader and both comparisons in `http/etag.rs` | each member is trimmed and non-empty, and both comparisons find it in the field it came from |
| `forwarded` | `Forwarded::resolve` | trusting nobody answers with the peer, a scheme is lowercased, and `client_is_secure` follows it; trusting `n` hops answers with the `n`th of three known nearest hops written after the input, and under `X-Forwarded-For` with what its rightmost `n` members alone resolve to |
| `json_lines` | the `JsonLines` and `JsonSeq` record framer in `extract/body/json_lines/records.rs` | a body split into chunks anywhere reads, under either framing, as the whole buffer framed at once reads: the same records, 422s and the failure that ends the stream |
| `language` | `AcceptLanguage::parse` and `choose`, and `LanguageTag::parse` | the tag chosen is one the offer declares, and a tag read is the same tag in any case and from its own normalized text, as the `const` `is_well_formed` agrees |
| `media_type` | the codec matcher `offers` in `extract/body/mod.rs`, and the `const` `shares_requests` in `extract/body/alternative.rs` | a match agrees on type and subtype, a bare media type offers itself, and `shares_requests` finds a marker and a codec's type share a request exactly when `offers` hands one to both |
| `multipart_boundary` | `MultipartForm`'s reading of the `boundary` a `Content-Type` declares, in `extract/body/multipart.rs` | a field is refused with 415 exactly when the codec matcher does not offer `multipart/form-data`, else reads a non-empty delimiter or is a 400; any delimiter RFC 2046 section 5.1.1 admits reads back from a `Content-Type` declaring it quoted, and bare where it is a token, under a parameter name in any case |
| `proxy_protocol` | the PROXY protocol header reader in `server/proxy_protocol.rs`, which a trusted proxy's connection opens with | every prefix of the input reads as a header still arriving until one decides, and every longer one decides the same, so how the socket splits its reads changes nothing; a header is decided at its last byte, within version 1's 107 bytes or past version 2's fixed 16; and a client drawn from the input, written as either version's header ahead of it, reads back with that header's length |
| `query` | `__private::uri::query_pairs`, and `Form<T>`'s in-place UTF-8 check in `__private/uri.rs` | the pairs equal a byte-at-a-time form decoder's; the check passes exactly when every half they hold is UTF-8, and where it fails it names a `%` escape the text before which passes |
| `querystring` | `QueryString`, in `extract/params/querystring.rs` | what it reads into a `serde_json::Value` is what `serde_json` reads from the query a byte-at-a-time percent-decoder decodes, and it refuses as invalid whatever that does not read; no query at all is `null` |
| `range` | `Range::parse` and `select` | the specs read, or the reason the field is ignored, are a recogniser's transcribed from section 14.1.1's grammar plus the leniencies it lists, and the part selected is the first satisfiable spec cut to the representation |
| `strict_json` | the reader every JSON input shares, in `extract/strict_json.rs`, which reads a struct only from an object | a `Value` reads exactly as `serde_json` reads it; a recursive struct reads what `serde_json` reads, refuses what it refuses, and where `serde_json` reads it, is refused exactly when a walk of the document finds an array where the struct is read; a refusal is a schema failure only where `serde_json`'s is or `serde_json` skims the whole document as `IgnoredAny`, which checks no string for UTF-8, and names a JSON Pointer |
| `trusted_hosts` | `TrustedHosts`'s reading of the target's authority or `Host`, in `middleware/trusted_hosts.rs` | allowing nothing admits nothing; the target's authority decides beside any `Host`; allowing the host an authority names, in any case and with or without one trailing `.`, admits it on any port; and `allow_loopback` admits an IP literal exactly when the standard library calls it loopback, and a name exactly when it is `localhost` or under `.localhost` |

The search runs nightly rather than on a pull request because its verdict
depends on how long it ran: a gate that fails on an input a longer run found is
a gate whose result turns on the runner. What a release owes is the
corpus. A crash the nightly job uploads is a bug fix, and lands as one: the
input, copied into `fuzz/corpus/<target>/`, is the failing test, and the fix
follows it. `fuzz:check` replays it from then on. The search writes what it
discovers under `fuzz/target/`, so a run never edits the committed seeds.

## Snapshots

A `.stderr` snapshot is the exact text `rustc` printed. Recording one is
mechanical — run the suite, inspect what `trybuild` wrote under `wip/`, and
promote it — but two things about it are not.

**The toolchain floats, so snapshots follow it.**
[`rust-toolchain.toml`](../rust-toolchain.toml) names the latest stable, and
every snapshot in the tree is a snapshot of the stable current when it was
last recorded. rustc rewords diagnostics between releases, so a new stable can
turn the suite red with no change here. That failure carries no information
about the pull request it lands on; it is cleared by re-recording the
snapshots under the new stable, in a commit of its own whose diff is reviewed
as a diff.

**Its components are fixed.** A `const` assertion that fails — the interceptor
collision checks in [`middleware/stack.rs`](../crates/kynos/src/middleware/stack.rs)
are the ones in this tree — surfaces with its primary span in `core`'s own
`panic.rs`. rustc prints that line when it can read it and degrades to a bare
`note:` when it cannot, so whether `rust-src` is installed changes the recorded
text. `rust-toolchain.toml` therefore lists it: a snapshot suite that passes
on the machine that recorded it and fails everywhere else is testing the
environment.

**`on_unimplemented` attributes must land before any snapshot is recorded.**
Every trait that carries `#[diagnostic::on_unimplemented]` replaces the
compiler's generic "the trait bound is not satisfied" with a message naming the
fix.

`every_guided_diagnostic_has_a_snapshot` in
[`tests/ui.rs`](../crates/kynos/tests/ui.rs) maps each to the snapshot that
records it and counts the pairs against the attributes in the source, so it,
not this page, is the list of guided traits. Eight of the fourteen guided traits
*at the time it was written* had none, so more than half of what this
requirement named was unchecked; the count has grown since, and the test is
what kept the mapping level with it. The
mapping is written out rather than searched for, because half the
messages deliberately never spell the trait: `Handler`'s says "is not a Kynos
handler", which is the improvement rather than something to grep for.

Recording snapshots first would pin the generic message as the expected output,
so adding the attribute a trait needs would then show up as a test failure — and
a suite where improving a diagnostic breaks the build teaches contributors to
leave diagnostics alone. Order matters here in a way it does not for most
tests: write the diagnostic, then record what it says.

The requirement these snapshots enforce is
[`nfr.md`](nfr.md#macros)'s "no diagnostic names an internal type", which is the
reason the suite has to be exhaustive rather than illustrative. A diagnostic
nobody snapshotted is a diagnostic nobody checked.

## A committed description

An application committing its description, for a client generator or as a
reviewed contract, holds the file to the router with one test:

```rust,ignore
kynos::test::document::assert_file_matches("../spec/openapi.json", &router.openapi()?);
```

- **The file is the canonical form.** `Document::to_canonical_json` sorts every
  object's keys and no array, so the file changes only when the description
  does: not when a dependency unifies `serde_json/preserve_order` on, and not
  when mounts or fields are reordered. `to_json` keeps the model's order, which
  is fixed by the code, but free-form JSON inside it is in whatever order the
  build's `serde_json` keeps.
- **A relative path is the package's.** It is read against
  `CARGO_MANIFEST_DIR`, as Cargo sets it for the test, never against the
  working directory.
- **A rewrite is never green.** `KYNOS_UPDATE_DOCUMENTS=1` writes the document
  over a file that differs, then fails the test anyway, so a CI job that sets
  the variable by mistake cannot pass by rewriting its own expectation. Commit
  the rewrite and run again without it. Any value but `1` or empty is refused,
  since `true` or `0` would otherwise read as one or the other.
- **A failure carries the diff,** one hunk from the first differing line to the
  last, so a reader sees what moved without regenerating the file.

It takes a `Document` rather than a `TestClient`: the one function serves a
client's [`openapi()`](../crates/kynos/src/test/mod.rs), a router never served,
and a 3.1 description emitted from an `openapi32` build by `openapi_as`.

## Checking every response

A suite that promises every response conforms builds its client
[`strict()`](../crates/kynos/src/test/mod.rs) once, in its harness, rather than
ending each test with `assert_conformance()`, which a test that leaves it out
skips without a warning:

```rust,ignore
let client = kynos::test::TestClient::new(service).strict();
```

- **It fails at the request.** `send` panics naming the exchange, as
  `GET /v1/items -> 200: the body does not match the declared schema`, so the
  failure points at the request that caused it, not at the end of the test.
- **A stream is checked twice.** `send_streaming` holds the head to the
  description as it arrives, and the body once the stream reads it to its end.
  A stream dropped first has no body to check, as `assert_conformance` has
  none.
- **The default only records.** A test that inspects a response the
  description does not declare, such as a harness's own self-test, keeps it.
  Making `strict` the default would break every suite with a known
  non-conforming response. Checking on drop would keep the batched report, but
  would report from a destructor, which must skip the check while the thread
  is already panicking, and would name no request.

## Rationale

*Non-normative. This section explains the reasoning behind the rules above so
that revisiting them is possible on the merits.*

### Why compile-fail cases live in doctests rather than in `trybuild`

The two do different jobs and the overlap is smaller than it looks. A doctest
lives beside the item it constrains, so a reader of `Redirect` meets the proof
that `Redirect<304>` is rejected without going anywhere. `trybuild` asserts the
*text* of the rejection, which is a different guarantee and belongs with the
macros, where the message is the product.

The split is therefore: a doctest for "this must not compile", a UI snapshot for
"and this is what it says". Migrating the first group into `trybuild` would move
proofs away from the items they document in exchange for a stricter assertion
nobody asked for.

### Why the conformance harness is the one that matters

Everything else in this document tests the framework's types. The conformance
harness tests the framework's *claim* — that a running service never returns a
response the emitted document omits. Without it, the soundness invariant in
[`middleware.md`](middleware.md) would be an intention held up by review.

It is built, and it runs in two places.
[`tests/conformance.rs`](../crates/kynos/tests/conformance.rs) is the narrow
one, over the two operations `examples/testing.rs` assembles.
[`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) is the wide one: the operations, a
credential guard, a `WithHeaders` return, a redirect, a query group, and nine
interceptors at router or group scope. `Cache`, `Compression`, `Decompression`,
`BodyTimeout` and `SecurityHeaders` are the shipped interceptors it does not
mount; their own targets hold them instead, and
[`interceptors.rs`](../crates/kynos/tests/interceptors.rs) all but
`SecurityHeaders`.

It was built last rather than first because it needs a service that actually
runs. That ordering was a fact about the schedule, not a judgement about
priority — and the section below records what it found the first time it was
pointed at something.

## What the harness found on its first run

Twice now, the answer has been a defect no other kind of test in this document
could have seen. Both are recorded here because the harness is expensive to
justify on principle and cheap to justify on evidence.

**A 413 no operation could produce.** `BodyRejection` declared `413` on every
operation that reads a body, and the only thing that ever produced one was
`middleware::limits::body_size::BodySize`. A service without that limit therefore promised
a response it could not send. Line coverage cannot see this: every line of the
declaration runs, and the gap is between the document and the service rather
than inside either. The fix then was to remove the variant, and it is what let
`every_declared_response_is_exercised` stop being `#[ignore]`d. `TooLarge` is
back since every buffering extractor enforces a default cap, so the 413 is one
each of those operations can send, and the same assertion now drives one.

**A response header declared where nothing resolves it.** An interceptor's
`Adds` group was filed under the `2XX` wildcard beside the operation's declared
`200`. The specification resolves an observed status to the exact key first, so
no reader of that 200 ever saw the header — and the `2XX` entry was a response
nothing could produce. `tests/matrix.rs` reported it nine times, once per
operation, on the first run of `assert_declared_responses_covered` over the
whole owned-layer matrix. Every other test in the suite passed throughout.

Both share a shape worth naming: the code was right, the document was wrong, and
the two disagreed about a *status* and a *header key* — which a live exchange
checked against the description is what exposes, because neither end alone holds
both halves. A claim about a *type* is the other case and takes the direct
assertion instead: the sweep in `tests/interceptors.rs` reads each short
circuit's declaration against the response it builds, with no request at all.
[`middleware.md`](middleware.md#declaring-is-not-describing) states that
division from the interceptor side.
