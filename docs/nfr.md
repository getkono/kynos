# Non-Functional Requirements

What each part of Kynos must prove, how it is proven, and whether that proof
runs today. The last column is the honest one: this document is worth keeping
only if it never claims a guarantee CI does not actually enforce.

[`performance.md`](performance.md) is the companion for one category: it holds
the boundary between what this repository measures and what `kynos-bench` does,
and allocates a counted method to each shape of the routing stack. Every
`performance` row below is filed by that boundary.

## Status

| Status | Meaning |
| --- | --- |
| `enforced` | A CI job runs this today. Regressions fail the build, in the tier that job belongs to (below) |
| `partial` | A job runs this today, but it cannot fail the build or cannot see the whole requirement. What it does and does not cover is stated in the row |
| `planned` | The requirement is settled and the method needs no tool this repository lacks; it is simply not wired |
| `needs-tooling` | Settled, and blocked on installing something. The tool is named |
| `blocked-on-impl` | The surface the method would assert against does not exist yet |
| `blocked-on-dependency` | A pinned dependency does not expose what the requirement needs. The dependency and the remedy are named |
| `absent` | Nothing asserts the requirement, and no method is proposed. It is neither settled enough to be `planned` nor refused, so the row states what is missing and where the reasoning is recorded |
| `by-design` | The requirement is not met and will not be. The alternative was weighed and refused, and the trade is recorded |
| `kynos-bench` | A measurement any HTTP server library would answer, owned by [`getkono/kynos-bench`](https://github.com/getkono/kynos-bench) rather than by this repository |

CI runs in two tiers. [`ci.yml`](../.github/workflows/ci.yml) is what every
pull request waits on; [`full.yml`](../.github/workflows/full.yml) runs the rest
on the release pull request, on one labelled `ci:full`, and on master once
merges stop for fifteen minutes. A row enforced in `full.yml` blocks a release,
not each pull request: a regression it catches lands on master first.

A performance requirement is filed by *what it names*, not by its method.
Document generation, route resolution at scale and per-layer overhead each
name something only Kynos has, so each is two requirements: what can be
*counted* — allocations, output bytes, `size_of` — is deterministic and
in-repo, in [Routing](#routing), [Document model](#document-model) and
[Middleware](#middleware) below, and what can only be *timed* is
`kynos-bench`'s, because a wall-clock ceiling on a shared runner is a guessed
ceiling by the standard [Thresholds](#thresholds) sets.
[`performance.md`](performance.md#the-boundary) carries the reasoning.

Currently wired: `cargo-nextest`, `cargo-llvm-cov`, `cargo-hack`, `convco`,
`trybuild`, `proptest`, `alloc_counter`, `cargo-llvm-lines`, `cargo-mutants`,
`gungraun` over Valgrind, `cargo-fuzz`, rustdoc with
`missing_docs = "deny"`, and `cargo-semver-checks` — the last through both
release-plz, at default features and fail-open, and `mise run semver:check`, at
every feature — `cargo-deny`, `cargo-public-api` on `KYNOS_API_NIGHTLY`'s
rustdoc, and `cargo-edit`'s `cargo upgrade`, as a report. Not yet present:
`cargo-udeps`. `criterion` is not on this list and will not be: benchmarks live
in `kynos-bench`.

## Thresholds

Numeric ceilings are written `TBD` until they are measured.

> A threshold is set from the first recorded measurement, never guessed. Setting
> one is a change to this document, reviewed like any other.

A guessed ceiling is worse than no ceiling: it either fails constantly and gets
disabled, or passes trivially and hides the regression it was meant to catch.

Three ceilings below stay `TBD` because the measurement that would set one is
`kynos-bench`'s: route resolution p99 at a thousand registered operations,
per-layer added p99, and idle memory per connection at 100k connections.
Syscalls per request is `kynos-bench`'s too, but it is a count a trace reads
exactly on any host, so its ceiling is set from a local trace. That trace
counted `plaintext` alone, so the ceiling holds `plaintext` alone; every other
scenario has none until a count sets one. A counted figure taken beside one of
the three would not set it: a `size_of` on per-connection state is the structural reading
[`performance.md`](performance.md#the-boundary) allocates to this repository,
not the resident-memory reading at scale the ceiling names, and an allocation
count at stack depth 0/4/8 is not a latency. Where a ceiling has a counted twin
here — as route resolution and per-layer overhead do — that is why the counted
half and the timed half are separate rows, and only the timed one carries the
`TBD`.

## Modules

| Requirement group | Location |
| --- | --- |
| [Document model](#document-model) | `crates/kynos-openapi/` |
| [Routing](#routing) | `crates/kynos/src/router/` |
| [Extraction](#extraction) | `crates/kynos/src/extract/` |
| [Middleware](#middleware) | `crates/kynos/src/middleware/` |
| [Runtime](#runtime) | `crates/kynos/src/server/` |
| [Dependencies](#dependencies) | the whole workspace |
| [Macros](#macros) | `crates/kynos-macros/` |
| [Observability](#observability) | the `trace` feature — no OpenTelemetry module |

## Document model

`crates/kynos-openapi/` is both the IR core and the specification emitter.

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| compatibility | Public API surface is diffed on every change; an addition requires explicit budget approval, a removal fails the build | `mise run api:check`, comparing `cargo public-api --all-features` for `kynos-openapi` and `kynos`, on `x86_64-unknown-linux-gnu` and without blanket impls, against the snapshot committed beside each crate | `enforced`: an addition or a removal fails until `mise run api:record` writes it into `public-api.txt` in the same change, so the approval is the reviewed snapshot diff. A removal still passes once recorded; `semver:check` is what calls it a break |
| correctness | The IR round-trips through serialization losslessly | `proptest` over generated IR values | `enforced`, with one exclusion below, characterized |
| correctness | Every model type emits the field names and nesting the specification gives it | One exact-JSON case per type in `tests/wire.rs`, counted against the type list | `enforced` |
| correctness | The corpus a downstream generator is built against is the one this build emits | [`tests/conformance_corpus.rs`](../crates/kynos/tests/conformance_corpus.rs), comparing every committed document against a freshly emitted one | `enforced` |
| correctness | Emitted documents validate against both 3.1 and 3.2 validators | [`tests/metaschema.rs`](../crates/kynos/tests/metaschema.rs), checking a fixture app's 3.1 and 3.2 emissions and the committed corpus against the OAI's own vendored schemas, with a control asserting the 3.1 file rejects a 3.2-only root field | `enforced` in the repository, for the structure; the Schema Object is out of its reach, below, and the vendored schemas are above the package root so the target is excluded from the published archive rather than shipped unable to run |
| correctness | Emitted documents are byte-deterministic across runs | [`tests/determinism.rs`](../crates/kynos/tests/determinism.rs), emitting one fixture description in three separate processes and byte-comparing | `enforced` |
| correctness | Emitted documents are byte-deterministic across platforms | [`tests/conformance_corpus.rs`](../crates/kynos/tests/conformance_corpus.rs), run on Linux, Windows and macOS against the one committed corpus | `enforced`, for what the corpus describes |
| dx | No public item exposes `Pin` or `BoxFuture`, and none names a tokio type but the I/O bound on `Server::serve_io`, the one exception [`architecture.md`](architecture.md#runtime-policy) makes | `mise run api:check` over the listing: a `Pin` or `BoxFuture` only in a member of a foreign trait's impl — a method, whose signature the trait fixes, or the associated type of a type [`architecture.md`](architecture.md#public-api-surface) names — and a `tokio` path only in the item the `tokio` bullet of its Public dependencies list names | `enforced` |
| operability | `--check` mode exits nonzero on drift from the committed document | A binary target, used as a required gate on the framework's own examples | `blocked-on-impl` |
| performance | Generation allocations and output size scale sub-quadratically in operation count | [`kynos-openapi/tests/alloc.rs`](../crates/kynos-openapi/tests/alloc.rs), counting one `to_json` and one `emit` at 10/100/1000 operations: per-size ceilings recorded from the first measurement over all three series — one `to_json`'s allocations, one `emit`'s, and the emitted document's size in bytes, in JSON — and a per-decade integer relation `a(n)·m² < a(m)·n²` over the same three. **Not** a fitted slope: a pure quadratic fits at exactly 2.0, so a gate there turns on the last bit of a logarithm and any ceiling below it is a number nobody measured, which [Thresholds](#thresholds) refuses | `enforced`, with the division of labour recorded in the file and held by a control rather than assumed: the relation cancels an added exactly-quadratic term algebraically, in bytes exactly as in allocations, so a nested walk over `paths` is caught by the recorded ceilings and not by the relation — dropping either set would leave that half of the requirement caught by nothing. A synthetic series drives both halves in the target itself, so an assertion that stops asserting is red. Counting allocation *calls* still leaves a quadratic that allocates nothing to the timed twin below |
| performance | Generation time scales sub-quadratically in operation count | Measured at 10/100/1000 operations with a fitted-slope assertion | `kynos-bench` |

The `--check` row's blocker was never a `todo!()` body: the workspace declares no
binary target at all, and no command-line surface is designed anywhere. It is
recorded here because the emitter is here, but it may well belong to a
satellite crate. It is the only `blocked-on-impl` row left — the API-skeleton
milestone accounted for the rest,
and each moved to the status its evidence actually supports rather than all of
them moving to `enforced`.

**The meta-schema row is `enforced` and is not the whole claim.** Both vendored
files are the *base* schemas: they describe the OpenAPI structure and leave the
Schema Object open, because 3.1 permits arbitrary keywords there. So a 3.2-only
keyword nested in a schema — `xml.nodeType`, `discriminator.defaultMapping` — is
not something the 3.1 file objects to, and
[`emit::downgrade`](../crates/kynos-openapi/src/emit/downgrade.rs) is what
refuses those. Neither check subsumes the other, which is why both run: the
schema knows the structure the emitter does not restate, and the emitter knows
the vocabulary the schema deliberately leaves open.

One shape is excluded from the round-trip property, and it is a real gap rather
than test convenience:

- **A `PathItem` carrying both `$ref` and sibling fields loses the siblings.**
  It reads back as a `RefOr::Ref`. Kynos never emits one, but the type permits
  constructing it, so the model can hold a value it cannot write down.

It is excluded in `tests/support/` so the property stays honest, and asserted
in `tests/wire.rs` so the behaviour is on the record. Without the second half an
exclusion is indistinguishable from an oversight, and closing the gap would turn
no test red — which is the wrong signal for work that fixes something.

A JSON `null` in an `Option<Value>` field round-trips: each such field carries
the `#[serde(default, deserialize_with = ...)]` pair
[`model::nullable`](../crates/kynos-openapi/src/model/nullable.rs) exists for,
and the generators draw an outermost `null`.

The `dx` row currently holds by construction — the crate has no runtime
dependency at all, which is deliberate — but nothing prevents that from
changing, which is why it is listed rather than assumed.

Ordering is `IndexMap`-backed throughout, so determinism is a design property;
the requirement above is that it be *verified*, not merely intended. It is now
verified in one direction and not the other, which is why the row became two.

**Across runs is enforced, and it takes a second process to enforce it.**
`properties.rs`'s `serialization_is_deterministic` serializes one already-built
model `Document` twice, so the registry's `origins`, the router's `index_of` and
the validator's sets are never on its path — it is that weaker statement.
`tests/determinism.rs` re-executes the test binary instead, so each emission
rebuilds and re-walks all three from scratch under a fresh hash seed; a second
call would reuse the same maps and agree with itself trivially. Each is indexed
rather than walked, and that test is what keeps them so.

**Across platforms is enforced by comparison, not by a second emission.**
`full.yml`'s `portability` job runs the whole suite on `windows-latest`,
`macos-latest` and `ubuntu-24.04-arm` beside the x86-64 Linux jobs, so each
platform emits the corpus afresh and byte-compares it against the same committed
files; two platforms agreeing with those bytes agree with each other. The
plausible divergences are a path separator reaching a component name and a
float formatting differently, and both are caught only where the corpus
exercises them: a description the corpus does not contain is not covered.

## Routing

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| performance | Route dispatch allocates at most a recorded number of times per route shape, and a replayed request costs what the first one did | [`tests/alloc.rs`](../crates/kynos/tests/alloc.rs), over a handler that allocates nothing, counting fresh allocations and reallocations across a 10k-request replay | `enforced` |
| performance | Zero heap allocations on the routing path | — | `absent`, and decided rather than open: the row above enforces a ceiling, which is the opposite direction, and each of the five blocks a static match still allocates is attributed below and kept, since removing any needs a public bound, `unsafe` or a dependency the default build cannot take, or a change to `http` |
| performance | Route resolution p99 ≤ TBD at 1000 registered operations | `criterion` with a regression gate | `kynos-bench` |
| performance | What one request of each `kynos-bench` scenario, and of each row of the compression sweep `Compression`'s default `min_size` is read from, executes in process is recorded as a count exact on one host: instructions in the program object, and heap blocks and bytes; and so is what a request costs that enters through the server's connection path, in plaintext and over a TLS session: a full handshake, a resumed one, and a request on an established session; and so is each element of the per-request surface, priced as the difference from the row it alone changes: routing past three captures and every answer the router gives without an operation, a layer or panic recovery at each scope, an observer, and `Trace` as an observer and as its per-request span, each with and without a subscriber, each extractor and guard, each body codec and refusal, ranged, conditional, negotiated and created responses, a JSON body against bare `serde_json`, every shipped interceptor, each streamed body, an embedded asset and the served description, and a typical production stack | `mise run profile:requests`: gungraun over Callgrind and DHAT on [`kynos-profile`](../crates/kynos-profile/), split by object and compared with [`requests.tsv`](../crates/kynos-profile/requests.tsv) by [`profile_report.py`](../scripts/profile_report.py), which also holds DHAT's block counts to `tests/alloc.rs`'s. The `connection_*` groups drive `Server::serve_io` over an in-memory duplex, so hyper's parse, its per-connection builder, buffers and timers, `Body::from_incoming` and the `Connection` extension are counted; `connection_tls` sends the request over a TLS 1.3 session to Kynos's own TLS listener on a loopback socket, so its accept loop, its acceptor, handshake deadline and certificate resolver are counted too, from each round of the runtime that ends once the server has written, so its client is not, with aws-lc's crypto and every other routine a dependency picks by CPU (zstd's C, and `httparse`'s, `memchr`'s, `crc32fast`'s and `simd-adler32`'s dispatched bodies) reported beside libc and not compared. The `routing` through `realistic` groups are the ablation matrix: each row names its base in `lib.rs`, and the report gives the difference beside the counts | `partial`: each exact row's recorded counts are its ceiling, enforced by `full.yml`'s `profile` job — heap blocks, heap bytes and program instructions exactly — so a release or `ci:full` pull request is held to it before merging and any other only on master once merges settle; the connection path is counted to the duplex and no further, so no syscall or kernel buffer is (`kynos-bench`'s), and only `connection_tls` opens a socket, whose userspace side alone it counts, and `connection_h2` and `rate_limit` are `trend` rather than exact, since what each counts reads the wall clock, as are `form_echo`, `request_id_random` and `connection_tls`, since what each counts depends on a key the process draws at random ([`performance.md`](performance.md)) — below |
| performance | Erasing a body through the boxed trait object costs a recorded number of allocations per construction | [`tests/alloc_body.rs`](../crates/kynos/tests/alloc_body.rs), counting `Body::empty` and `Body::from_bytes` | `enforced` |
| performance | A request served through the connection path, request body erasure included, costs a recorded number of allocations beside the same request in-process | [`tests/alloc_serve.rs`](../crates/kynos/tests/alloc_serve.rs), serving the second request on an HTTP/1.1 connection through `Server::serve_io` over a duplex, without a body and with one, each held exactly on Linux and Windows, the futex-lock platforms it was read on, and as a floor elsewhere: on macOS each `pthread` lock boxes itself on first use, and no runner reads the other futex-lock platforms | `enforced` |
| reliability | Route conflicts and ambiguity are rejected before the service runs | `trybuild` compile-fail suite for statically expressible conflicts; [`tests/routing.rs`](../crates/kynos/tests/routing.rs) over `Router::validate` for those only visible once the tree is assembled, each refusal with its pass control | `enforced` |
| security | A served asset path is enumerated, never joined from request input | [`tests/assets.rs`](../crates/kynos/tests/assets.rs) asserting an embedded set registers only literal `paths` keys, and [`router/assets/fs/tests.rs`](../crates/kynos/src/router/assets/fs/tests.rs) sweeping every escape a resolver must refuse against a control that must not be | `enforced` |
| correctness | A route with no expressible template is recorded rather than described | [`tests/unchecked.rs`](../crates/kynos/tests/unchecked.rs) asserting a catch-all takes no `paths` key and reaches `x-kynos-opaque-routes` | `enforced` |
| operability | Metric labels derive from operation IDs, never request paths | [`tests/dispatch.rs`](../crates/kynos/tests/dispatch.rs) asserting `MatchedPath` is the template rather than the request target, so two concrete paths under one template produce one label | `enforced` |
| correctness | The description a service serves is the description it emits | [`tests/docs.rs`](../crates/kynos/tests/docs.rs), byte-comparing the description route's body against `Router::openapi`'s JSON, and asserting a nested mount moves both routes and the page's pointer with them | `enforced` |
| correctness | The `HEAD` a `GET` describes declares no response carrying content (RFC 9110 §9.3.2), a `$ref` to a component a `map_openapi` edit adds included, and a `HEAD` an edit rewrote is left as the edit wrote it | `a_described_head_is_its_get_without_content`, `a_described_heads_ref_to_an_edited_in_component_is_inlined_without_content`, `a_head_a_covered_get_describes_is_a_covered_reference`, `a_heads_ref_beside_a_copied_one_is_inlined_without_content` and `a_described_head_an_edit_rewrote_or_removed_is_left_as_edited` in [`tests/description.rs`](../crates/kynos/tests/description.rs); `a_derived_heads_range_ref_to_an_edited_in_component_is_left_out` in [`router/tests.rs`](../crates/kynos/src/router/tests.rs) | `enforced` for the `HEAD` the router derived; `by-design` for one an edit rewrote, which is the application's account of it ([`routing.md`](routing.md#application-level-policies)) |

**The first instruction counts say where a request's work goes, and it is
rarely routing.** First recorded at rustc 1.97.1 on an AMD EPYC 9V45;
[`requests.tsv`](../crates/kynos-profile/requests.tsv) holds the counts of
record and the host they were taken on. Then, a static match executed 1561 instructions in the program and a miss
1885, while `echo-post` executed 35104. Read with
`callgrind_annotate --inclusive=yes` over that scenario's Callgrind file, 52%
of everything Callgrind counted for the request, libc included, is
`serde_json`'s deserializer inside the `Json` extractor and 26% inside
`serde_json::to_vec`. A transparent interceptor costs 315 program instructions
and one heap block per layer, the same at depth four and eight. `json-large`
executed 1027297 program instructions, and `serde_json`'s string writer alone
is 37% of all it counted.
Those counts set no ceiling of their own; the ceiling is whatever
`requests.tsv` records now, as [Thresholds](#thresholds) asks, and it moves
only when a commit re-records it ([`performance.md`](performance.md)).

**A large JSON response costs no more program instructions than bare
`serde_json`, and a small one 2.8% more.** The
`respond` group's `json-small-bare` and `json-large-bare` serve the same
documents under the same headers, written by `serde_json::to_vec` instead of
`Json`'s writer. `requests.tsv` records, in program instructions:

| Document | rustc | `Json` | bare | `Json` over bare |
| --- | --- | --- | --- | --- |
| `json-large` | 1.97.1 | 953411 | 1024299 | −70888 |
| `json-large` | 1.100.1, as it was | 973958 | 952890 | +21068 |
| `json-large` | 1.100.1 | 950861 | 952890 | −2029 |
| `json-small` | 1.97.1 | 3569 | 3566 | +3 |
| `json-small` | 1.100.1, as it was | 3570 | 3462 | +108 |
| `json-small` | 1.100.1 | 3560 | 3462 | +98 |

The upgrade took 71409 instructions off the large control and added 20547 to
`Json`, with no Kynos code changed, until the writer's layout answered it. What
1.100.1 left between them was read per instruction: both instantiations of
`serde_json`'s `serialize_str` scan an octet in the same seven, and `Json`'s
spent five more on each of the document's 4802 strings. On a spilled string it
computed the stack buffer's address and loaded `memcpy`'s before the scan,
reloaded the length after it, and jumped back over the stack's path to return.
The writer now keeps its stack at offset zero and lays that path out after the
heap's. Neither is enough alone (959517 and 970104), and together they lower
`json-small` by 10 too. Of the 98 the small document keeps, 63 are in
`serialize_str`. The two compilers' code was not compared instruction by
instruction, so which of 1.100.1's changes moved the two instantiations apart
is not recorded here.

Counting libc too, on an AMD Ryzen 7 7800X3D, `json-large` under 1.97.1
executed 1822922 instructions against the control's 1893826; under 1.100.1 it
executes 1752654 to 1754485 in three runs against 1757208 to 1757511.
`json-small`'s libc share moves by a few hundred between runs of 1.100.1, more
than the two rows differ by; under 1.97.1 it executed 5432 against 5380. Both
rustcs give `Json` the same heap: 4 blocks fewer on the large document, since the writer starts its heap at
2 KiB, where `to_vec` starts at 128 octets and doubles, and leaves no shared
header for `Bytes` to add, and one fewer on the small. Under 1.97.1, zeroing
the 1 KiB stack buffer accounted for `json-small`'s 52 and more: the zeroing
cost 78 to 89 instructions of `memset`, and the one allocation the writer saves
offset the rest. Safe Rust cannot leave the buffer uninitialized, and
`unsafe_code` is forbidden. So in process there is no 1.5x for Kynos to remove,
and a gap past these that `kynos-bench` reads between a served JSON response
and bare serialization comes from the request around the body.

**A request through the server pays for its connection first.**
`connection_h1.plaintext` sends `plaintext`'s request through
`Server::serve_io` and counts 14205 program instructions and 28 heap blocks,
against the in-process row's 2432 and 9 on the same host. Like the in-process
row, it leaves the service and its document to be dropped in teardown: the
server is held beside the connection's future, so the connection's end
releases only its share. A second request on that connection once kept alive
(`connection_h1.second`) counts 11672 and 11, so of the nineteen blocks
between the first two rows seventeen are the connection's, paid on its first
request only: hyper's read buffer (two blocks,
24 KiB), its 8 KiB write buffer and its write queue, its dispatcher and the
boxed `service_fn`, the two timer handles `serve_http`'s builder gives each
protocol, the prefix hyper-util replays after sniffing the protocol, the
lifecycle channel, `Connection`'s shared state, the first-head flag and its wake-up, the HTTP/2
stream counter, built for an HTTP/1.1 connection too, and four DHAT attributes
to the first request's head: the header-read deadline's sleep, the head split
off the read buffer and the parsed header map's two. Two are every request's:
`Body::from_incoming`'s box and the `Connection` extension's own box — the
extension map's first allocation moves from `Routed` to it rather than being
added. The instructions do not split that way: the second request executes
only 2533 fewer than the first, so the server path's instruction cost is
nearly all paid per request. A second HTTP/2 stream on an open connection
(`connection_h2.second`) counts 14 blocks where a connection carrying one
stream counts 41, and a chunked body one block more than a `content-length`
one.

**A request on a long-lived connection costs three blocks more than
`connection_h1.second`, and all three are hyper's.** That row's request closes
its connection, and its setup already started the read the request arrives
on. `connection_h1.kept` counts the request after 256 on one connection: 14
blocks and 10129 bytes, against 11 and 1801. The three are the next head's
read deadline (96 bytes), and, once the connection's first 8 KiB read buffer
is spent, a fresh 8 KiB buffer hyper reserves on every request in the read
that watches for the client's close while the request is in flight, with the
reference count its first split adds (40 bytes). Enabling hyper's
`half_close` would skip that read and the buffer with it, and would also stop
a handler being dropped when its client goes away mid-request, so it stays
off.

**Over TLS, the handshake is the connection's cost and the record layer a
request's.** Measured on one host, an AMD Ryzen 7 7800X3D, against that host's
plaintext rows, through Kynos's own TLS listener on a loopback socket.
`connection_tls.full` accepts a connection and serves
`connection_h1.plaintext`'s request after a full TLS 1.3 handshake, and
counts 68724 program instructions, 183 blocks and 72028 bytes against 13885,
27 and 36393; aws-lc executes about 1.02 million more, reported and not
compared. The largest block is the connection's task, 13184 bytes, which the
accept loop spawns once per connection and which holds the whole connection
future, handshake and serving path inline. `connection_tls.resumed` counts
73759, 197 and 71788: a resumption skips the certificate and its signature
but still runs a key exchange, decrypts the ticket and seals two fresh ones,
so in the program it costs more than the full handshake, not less, and
aws-lc's share is the same. `connection_tls.second`, a request on a session
past its handshake, counts 18577, 17 and 2131 against `connection_h1.second`'s
11262, 11 and 1801, with 3410 in aws-lc: about 7300 instructions and six
blocks a request for decrypting it and encrypting its answer, and for the
runtime's I/O driver and the socket's reads and writes, which the duplex rows
do not pay.

**Against axum, the gap is Kynos's own futures.** The same plaintext request,
counted the same way on one connection with a per-request allocation counter,
is 14 blocks and 10129 bytes through Kynos and 13 and 9200 through axum 0.8
over the same hyper; both pay the 8 KiB buffer. Kynos allocates 989 bytes
axum does not — the dispatch and endpoint futures (440 and 320, below), the
routing record (112), the read deadline axum's `serve` does not arm (96), the
handler's own string (13) and the `Connection` handle (8) — and axum 60 Kynos
does not. Without hyper's buffer, Kynos allocates 1897 bytes a request to
axum's 968, the near-2× `kynos-bench`'s first sessions recorded against
`0.1.0`. Removing any of the three needs a public bound, `unsafe` or a
dependency the default build cannot take, or a change to `http`, for the
reasons below the attribution table.

**The zero does not hold.** A static match allocates five times, of the seven
the attribution below decided on, a capture and a miss five as well, each stable to the allocation across a
ten-thousand-request replay, so these are properties of the path rather than
noisy readings.

**A capture costs nothing of its own up to four variables.** It once cost
three blocks: the capture vector the router records, and the extractor's
decoded values and the pairs it hands the derive. The record now keeps 16-bit
offsets in place beside the route's interned names, and the extractor decodes
on its stack, until a fifth variable or a path past 64 KiB takes one block for
them, one past `matchit`'s own spill at four. The offsets are narrow because a
wider record cost more in the copies that move routing state than the block it
saved.

**Each of the seven was attributed with DHAT's per-site output, and each got a
decision.** DHAT over `alloc_counter_agreement.static_match`, the same request
[`tests/alloc.rs`](../crates/kynos/tests/alloc.rs) counts:

| Was | Site | Decision |
| --- | --- | --- |
| 264 B | the handler's future, boxed again by the endpoint's terminal | **removed**: with no interceptors of its own an endpoint awaits the handler in place, inside the box its own future already has |
| 16 B, 48 B → 88 B → 120 B → 112 B | `MatchedPath` and `Forwarded`, each its own extension | **merged**: the router inserts one record holding the matched path, the captures and the resolved origin, read back through `MatchedPath`, `Path`, `Forwarded` (an argument, or `Forwarded::of` from a `&Request`) and `ByClientAddress`; a capture's own insert goes the same way. The record's one block is **kept** |
| 32 B, 148 B | the extension map's box and its table, on first insert | **kept**: any extension costs them, and a request from the server already pays both for its `Connection` |
| 1928 B → 1904 B → 432 B → 440 B | the dispatch future, boxed by `Service::call` | **kept**: unboxing it needs a public bound; narrowed below |
| 920 B → 912 B → 536 B → 320 B | the endpoint's future, boxed by `DynEndpoint` | **kept**: it is the erasure every operation in one table needs; narrowed below |

**Five remain, and none is the router's to remove.** They are
[`requests.tsv`](../crates/kynos-profile/requests.tsv)'s 1052 bytes for that
row: the map's box and table (32 and 148), the record (112), and the dispatch
and endpoint futures (440 and 320).

- The dispatch future is boxed because `Service<C>` erases it, and generic
  code calls `Service::call` under no bound on `C`, as `examples/csrf.rs`'s
  `send` and the server's own `serve_http` do. Returning `serve`'s future
  unboxed names one that is `Send` only for `C: Send + Sync + 'static`, so it
  needs that bound on `call`: a breaking change, and the one that would remove
  the block, carrying its 440 bytes inline in every future awaiting `call`.
- An inline slot instead of either box, used when the future fits, stores an
  erased value in place. Writing one here needs `unsafe`, which the workspace
  forbids. Taking a vetted one, the way `alloc_counter` keeps that rule
  ([`architecture.md`](architecture.md#dependencies)), is refused on two
  grounds. The routing path is in the default build, and a capability there
  cannot take a dependency at all; `alloc_counter` is a dev-dependency that no
  `src/` line names. And no such crate reaches zero for every handler.
  `smallbox` and `stackfuture`'s `from_or_box` box a future larger than their
  fixed slot. `stackfuture`'s `from` instead refuses that future at compile
  time, which limits what a handler may hold, and that limit is a public one.
  Even the slot that fits carries its whole width inline, in every future
  that awaits it.
- The record and the map are `http::Extensions`', which boxes every value and
  the map itself and offers neither capacity nor reuse. One extension carrying
  both the record and `Connection` would spare only a request from the server
  a block, by having the server insert a slot the router fills, and would move
  `Connection` from where `extensions().get::<Connection>()` finds it; the
  in-process request counted here carries no `Connection` and would gain
  nothing.

**The origin is still resolved eagerly, and that is a decision.** Resolving it
on first read instead would spare a request nothing reads it on, but it would
resolve against whatever headers an interceptor had left by then, where today
every reader sees what the router saw before any interceptor ran, and carrying
the trust policy to the reader would cost a reference count per request. Under
the default policy resolution allocates nothing. Behind a trusted proxy, which
is where a production deployment sets one, it collects the forwarding elements
into a vector — and a string where a hop states a scheme — on every matched
request, as it did before the record existed.

Program instructions for a static match fell from 1776 to 1561 against
`master`'s own profile at the same host and toolchain, and by about 200 in
every scenario that reaches a handler.

**The boxed dispatch future holds one request.** It is the future
`Service::call` boxes, and it once held the 248-byte `Request` five times over:
as the service closure's capture, as `serve`'s argument and its local, as
`run`'s, and inside `Next::run`. A moved-from capture keeps its slot in every
state of a coroutine, so none of them overlapped. It then grew from 1904 bytes
to 2544 in the profile's build without any test noticing: running the root
router's interceptors around every fallback (#559) made the fallback an
`async fn` awaited from `serve`, with a copy of the request and a whole chain
of its own, and that state became the widest the future kept. The guard in
[`tests/alloc.rs`](../crates/kynos/tests/alloc.rs) measured the future
`Service::call` returned, an `async fn` holding the request beside a pointer
to the box, which stayed 280 bytes throughout.

`serve` now routes before its future exists, and that future awaits each chain
in place rather than through another `async fn`; the chain, an unchecked
layer's continuation and panic recovery are started on the call, and recovery
boxes what it guards then, so a future that awaits it reserves a pointer. The
closure returns `serve`'s future rather than awaiting it, and `Service::call`
returns the box itself, so the request is routed, and every observer told,
when it is called rather than when it is first polled. The box holds 440
bytes, from 2208 in a Linux test build at rustc 1.97.1 at both feature sets,
and the future a caller holds is the box's 16-byte pointer. The request's
method, which an observer is handed on the response or the abandonment after
the chain consumed the request, widens it by nothing: one a description can
declare sits in a byte of the routing tag's padding, where the `HEAD` flag
was, and any other token, always refused 501, behind a pointer. The problem
policy an interceptor's refusal is rendered under widens it by 8, from 432,
since the refusal is rendered where its interceptor's future settles and
nowhere is the policy closer
([`errors.md`](errors.md#the-policy-over-the-problems-kynos-renders)). The
chain's own future holds the pointer in its interceptor arm and stays 24
bytes, the terminal arm's tag fitting in the pointer's niche; the 8 is the
tag the choice between a recovered and an unguarded chain needs once that
niche is spent. The pointer also rides down the chain in each `Next`, which
every interceptor's future holds until it runs it, so each interceptor's box
is 8 bytes wider too: `scenarios.layers_4` and `layers_8` measured 40 and 72
heap bytes more than before the policy, on one host, and every request 18
program instructions more, plus about 7 per interceptor. Holding the pointer
once in each interceptor's box, beside the future it settles, would need pin
projection, so `unsafe` or a new dependency; reading it from the request's
extensions at each level would trade those bytes for a lookup per
interceptor.
[`router/dispatch/tests.rs`](../crates/kynos/src/router/dispatch/tests.rs)
holds the box to under two requests everywhere and to its 440 on Linux, where
only the crate can name it.

**The endpoint's future holds one.** An endpoint splits the request before
its future exists, so that future owns the head and is the only one holding
it. It awaits its handler, through its own interceptors or recovery where it
has them, in place, and the builder itself is its chain's terminal, so nothing
the chain borrows is built per request. `Handler::call` is lent the head and
handed the body, and lends the head on to each extractor; a body extractor's
`FromRequest::from_request` takes the same pair rather than a request rebuilt
for it. A handler taking nothing boxes 320 bytes, from 536 when
`Endpoint::call` and the handler each kept a request of their own, and 808
before that; one taking a JSON body boxes 584, from 576 before the handler
kept the head it lent the body extractor, to render that extractor's
rejection under the policy `Router::problems` installs
([`errors.md`](errors.md#the-policy-over-the-problems-kynos-renders)), and from
632, 1528 and 1800 before that. What it holds past the head is the codec's
read: the body, its first frame, and the buffer later frames are joined into.
[`tests/alloc.rs`](../crates/kynos/tests/alloc.rs) holds the first to under
two requests everywhere and to its 320 on Linux, and the second to under
three, the read being just over one request wide, and to its 584. An endpoint
with interceptors of its own still keeps the head beside the request it
rebuilds for its chain, since `Next::run` takes a whole request; nothing
guards that width.

**The record of the matched route is kept as one insert.** `http::Extensions`
boxes every value it holds and offers no way to reserve or reuse its table, so
the record costs its own block, and the map's box and table on a request that
carries no extension yet. A request from the server already carries
`Connection`, so there only the record's block is the router's. Avoiding it
means resolving on first read, which the decision on the origin above refuses.

**A path's first 405 allocates once more than its later ones, and that is
`bytes`, not Kynos.** The `Allow` value is built once per path at
[`Router::build`](../crates/kynos/src/router/build.rs) with
`HeaderValue::from_str`, which copies into a `Vec`-backed `Bytes`. The first
clone of such a `Bytes` promotes it by boxing a shared header, and every later
clone is a reference count. So the one-time block is per path rather than per
process, and nothing lazy in the router causes it. A plain `OPTIONS` a
`QUERY` path answers clones its `Allow` and its `Accept-Query` the same way.

**A `QUERY` naming an `Accept-Query` boxes its endpoint's future once more.**
The 415 for an unsupported media type gains the field at the endpoint's
terminal, so the router's interceptors see it as they see the 415, and the
terminal awaits the endpoint inside a box of its own to do it: one block per
request on such an operation, by construction and unmeasured, since no
[`kynos-profile`](../crates/kynos-profile/) row serves a `QUERY`. Every other
operation pays a branch. The body extractor marks that 415 in the response's
extensions, which allocates the map on a response that carries no extension
yet; only a refusal pays it. Adding the field after the chain would cost no
box and would hide it from the router's and its groups' interceptors.

**One suspect is off the list rather than unconvicted.** The body wrapper that
reports a disconnect was the third name here, and erasing a body is none of the
seven: the request body is built before the counted region opens, and the
response a `204` sends is `Body::empty()`, which erases a zero-sized type, so
`Box::pin` never reaches the allocator. What erasure costs where it is not free
is what the erasure row above records — nothing for an empty body, one
allocation for a body carrying bytes — held as an equality rather than as a
ceiling, because a count under either would mean the boxing had stopped
happening. The cost the entry predicted is real one step further out, on the
server path, where `Body::from_incoming` erases a `hyper::body::Incoming` that
is not zero-sized.

The ceilings are recorded rather than the zero because
[Thresholds](#thresholds) asks for the first measurement rather than the hoped
figure, and because a requirement asserting a zero the path does not deliver
fails on every run and gets deleted. The gap is decided rather than open, so a
ceiling falls only when one of the blocks above stops being kept, and raising
one is a change to this document.

The scope is narrower than the path, and deliberately: the requirement is
written against routes of at most three parameters with no static/dynamic
sibling overlap, because of what the pinned router actually guarantees.
[`routing.md`](routing.md) records the two cases and why they are reachable
through ordinary REST shapes. Widening the scope later is a measurement, not a
rewrite.

## Extraction

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| reliability | No extractor panics on any input | `cargo-fuzz` targets in [`fuzz/`](../fuzz/), one per hand-written parser of untrusted input, each asserting no panic and a round trip or an independent oracle where one exists; [`fuzz.yml`](../.github/workflows/fuzz.yml) searches each nightly, and [`full.yml`](../.github/workflows/full.yml) replays the committed [`fuzz/corpus/`](../fuzz/corpus/) | `enforced` for Kynos's own parsers of client input, each header field and body framing a client controls having a target: a committed input that panics or breaks its oracle fails the release, and a new one found by the search fails the nightly job, which no merge waits on, and lands as a bug fix whose input joins the corpus ([`testing.md`](testing.md#fuzzing) gives the reason the search gates nothing). A codec whose parser is a dependency's (`serde_json`, `serde_html_form`, `multer`'s part framing, `prost`) is not fuzzed here, though what Kynos builds on one is, such as the strict JSON reader over `serde_json`. [`testing.md`](testing.md#fuzzing) lists them |
| security | Header count and header-list size are bounded by default | The driver is configured from [`Http1Config`](../crates/kynos/src/server/protocol/http1.rs) and [`Http2Config`](../crates/kynos/src/server/protocol/http2.rs) on every connection; [`server/tests.rs`](../crates/kynos/src/server/tests.rs) asserts over a real socket that a head at the default and at a configured HTTP/1 header count is served and one field more is answered 431, and that an HTTP/2 header list past the default and past a configured size is answered 431 on its stream | `enforced` |
| security | Every buffered request body is capped by default, the cap is declared wherever a body is read, and a mounted limit replaces it per operation | [`tests/limits.rs`](../crates/kynos/tests/limits.rs) asserting a 2 MiB default refuses at default+1 counted and declared, accepts at the default, declares its 413 only on operations reading a body, is raised past itself by a `BodySize` on one operation, and holds for multipart, where a text part is also refused past `TEXT_PART_LIMIT` under any body limit, its `about:blank` 413 still declared beside a named limit's, and a closed form refuses an undeclared part before reading it; a mounted limit asserted at limit+1 and refused from a declared length before the body is read, and, at router, group and endpoint scope, declaring its 413 and its deadline's 408 only on operations reading a body while leaving an operation reading none, and every fallback, unrefused under any declared length, and `Decompression`, whose limit is the route's, held to the same: declaring its 400, 413 and 415 only on operations reading a body and leaving a head-only operation and every fallback to ignore a coding it cannot decode; [`tests/interceptors.rs`](../crates/kynos/tests/interceptors.rs) asserting, at router, group, merged-router and endpoint scope, that an interceptor covering bodies above one that may read the body covers, runs on and declares on every operation and fallback beneath it, and above one that reads only the head or below one that reads the body covers only the operations whose handler reads one, and above one that may read the body but is itself left off a fallback leaves that fallback alone, with [`tests/assets.rs`](../crates/kynos/tests/assets.rs) and [`tests/docs.rs`](../crates/kynos/tests/docs.rs) holding the asset and docs routes uncovered; [`json_lines/tests.rs`](../crates/kynos/src/extract/body/json_lines/tests.rs) bounding a streamed body as a whole, counted, cut mid-frame and declared, and `read_all` with it | `enforced`; `planned` for the allocation bound |
| security | Per-IP connection caps | — | `absent`, and recorded below and in [`middleware.md`](middleware.md#what-bounds-a-request-before-an-interceptor-runs): a connection is counted before any header is read, and `Router::trusted_proxies` applies only after routing. A per-IP request rate, `RateLimit` keyed `ByClientAddress`, is the supported bound |
| correctness | Every Rust type expressible as a handler input has a valid JSON Schema projection | Property test over a macro fixture set, validated against 3.1 and 3.2 validators | `planned` |
| dx | Every rejection produces an error naming the field and the fix | `trybuild` UI tests, plus [`error/rejection/tests.rs`](../crates/kynos/src/error/rejection/tests.rs) counting every variant and asserting each renders a sentence rather than a debug dump | `enforced` for the counting; `planned` for the snapshots |
| correctness | The type, title and members the policy `Router::problems` installs are sent on every problem whose response declares them, and declared on every response whose problem sends them | [`tests/problem_policy.rs`](../crates/kynos/tests/problem_policy.rs) validating each refusal's body with `assert_conformance` against the schema narrowing its `type` and requiring the members; an identity read from the origin and status alone, which is all the description knows; a hidden `IntoResponse` and `Responses` pair, and a hidden `ShortCircuit` pair, that a type overrides both halves of or neither | `enforced` for extractor and guard rejections, an interceptor's `Reads` 400, an asset endpoint's 416, the router's fallbacks, a CORS preflight's 405 and 501, every refusal an interceptor Kynos ships answers with, and a recovered panic's 500; `absent` for a returned rejection, a ranged `Delivery`'s 416 and an application's own `Short`, which are sent and declared as without a policy, each for the reason [`errors.md`](errors.md#the-policy-over-the-problems-kynos-renders) records |
| security | A credential is read from the field its scheme declared, and from no other | `Carries` is emitted by the same derive as `describe`, so the two are one text; [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) drives a derived API-key carrier to 200, 401 and 403 over a live service | `enforced` |
| security | An authenticator receives its credential from the carrier its scheme's description was written from, and a malformed one is never treated as absence | Structural: `Authenticator::authenticate` receives `Presented<S::Presented>`, which `Carries::present` alone builds; [`carrier/tests.rs`](../crates/kynos/src/security/carrier/tests.rs) classifies every malformed field by its reason, and [`security/auth/tests.rs`](../crates/kynos/src/security/auth/tests.rs) hands a malformed credential to the authenticator under `Auth` and `MaybeAuth` alike and absence only from an optional carrier | `enforced` for the credential; `absent` for the rest of the request head, which `Head` hands the authenticator by design, as [`security.md`](security.md#why-the-authenticator-sees-the-head) records |
| security | A header a carrier reads beside its credential is declared on every operation a guard naming the scheme covers, required only where every admitted request presents that credential | A derived `reads = T` writes `SecurityScheme::reads` and the carrier from one `T`; [`tests/derives.rs`](../crates/kynos/tests/derives.rs) reads the group only beside a presented credential and declares it, and [`security/auth/tests.rs`](../crates/kynos/src/security/auth/tests.rs) declares it required under `Auth`, `Scoped` and `AllOf` and optional under `MaybeAuth` and `AnyOf`. A hand-written `Carries` reading more than its credential is held to its own override | `enforced` for a derived carrier; `absent` for a hand-written one, which the type system cannot tie to its declaration |
| performance | An opt-in body codec's added allocations on an operation that mounts it are at most a recorded number, in both directions | [`tests/alloc_codecs.rs`](../crates/kynos/tests/alloc_codecs.rs), taking each codec against the same service's bodyless floor, its `Binary<OctetStream>` transport floor and its bodyless responding floor | `enforced` |
| performance | What mounting an opt-in payload codec costs a linked artifact is recorded and compared | `mise run cost:codecs` over [`cost/codec.rs`](../crates/kynos/cost/codec.rs), which mounts one operation each way per codec above a transport floor, with `.text` deltas against the committed [`cost/codec.tsv`](../crates/kynos/cost/codec.tsv) | `partial`: a release is refused only for numbers nobody recorded, never a pull request for a cost, and **no ceiling is set** — the figures in [`cost/codec.tsv`](../crates/kynos/cost/codec.tsv) are a first recorded measurement in the sense [Thresholds](#thresholds) requires, and none of them yet supports one |

**The codec row records numbers and sets no ceiling, and that is the threshold
decision rather than a deferral.** The figures are
[`cost/codec.tsv`](../crates/kynos/cost/codec.tsv)'s. [Thresholds](#thresholds) permits a
ceiling at a measured value, but a ceiling is only worth setting where the
quantity it guards is one this repository controls, and this one is mostly not:
each delta is the codec's code *and* its dependency's — `serde_json`,
`serde_html_form`, `multer`, `prost` (the application's own, which its
messages' derives name), `async-compression` — plus the payload type's
derives. A ceiling over that would fail on an upstream release that
grew `multer` and pass through a Kynos extractor that doubled, which is the
gate-that-cannot-fail-honestly [`performance.md`](performance.md#the-boundary)
refuses. What the committed table buys instead is a drift column: the same
figure re-measured by the same toolchain, so a change in Kynos's half shows up
as movement rather than as a verdict nobody can attribute.

**`compression` is the row where that reservation is the finding.** Its delta
is an order of magnitude above every other and is three whole compression
libraries — the gzip, brotli and zstd backends `async-compression` pulls —
rather than the interceptor over them. Read beside
[`cost/binary.tsv`](../crates/kynos/cost/binary.tsv)'s `compression` row, which
is what the flag costs a program that never mounts it, the pair
says what neither says alone.

**The default body cap lives in the extractor, not in an interceptor.** Every
extractor that holds a body in memory reads it under
`extract::body::limit::DEFAULT_LIMIT`, 2 MiB, the figure axum also ships, and refuses
past it with `BodyRejection::TooLarge`: a declared `Content-Length` from the
head, a length-less body on the frame that passes it. Multipart bounds its
whole stream through multer's own count, and a streamed JSON body bounds the
whole body too, though it holds one record at a time: a client could otherwise
send records under the limit without end, and `read_all` would collect every
one. `Records` refuses a declared length from the head at extraction, and frames
only a length-less body's first `limit` bytes, so its 413 replaces the record
the limit cuts wherever the frames split, after every record before it.

**A streamed request body gets no default total deadline.** With the byte
bound, a streamed body is bounded exactly as a buffered one is: at most the
limit in octets, and at most the server's 30 s request-body idle timeout
between frames. A total deadline would bound both kinds or neither, since
nothing about framing makes a slow record cheaper to hold than a slow buffer,
and its default would be a figure no measurement under
[Thresholds](#thresholds) supports. The worst case stays a client sending one
octet just inside every idle gap, which the connection permits bound in number
and `BodySize::deadline` bounds in time for an operation that mounts it.

**Multipart bounds each part by its field, from Kynos's reading of its name.**
`FromMultipart::admit` decides a part from the name `disposition` read, before
any of its octets: the derive drops a part no field declares unread, refuses one
under `deny_unknown_fields` as a 422, and reads a declared one under its
element's `FromPart::LIMIT`. A `ParamValue` part is read under
`TEXT_PART_LIMIT`, 408 KiB, and past it is the 413; a `FilePart` or `Bytes` part
is bounded by the body alone. `multer`'s `allowed_fields` and per-field limits
would do the same work keyed by its own name scan, which is not quote-aware and
is why `disposition` exists, so a part could be admitted under one name and
read as another. The figure is not a measurement, and [Thresholds](#thresholds)
does not ask for one: it is a refusal bound, set where a parameter already
stands. A text part becomes its field through the `FromStr` a parameter does,
and a parameter arrives in a head a default HTTP/1 connection holds to the same
408 KiB, so a form field costs its parser no more than its parameter twin could.
It does not move with a `BodySize`: a large text value is a `Bytes` field the
handler parses. No part-count bound is set: an undeclared part is no longer
held, and a declared repeated field holds what the body limit lets it. A `BodySize`
covering an operation replaces the figure for it in either direction, and so
does `Decompression`, whose limit is the route's; each hands it on as a
crate-private request extension, so nothing that does not declare its own 413
can move the cap. One large upload is one `BodySize` on its own endpoint —
`routes![upload.intercept(..)]` for an attribute route — and needs no group.

This reverses an earlier decision that there would be no default, and the three
reasons it gave each fall to where the cap now sits. *It would add 413 to every
operation that never asked for one*: it adds 413 to every operation reading a
body, which every one of them can now produce, and to none that reads no body —
the description stays a promise kept, and the 413 is the price of a default
build that a chunked upload cannot run out of memory. *It would make a user's
own `BodySize` a `const` compile error against `CompatibleWith`*: that check
compares interceptors, and the cap is a rejection, so a `BodySize` mounts beside
it exactly as before. *It would buffer a length-less body, the streaming upload
the limit exists to leave alone*: the codecs that buffer already did, and the
one that streams, `Records`, is bounded in total and still streams.

What the placement costs is an ordering in the describe walk. The 413
`BodyRejection` declares is `about:blank`, and once a `BodySize` or
`Decompression` covers the operation a codec whose only bound is the body
limit never sends it: the extractor is handed no body past the limit it then
reads under. A union of the two would declare a branch the service cannot
answer with, and nothing in the description model retracts what a rejection
declared, so the router settles which interceptors cover an operation before
its arguments are described, and such an extractor beneath a limit declares no
413 of its own. A named problem type then stands alone. `MultipartForm` is
the exception: its part bounds, `TEXT_PART_LIMIT` among them, hold under any
body limit and refuse with the extractor's own 413, so it keeps that 413
declared beside the limit's.

**The per-IP row has no method, and that is the requirement.** In the common
deployment every connection arrives from the load balancer's address, so a cap
counted in-process is either meaningless or a self-inflicted outage. An honest
one needs the forwarded address, and the trusted-proxy policy that resolves it,
`Router::trusted_proxies`, applies after routing, while a connection is counted
before any header is read. `Server::proxy_protocol` names the client before
routing, but still after the connection is counted, since its header is read
under the permit accepting it took. A per-IP request rate is honest behind a proxy:
`RateLimit` keyed `ByClientAddress` counts against the address that policy
resolves.

## Middleware

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| correctness | Emitted document ⊇ observable responses | [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) checking live responses against the generated document across the owned-layer matrix, in both directions | `partial`: statuses and bodies are held both ways, but a header is checked only as declared-required ⊆ sent, so a response header the document never declares is not reported ([`TestClient::assert_conformance`](../crates/kynos/src/test/mod.rs)) |
| correctness | A short circuit's description declares the body it sends, and declares none only where it sends none | `every_short_circuit_declares_the_content_it_sends` in [`tests/interceptors.rs`](../crates/kynos/tests/interceptors.rs) driving every constructible implementation against `every_short_circuit_kynos_ships_is_accounted_for`'s set, plus the declaration-of-none check in [`test/conformance.rs`](../crates/kynos/src/test/conformance.rs) that [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) runs over a live exchange | `enforced` |
| correctness | Two interceptors covering one operation never add one response header or answer with one status | `CompatibleWith` forced at every mount site, with a `trybuild` case per scope in [`tests/ui/antipattern/`](../crates/kynos/tests/ui/antipattern/) and a pass control for each, and `RouterError::InterceptorsCollide` at build for the pairs no type holds, over [`tests/collisions.rs`](../crates/kynos/tests/collisions.rs) | `enforced` for what the two sides declare; the two rows below are where a declaration is missing |
| correctness | The check does not depend on the order the scopes were written in | `endpoint_interceptor_then_router_interceptor_collide` and `group_interceptor_then_router_interceptor_collide` mount a scope *before* the interceptor that conflicts with it, which is the order that used to compile; for what a group's operations hold, which its type leaves out, `a_group_interceptor_after_a_mount_is_compared_against_it` and `a_router_interceptor_is_compared_against_what_a_group_holds` in [`tests/collisions.rs`](../crates/kynos/tests/collisions.rs) refuse both orders at build | `enforced`, at compile time where both types meet and at build where a group's type left one out; this row is why the one above is not a restatement |
| correctness | An interceptor scoped to methods runs on, and is declared on, only the operations whose method it names, with an undeclared `HEAD` covered exactly when `GET` is | `a_method_scoped_interceptor_runs_only_on_the_methods_it_names`, `an_undeclared_head_is_covered_exactly_when_get_is` and `a_method_scoped_interceptor_is_declared_only_on_the_methods_it_names` in [`tests/interceptors.rs`](../crates/kynos/tests/interceptors.rs); the `guard_first` point recounted per operation in `router/group/tests.rs` | `enforced` |
| correctness | Two scoped interceptors are compared for a collision only where their methods overlap, since disjoint methods cover no operation in common | the passing and `compile_fail` doctests on `Group::intercept_when`; `interceptors_scoped_to_disjoint_methods_never_meet_on_an_operation` in [`tests/interceptors.rs`](../crates/kynos/tests/interceptors.rs); `two_sets_overlap_exactly_where_they_share_a_method` in `router/group/tests.rs` | `enforced` at compile time, by method set rather than by mounted operation: overlapping sets collide even where no operation declares a shared method ([`middleware.md`](middleware.md#the-order-a-chain-runs-in)) |
| correctness | An interceptor attaches exactly the header group it declared, and that group writes only the names it declared | `with_headers` on `Continued<()>` alone, pinned by `interceptor_attaches_an_undeclared_header`; the encode-subset `debug_assert` in the one writer, pinned by `a_group_encoding_an_undeclared_field_is_refused` | `enforced` in debug; the assert is compiled out of release |
| correctness | An interceptor's described response headers land on the responses its `ADDS_ON` names, including those declared after it is described, and never on the 500 of a panic recovered around it | `an_interceptors_response_header_is_declared_where_a_consumer_resolves_it`, `an_interceptor_adding_on_every_response_is_declared_on_each_one` and `an_interceptor_adding_on_problems_is_declared_on_problem_responses_alone` in [`tests/description.rs`](../crates/kynos/tests/description.rs), over an operation whose 408 and 500 are declared after the interceptor; the `a_placement_*` tests there for the router's, an endpoint's and both recoveries, an endpoint's guard a `guard_first` runs ahead, and a 500 the operation also declares | `enforced` for where the declaration is filed and for the recovered 500; `by-design` that `Every` and `Problems` are otherwise the author's claim, which the framework does not narrow to the responses that pass through the interceptor ([`middleware.md`](middleware.md#declaring-is-not-describing)) |
| correctness | A `Stamp`'s group reaches every response beneath it, replacing a value the chain set, and is described as its value on every response a covered operation declares, a shared Kynos refusal's included, but the 500 of a panic recovered around it | `a_stamp_reaches_every_response_beneath_it`, `what_is_answered_outside_a_stamp_goes_without_it`, `a_stamped_group_is_described_on_every_response_as_its_value` and `a_refusal_shared_beyond_a_stamp_is_named_apart` in [`tests/middleware.rs`](../crates/kynos/tests/middleware.rs); `a_placement_leaves_the_500_a_recovery_around_it_answers`, `a_placement_reaches_the_500_an_endpoint_inside_it_recovers` and `a_placement_declares_a_500_a_recovery_shares_as_optional`, `an_interceptor_adding_on_every_response_or_problems_files_on_a_ref_every_referrer_shares` and `a_ref_an_uncovered_operation_shares_is_copied_where_the_header_rides` in [`tests/description.rs`](../crates/kynos/tests/description.rs) | `enforced` beneath it, on a response the application declares by `$ref` included; `by-design` that an interceptor mounted outside it answers without the group, which `Placement::Every` overstates ([`middleware.md`](middleware.md#stamped-headers)) |
| performance | A `Stamp` encodes its group once, where it is constructed, and never per response | `a_stamp_encodes_its_group_once` in [`tests/middleware.rs`](../crates/kynos/tests/middleware.rs), counting encodes across requests; the per-request insert is the profile's `interceptors.stamp` row | `enforced` |
| correctness | An endpoint-scoped interceptor reaching a router through an `Endpoints` collection is checked | [`tests/collisions.rs`](../crates/kynos/tests/collisions.rs), against a router's and a group's interceptor, a method-scoped one included, each beside its control | `enforced` at build rather than at compile time, as `RouterError::InterceptorsCollide` ([`middleware.md`](middleware.md#what-the-compile-time-check-cannot-see)): a collection filled with `push` erases what its members carry, so the router compares what each `EndpointBuilder` declares as it is built. An `Endpoint` written by hand declares nothing it holds |
| correctness | Two interceptors covering one operation never write one response header when either writes it from a short circuit | — | `by-design`, and recorded in [`middleware.md`](middleware.md#what-the-framework-computes-and-what-it-does-not): a `Short` response's headers are in no `const`, so `Retry-After` written from a 429 is compared against nothing. A `HEADERS` const on `ShortCircuit` is what would close it, and on a `ShortCircuit` written by hand beside its own `IntoResponse` it would be a declaration beside the behaviour — the `contribution` method the design refuses. Unreachable with what Kynos ships: only one short circuit answers a request |
| correctness | Contribution composition is order-sensitive and deterministic | Permuted stacks produce differing, stable documents | `planned` for the *document*; the composition **check** is no longer order-sensitive, which is the order-insensitivity row above |
| reliability | `Opaque` propagates to every affected operation and omits none | Unit test over a synthetic router tree | `planned` |
| performance | Added allocations = 1 per layer, held as an equality, and the dispatch future ≤ 16 bytes at any depth | [`tests/alloc.rs`](../crates/kynos/tests/alloc.rs), counting one request through a no-op interceptor stack at depth 0/4/8 and reporting the marginal cost of a layer, plus a `size_of` ratchet on the future a driver holds | `enforced` |
| performance | Per-layer added p99 ≤ TBD | `criterion` at stack depth 0/4/8 with a regression gate | `kynos-bench` |
| performance | Compression's added allocations never fall as the body grows, and grow by no more than the 8 KiB reads the encoder's drain adds between one non-empty body size and the next; encoding a body the encoder engages on costs strictly more than declining to, with the empty body the baseline of that relation rather than a rung of the first; and what declining costs is a recorded constant rather than a held one | [`tests/alloc_codecs.rs`](../crates/kynos/tests/alloc_codecs.rs), over gzip, brotli and zstd at 0/1 KiB/16 KiB/256 KiB, engaged and not by `Accept-Encoding` on one mounted service | `enforced` |
| reliability | Response encoders resident at once are bounded: at most one per runtime worker for a collected body up to 1 MiB, which is encoded in the poll that starts it, and otherwise one per response in flight, which `Concurrency` bounds where mounted outside `Compression`; [`middleware.md`](middleware.md) records each coding's resident figure and the sizing rule | [`compression/tests.rs`](../crates/kynos/src/middleware/compression/tests.rs)'s `an_encode_yields_between_reads_only_past_the_threshold`, holding an encode up to 1 MiB to one poll; the resident figures are a measurement on one host | `enforced` for the one-poll bound; `by-design` for a cap of the encoder's own, refused in `middleware.md` since it would fall back to identity at peak load and `Concurrency` already bounds the responses; `kynos-bench` for peak resident memory under concurrent encodes ([getkono/kynos-bench#121](https://github.com/getkono/kynos-bench/issues/121)) |
| correctness | A stored response is never served to a request its stored `Vary` does not select | [`middleware/cache/tests.rs`](../crates/kynos/src/middleware/cache/tests.rs) over the selection rules, plus [`tests/cache.rs`](../crates/kynos/tests/cache.rs) over a live sequence | `enforced` |
| correctness | A response that stated no freshness is never reused | [`tests/cache.rs`](../crates/kynos/tests/cache.rs) counting handler calls across three requests | `enforced` |
| correctness | A timeout answers a status the specification defines for an origin server | [`tests/limits.rs`](../crates/kynos/tests/limits.rs) over a live handler past its budget, and [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) against the emitted document | `enforced` |
| reliability | A streamed response body is bounded in time, both between frames and in total | [`tests/limits.rs`](../crates/kynos/tests/limits.rs) over a stalled stream, a steady one as the control, and a deadline ending a stream that is still producing | `enforced` |
| correctness | An event stream is sent with `Cache-Control: no-cache` and `X-Accel-Buffering: no`, and its 200 declares both | [`tests/sse.rs`](../crates/kynos/tests/sse.rs) over a real socket, against a header group replacing the first, and [`tests/description.rs`](../crates/kynos/tests/description.rs) against the emitted document | `enforced` |
| correctness | A Server-Sent Events keep-alive restarts an idle body timer rather than being invisible to it | [`tests/limits.rs`](../crates/kynos/tests/limits.rs) over an event stream whose only frames are keep-alives | `enforced` |
| security | A credential-bearing header is recorded as present and never by value | [`middleware/trace/tests.rs`](../crates/kynos/src/middleware/trace/tests.rs)'s `every_redacted_header_is_recorded_without_its_value` sweeping the whole `REDACTED` list, with a control asserting an ordinary header still records its value | `enforced` |
| security | A `__Host-` or `__Secure-` cookie carries what its prefix promises, or does not render | [`response/cookie/tests.rs`](../crates/kynos/src/response/cookie/tests.rs) over both prefixes, the wrong case, and each refusal with a control | `enforced` |
| correctness | A preflight permitting any header still names `authorization`, which no wildcard covers | [`cors/preflight/tests.rs`](../crates/kynos/src/middleware/cors/preflight/tests.rs) over the credentialed and uncredentialed answers | `enforced` |
| correctness | A 304 is minted only from a 200, never from another 2xx | [`tests/cache.rs`](../crates/kynos/tests/cache.rs) over a 204 carrying a matching validator | `enforced` |
| correctness | An `If-None-Match` on an unsafe method answers 412 rather than being ignored | — | `absent`, and recorded in [`middleware.md`](middleware.md): 412 is a status `NotModified` does not declare, and widening `Short` would add it to every covered operation |
| correctness | A non-error response to an unsafe method drops what was stored for that target | [`tests/cache.rs`](../crates/kynos/tests/cache.rs) over a live store-then-write-then-read sequence, with a control asserting a refused write drops nothing, plus a unit case over the status classes section 4.4 defines | `enforced` |
| security | A rate limit keyed on the caller is built only inside the guard it reads, or with a named key for the requests no guard admitted, and an admitted caller never shares a bucket with them | [`tests/rate_limit.rs`](../crates/kynos/tests/rate_limit.rs)'s `a_principal_keyed_limit_no_guard_runs_ahead_of_is_refused` over a missing and a late `guard_first`, another guard and none, `an_endpoints_own_principal_keyed_limit_needs_a_scope_running_the_guard_first`, and the controls in `a_principal_keyed_limit_builds_inside_its_guard_or_with_otherwise`; [`rate_limit/tests.rs`](../crates/kynos/src/middleware/rate_limit/tests.rs)'s `no_closure_or_header_names_another_keys_bucket` | `enforced` |
| security | A forwarding field is believed only where the application named the hop that wrote it | [`http/forwarded/tests.rs`](../crates/kynos/src/http/forwarded/tests.rs) over the hop, address and network policies including a forged chain, plus [`tests/rate_limit.rs`](../crates/kynos/tests/rate_limit.rs) asserting an unconfigured service ignores a claimed address | `enforced` |
| security | An unsafe request a browser says came from another site is refused | [`csrf/tests.rs`](../crates/kynos/src/middleware/csrf/tests.rs) over every rule in order, including a trusted `Origin` admitted over `Sec-Fetch-Site: cross-site`, plus a live exchange in [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) | `enforced` |
| correctness | Content-coding negotiation follows section 12.5.3, including the wildcard form of an identity refusal | [`middleware/compression/`](../crates/kynos/src/middleware/compression/) over a table of every rule the section states | `enforced` |
| security | A response setting a cookie is never stored | [`middleware/cache/tests.rs`](../crates/kynos/src/middleware/cache/tests.rs)'s `every_refusal_has_a_case` over the whole `Unstorable` set, counted against its variants | `enforced` |
| correctness | A negotiated language is one the operation declares, and is stated on every response that negotiated one | [`response/language/tests.rs`](../crates/kynos/src/response/language/tests.rs) sweeping every range-and-tag pair over a closed alphabet against both RFC 4647 schemes transcribed independently, plus [`tests/description.rs`](../crates/kynos/tests/description.rs) for which statuses carry the field and [`tests/matrix.rs`](../crates/kynos/tests/matrix.rs) driving both arms against a live exchange | `enforced` |
| correctness | A language tag is well-formed, and is not checked for existence | [`response/language/tests.rs`](../crates/kynos/src/response/language/tests.rs)'s `a_tag_naming_no_real_language_is_still_well_formed` | `by-design`, and argued in [`architecture.md`](architecture.md): the IANA Language Subtag Registry is a database only sampling can verify, and serving `zz-Qaaa-QM` the default costs a client what a request for `ja` already costs it |
| dx | An offer discovered at run time can state its language, but cannot enumerate it | [`tests/description.rs`](../crates/kynos/tests/description.rs)'s `a_catalogue_no_const_can_name_still_declares_the_field_without_its_offer` | `partial`; `Languages::TAGS` is a `const` because `Describe` and `Responses` take no `self`, so a catalogue loaded from disk describes `Content-Language` as an unconstrained string. Closing this needs a second, weaker path in `Localized`, which would leave a reader unable to tell from a signature which one an operation used |
| correctness | Both ways a header group reaches the wire write the same fields | [`response/headers/tests.rs`](../crates/kynos/src/response/headers/tests.rs)'s `a_group_writes_the_same_fields_whichever_path_it_reaches_the_wire_by` asserting the two paths *agree*, rather than asserting each | `enforced` |
| correctness | A re-encoded response states the length it actually sends | [`tests/middleware.rs`](../crates/kynos/tests/middleware.rs) over a handler that set its own length, comparing the stated value against the bytes received | `enforced` |
| correctness | A response carrying a strong validator is never content-coded | [`tests/middleware.rs`](../crates/kynos/tests/middleware.rs)'s `partial` module, with the weakly tagged control differing in exactly the `W/` prefix | `enforced` |
| correctness | An encoded stream decodes to exactly what the handler produced | [`compression/streaming/tests.rs`](../crates/kynos/src/middleware/compression/streaming/tests.rs)'s `a_streamed_body_decodes_to_exactly_what_the_handler_produced` round-tripping a multi-frame body through both latency modes, and `interactive_sends_the_frames_as_they_arrive_and_throughput_does_not` and `interactive_costs_ratio` asserting the two modes differ in frame count and in size | `enforced` |
| correctness | A stored content coding carries a validator of its own, and a range is calculated over the octets that were sent | [`tests/assets.rs`](../crates/kynos/tests/assets.rs) over a fixture holding real `.br`, `.gz` and `.zst` siblings: two representations get two tags, a resume across them is refused, and a 304 answers per representation | `enforced` |
| correctness | A ranged representation is never held whole: a source is asked for a span and returns that span | [`response/range/source/tests.rs`](../crates/kynos/src/response/range/source/tests.rs), over a fake that records the widest span anything asked for | `enforced` |
| correctness | A ranged delivery answers 200, 206, 304, 412 and 416 where RFC 9110 sections 13 and 14 say each belongs, and evaluates the conditions in section 13.2.2's order before the range | [`tests/ranged.rs`](../crates/kynos/tests/ranged.rs) over a source that is not a filesystem | `enforced` |
| correctness | A ranged body never ends shorter than the `Content-Length` its head already sent: a source that stops making progress fails the stream instead | [`response/range/source/tests.rs`](../crates/kynos/src/response/range/source/tests.rs), over a source that answers a span with nothing, and one that answers it short and is asked again | `enforced` |
| correctness | A response that advertises `Accept-Ranges` is never content-coded | [`tests/middleware.rs`](../crates/kynos/tests/middleware.rs)'s `partial` for the rule and its control, and `ranged_assets` resuming an asset download against the tag it was served with | `enforced` |
| security | A compressed request body cannot cost more memory than the route's declared limit | [`tests/middleware.rs`](../crates/kynos/tests/middleware.rs)'s `decompression`, refusing a body that passes a limit on its encoded size and expands past the decoded one, with a control inside both bounds; [`decompression/tests.rs`](../crates/kynos/src/middleware/decompression/tests.rs) refusing a zstd frame whose header declares a window past 8 MB, with an 8 MB control on a 1 KiB route | `partial`: `enforced` for the decoded body, which the limit counts; the decoder's window is not counted, and is bounded by the coding instead — zstd's at RFC 9659's 8 MB, refused as malformed before it is allocated and never narrower, since section 3 has a decoder support it on any route; brotli's at RFC 7932's 16 MB, which the stream header declares and `brotli-decompressor` offers no knob to refuse before allocating; gzip's at 32 KB |
| correctness | Metadata describing a coded form does not outlive the decode | The same module, asserting `Content-Encoding`, `Content-Length` and `Content-Digest` as the handler receives them, with a control that carried no coding | `enforced` |

**The two decompression rows are one requirement seen twice.** RFC 9110 §8.4
makes the representation *the coded form*, so undoing the coding invalidates
every other statement about it — and a `Content-Length` that survived the decode
is both a lie and, since it is the number a naive cap would read, the mechanism
by which the first row would fail. That is also why
[`BodySize`](../crates/kynos/src/middleware/limits/body_size.rs) cannot be the
guard here: it measures the size an attacker sets freely. `Decompression`
declares 413 for that reason, so the two covering one operation are refused,
by the compiler or
[at build](middleware.md#what-the-compile-time-check-cannot-see).

**The `Accept-Ranges` row is a known limit as much as a guarantee, and the limit
is now smaller than it was.** It says a static asset under `Compression` ships
uncompressed, which is a bandwidth cost on exactly the files worth encoding —
but a set whose build pipeline writes `app.js.br` beside `app.js` serves the
encoded form itself, under a validator minted for those octets. What is left is
a set with no stored coding, and a handler minting its own strong tag. It is recorded here rather than left to the
interceptor's documentation because it is a deliberate trade against RFC 9110
§8.8.1 — one strong validator cannot name both the identity file and an encoded
one, and the encoder is downstream of where both the range and the tag are
decided. [`middleware.md`](middleware.md) carries the reasoning and the two
deployments that get the compression back.

The first row is the enforcement of [`middleware.md`](middleware.md), and it
runs: without it the soundness invariant would be an intention rather than a
guarantee. It has already earned its keep twice — see
[`testing.md`](testing.md#what-the-harness-found-on-its-first-run).

**A layer costs one heap allocation and no future width.** A static match costs
five allocations with no stack in front of it, nine behind four layers and
thirteen behind eight; the future a driver holds is the 16-byte pointer to the
box `Service::call` puts every request in, at every one of those depths and at
both feature sets that target is built at. The one
allocation is the object-safe form of `Interceptor` boxing the future it
returns, which is the price of a heterogeneous chain fitting in one slice. Both
figures are the measurement rather than the target, per
[Thresholds](#thresholds), and the relation beside them — that a layer costs the
same wherever it sits — is what survives a change to either. This row is where
the status of the split's counted half is read, rather than from the split
paragraph in [Status](#status).

**What that box holds is the interceptor's own future, and nothing else.**
The erasure decodes `Reads` and calls `intercept` before boxing, and
`Next::run` hands the request to the next layer when it is called rather than
when it is polled, so neither keeps a copy of the request beside the
interceptor's. A forwarding `async fn` interceptor boxes 376 bytes where it once
boxed 1,056, four requests and more. The built-ins that read the request before
the chain runs read it before building their future, which then holds what they
read and the rest of the chain: `SetCookies` boxes 80 bytes, `SecurityHeaders`
96, `Cors` 144, `RequestId` 208, `Compression` 376 and `Cache` 1,056, against
1,328 to 9,912 before. `Compression` boxes an encode apart, so an encoded
response pays one block more for gzip and zstd and a declined one carries no
encoder state; brotli's encode was boxed already. The dispatch future
`Service::call` boxes narrowed by the same mechanism, from 2,296 bytes to
1,944, and has narrowed further since ([Routing](#routing)).
Every width here is a Linux test build's at rustc 1.97.1;
[`middleware/tests.rs`](../crates/kynos/src/middleware/tests.rs) holds the
forwarding one and the four that only read the request as relations to the
width of a `Request`, and `Compression`'s under 1 KiB. `Cache`'s, which keeps
the request across its store's lookup, is held by no test. The
cost of eagerness is that what `intercept` does before returning its future now
runs when the layer outside it calls `Next::run`; recovery still covers it,
which [`tests/panics.rs`](../crates/kynos/tests/panics.rs) holds.

## Runtime

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| reliability | Graceful shutdown drains all in-flight requests with zero dropped responses | Integration tests in `crates/kynos/src/server/tests.rs` covering HTTP/1 drain, HTTP/2 stream drain, TLS handshake cancellation, a completed TLS handshake that then sends nothing, timeout exhaustion, a Unix domain socket listener shut down after serving, its socket file left to its caller, and a handler waiting on `Draining` woken by the drain; [`tests/sse.rs`](../crates/kynos/tests/sse.rs) over a real socket, for an event stream ended on shutdown ending when the drain begins, against one that holds the drain to its timeout | `enforced` |
| reliability | No connection is refused while a load balancer may still route to the server: through a configured deregistration delay after the first shutdown signal the server accepts and serves while `Readiness` reports not-ready and `Draining` stays unresolved, and the drain begins when the delay ends | Integration tests in `crates/kynos/src/server/tests.rs` covering a connection opened after the signal accepted and served not-ready and not draining, the drain following the delay, and a second signal forcing shutdown during it; a unit test over the lifecycle states pinning that `Deregistering` moves neither the `Draining` latch nor the accept loops' stop | `enforced`. A listener that stops accepting during the delay ending it is not exercised, since no test makes an accept fail terminally on cue |
| reliability | A server spawned through `BoundServer::spawn` stops gracefully through its `Running` handle: `shutdown` drains under the `shutdown_timeout` and resolves to `serve`'s result, dropping the handle begins the same shutdown without waiting, and a configured `Shutdown` trigger still begins it, or forces a drain the handle began, as it would alone | Integration tests in `crates/kynos/src/server/tests.rs` covering a request drained before `shutdown` resolves cleanly, the timeout reported for one that outlives it, a dropped handle closing the listener, a configured trigger stopping a server whose handle is held, a configured force ending a drain the handle began, and a failing trigger's error reaching the handle | `enforced`. A serving task that panics, or that the runtime cancels as it shuts down, is not exercised: `serve` has no panic a test can cause, and a cancelled task needs a second runtime awaiting the handle |
| reliability | Backpressure is bounded by default at the connection, not at the handler: at most 10,000 open connections (`Server::DEFAULT_MAX_CONNECTIONS`), at most 200 concurrent HTTP/2 streams on each, a 30 s header-read timeout counted from accept, a 10 s TLS handshake timeout, and 30 s between request-body frames. A handler's runtime and the number of requests in flight have no default bound; `Timeout` and `Concurrency` bound them where mounted, as [`middleware.md`](middleware.md#what-bounds-a-request-before-an-interceptor-runs)'s table records | [`server/tests.rs`](../crates/kynos/src/server/tests.rs) reading the 10,000 cap off a new server and the 200 streams off `Http2Config::default()`, holding the next socket unaccepted at a cap of one, and closing a silent connection at the header-read timeout; [`tests/connection_adversarial.rs`](../crates/kynos/tests/connection_adversarial.rs) letting go of a client that never starts its TLS handshake, at a set handshake timeout; the request-body gap as the 408 row below holds it; [`tests/limits.rs`](../crates/kynos/tests/limits.rs) for the opt-in `Concurrency` only, shedding a request past its cap with 503 rather than queueing it; a load test at 2× capacity for the memory bound | `enforced` for the connection cap, the stream cap and the header-read and body-gap timeouts; `partial` for the TLS handshake timeout, whose expiry is held at a set value and whose 10 s default no test reads; `absent` for a default handler deadline and a default in-flight bound, so with default settings a slow handler is never timed out and in-flight requests are bounded only by connections × streams, 2,000,000 over HTTP/2; `kynos-bench` for the load test ([getkono/kynos-bench#107](https://github.com/getkono/kynos-bench/issues/107)) |
| reliability | Connections arriving past the connection cap queue in the kernel up to its own ceiling by default, not a fixed 128, and the backlog of every socket the server binds is configurable | [`server/tests.rs`](../crates/kynos/src/server/tests.rs) over loopback sockets nothing accepts from: a bound address and an accept shard each given a backlog of two complete exactly three connections before the kernel drops the next SYN; the default read off a new server | `enforced` on Linux for a set backlog; the default reaching the kernel's ceiling is not exercised, since it would take `somaxconn` plus one sockets, and other kernels' queue arithmetic is not pinned |
| reliability | A peer that vanishes without a FIN or RST releases its connection permit and buffers within a bounded time, by default | [`server/tests.rs`](../crates/kynos/src/server/tests.rs) over real sockets: an HTTP/2 peer that never acknowledges a PING is pinged and then disconnected, and a socket the server accepted carries the configured TCP keepalive and `TCP_USER_TIMEOUT` as the kernel reads them back. The defaults — a PING after 30 s of silence with 20 s to answer, TCP probes after 60 s idle every 15 s, and a 195 s user timeout — release an HTTP/2 connection within 50 s, any connection with nothing in flight within 195 s at Linux's nine probes, and one whose sent data the peer stopped acknowledging within 195 s | `enforced` for HTTP/2 and for an idle connection; `enforced` for an HTTP/1 peer lost mid-response on Linux, Android, Fuchsia and Cygwin; `absent` for that peer elsewhere, where no `TCP_USER_TIMEOUT` exists and only retransmission timeouts bound it, because the kernel sends no probe while data is unacknowledged |
| security | Under `Server::proxy_protocol`, a PROXY protocol header names the client only on a connection from a peer its `TrustedProxies` believes, is required on every such connection, and is read before TLS within the first-head deadline; a missing or malformed one closes the connection unanswered | [`server/tests.rs`](../crates/kynos/src/server/tests.rs) over real sockets: a version 1 and a version 2 header name the peer a handler reads, also ahead of a TLS handshake; `LOCAL` and `UNKNOWN` leave the socket's peer; a trusted peer sending no header or a malformed one is closed unanswered, and a silent one at the first-head deadline; an untrusted peer is served without one, its header answered 400. The reader's admissions and refusals are tabled there against the specification, and the `proxy_protocol` fuzz target holds it to deciding at a header's last byte whatever the read boundaries ([`testing.md`](testing.md#fuzzing)) | `enforced`; `absent` on a Unix domain socket listener and `serve_io`, which read no header |
| performance | A returning TLS client resumes its session rather than paying a full handshake, by default, whatever the number of other clients | [`server/tests.rs`](../crates/kynos/src/server/tests.rs) over real sockets, with `HandshakeKind` read from the client: resumption over TLS 1.3 and 1.2 under the default stateless tickets, a ticketed session still resumed after three hundred other clients (rustls's own 256-entry cache evicted it), the bounded cache evicting past its capacity, `Disabled` paying a full handshake every time, and a resumed mutual-TLS session keeping its client certificate. Across replicas, under `SharedTickets`: two listeners given one ticket secret each resuming a session the other issued, client certificate included, and a third given another secret paying a full handshake | `enforced`; the CPU a resumption saves, and the resumption rate across a fleet, are `kynos-bench` |
| reliability | A request body that stalls is bounded by default, and answered with the 408 its operation declares, carrying what the interceptors add | [`tests/connection_adversarial.rs`](../crates/kynos/tests/connection_adversarial.rs) over a real HTTP/1 socket, through a router whose `RequestId` adds a header and whose document is read for the 408; [`server/tests.rs`](../crates/kynos/src/server/tests.rs) over real sockets, HTTP/1 and HTTP/2, answering a stall through the extractors' mapping on a bare service; [`tests/conformance.rs`](../crates/kynos/tests/conformance.rs) exercising the 408 through `TestClient` | `enforced`; HTTP/2 through a router is unpinned |
| correctness | The stall's 408 is declared exactly where the server's timer can send it, and never rewrites a 408 the operation declares itself | `a_timer_disagreeing_with_the_declared_stall_is_refused` and `a_server_with_no_timer_refuses_a_service_declaring_the_stall` in [`server/tests.rs`](../crates/kynos/src/server/tests.rs), through `prepare` and `serve_io`; `a_408_the_operation_declares_keeps_its_description_and_place_beside_the_stall`, `a_router_declaring_no_stall_leaves_every_408_to_the_application`, `an_optional_body_declares_the_stall_as_the_router_says` and `a_hand_written_extractor_declares_the_stall_through_read_request_body` in [`tests/description.rs`](../crates/kynos/tests/description.rs) | `enforced` for a server; `absent` for `TestClient`, whose timer is checked against no declaration, since a test may hold the stall to a timer its server does not run |
| reliability | On Unix, a soft open-file limit below what the connection cap needs is raised at startup as far as the hard limit, to the cap plus one per listener and 128 to spare, and a limit still short is warned of, naming the limit and what the cap needs | [`server/tests.rs`](../crates/kynos/src/server/tests.rs): the raise decided over soft and hard limits, unlimited ones included; `prepare` under a lowered soft limit raising it to exactly what the cap needs and warning of nothing; and under a lowered hard limit raising the soft limit to it and warning with both numbers | `enforced` on Linux; macOS, whose `setrlimit` refuses a soft limit past `OPEN_MAX` even under an unlimited hard one, warns rather than raising for a cap past about 10,100 |
| reliability | HTTP/2 request-body flow control is released as the body is read, not as frames arrive, so a reader that stops reading closes the peer's window | An HTTP/2 exchange in [`server/tests.rs`](../crates/kynos/src/server/tests.rs) sending a body past the stream window to a handler that stops reading, asserting the client's send capacity falls to zero and stays there | `planned`; hyper 1.12 releases a DATA frame's capacity in the `Incoming::poll_frame` that yields it, and the server's body-gap wrapper polls only when read |
| reliability | A streamed request body is decoded as it arrives rather than after it has been collected | [`extract/body/json_lines/tests.rs`](../crates/kynos/src/extract/body/json_lines/tests.rs) reading a body delivered one frame per byte, and every frame boundary of a fixed body | `enforced` for a body declaring a `Content-Length`; `by-design` under `BodySize` for a chunked one |
| performance | Syscalls per request ≤ 3 for `plaintext` on a kept-alive HTTP/1.1 connection, under either tokio runtime flavour: one `epoll_wait`, one `recvfrom` and one `writev`, the count hyper alone and axum 0.8 pay on the same path | A ptrace summary in `strace -c -f`'s shape over 200 and then 5,200 sequential requests on one connection, differenced so that start-up and shutdown cancel; counted on Linux 7.2 at master@56ebc0f6 under the current-thread and multi-thread runtimes, with Kynos 0.1.0, hyper's auto builder and axum 0.8 each counting the same | `kynos-bench` for asserting this ceiling on `plaintext`, which needs the harness to build Kynos from a revision ([getkono/kynos-bench#87](https://github.com/getkono/kynos-bench/issues/87)); the ceiling is the count above, and no other scenario carries one |
| performance | Idle memory per connection ≤ TBD at 100k connections | Nightly load test measuring RSS delta | `kynos-bench` |
| performance | The per-connection state Kynos itself holds inline stays within its recorded ceilings | [`extract/connection/tests.rs`](../crates/kynos/src/extract/connection/tests.rs), asserting `Connection` one pointer wide, narrower than `Inner`, and shared rather than copied on clone, `Inner` ≤ 192 from a measured 176 and `TlsIdentity` ≤ 128 from a measured 72; and [`server/tests.rs`](../crates/kynos/src/server/tests.rs), asserting the configuration cloned per accepted socket — `Http1Config` ≤ 64 from 40, `Http2Config` ≤ 128 from 96, `TransportConfig` ≤ 256 from 200. Every reading is a `size_of`, so what a certificate chain or a server name points at is counted by none of them | `enforced` for the ceilings; the relation to the smallest transport buffer is prose in the same doc comments, since it cannot fail while a ceiling holds |
| compatibility | The I/O bound on `Server::serve_io` is the only public item naming a tokio type; a pre-bound listener is taken as the standard library's | `mise run api:check`, refusing a `tokio` path in any listed item but the one the `tokio` bullet of [`architecture.md`](architecture.md#what-an-upstream-fix-may-change)'s Public dependencies list names | `enforced` |
| compatibility | Every `tokio` mention in a published crate outside `crates/kynos/src/server/` appears in the allowance table in [`architecture.md`](architecture.md#runtime-policy), and the table has exactly seven rows | `mise run containment:check`, which reads the table rather than restating it, over source stripped of comments, string literals and `#[cfg(test)]` modules | `enforced` |

The last two rows are the enforcement of the tokio-only policy in
[`architecture.md`](architecture.md#runtime-policy). There is no runtime
abstraction trait to keep private, so what CI has to check is the opposite:
that direct tokio use stays where it is allowed, and that it reaches users only
through the one `serve_io` bound it is meant to.

The `size_of` row and the idle-memory row above it are two requirements, not one
measured twice. A `size_of` reads what a type holds inline and nothing a pointer
in it reaches, so it cannot see a peer certificate chain, a connection task's
future or hyper's own buffers; resident memory at 100k connections sees all of
them and no individual type. That is the split
[`performance.md`](performance.md#the-boundary) draws for the per-connection
shape, which owes a size guard here and sends resident memory at scale to
`kynos-bench`. Neither row's status may be read off the other's.

The containment row is written against the enumerated table in
[`architecture.md`](architecture.md#runtime-policy) rather than against
`server/` alone, which is checkable in this repository's exhaustiveness idiom:
an eighth site fails the build. A count asserted only in prose is a count
nobody is holding.

The HTTP/2 flow-control row was once `blocked-on-dependency`, on the reading
that hyper releases receive capacity as frames arrive. It does not: `h2` buffers
a stream's DATA unreleased until `Incoming::poll_frame` hands a frame over,
and only then does hyper call `release_capacity` for it. A reader that stops
reading therefore closes its stream window, and what a peer can park unread
on one connection is the connection window, not 200 stream windows: 1 MiB at
the defaults, which is the HTTP/2 heads row of the table below, and up to the
16 MiB hyper's BDP estimate grows both windows to under
`Http2FlowControl::Adaptive`.

What poll-time release leaves open is the gap between a frame being polled and
its bytes being done with, and that gap is the reader's own buffer, which the
window was never going to bound:

- A buffering extractor collects the whole body before the handler runs, so
  release on consumption would release nothing sooner. Its bound is its limit,
  2 MiB by default, which is the last row of the table below; lowering
  `Http2Config`'s windows leaves it untouched.
- A streaming reader such as `Records<T>` releases a frame's capacity when it
  polls the frame, but polls one only once its buffer holds no whole record.
  What it holds released and undecoded is that buffer: the records the last
  frame carried that it has not yet yielded, and the partial record behind
  them, which spans as many frames as the record does. That is up to one
  record's bytes per stream, beside what is left of the last frame, so it is
  bounded by the body limit rather than by a frame: the buffering extractors'
  bound again.
- A handler reading `Body` itself holds what it chooses to hold.

So no upstream change is asked for. No issue in `hyperium/hyper` or
`hyperium/h2` requests consumer-driven release; the nearest are
[hyperium/hyper#2899](https://github.com/hyperium/hyper/issues/2899), a
connection window starved by streams nobody reads, which is this mechanism seen
from the peer's side, and
[hyperium/hyper#2901](https://github.com/hyperium/hyper/issues/2901), a
low-level pull API that would expose `h2`'s streams. Were hyper to let a body's
reader release capacity itself, Kynos would change nothing in the buffering
extractors, and could not release per decoded record in the streaming ones:
a record wider than the stream window would then close the window on its own
unfinished bytes and never complete. The streaming readers would have to
release as bytes enter their buffer, which is what poll-time release already
does, so the body limit stays the bound either way. That is not worth owning
the connection driver [`architecture.md`](architecture.md#what-does-not-move-and-why) keeps with hyper.
The row is `planned` rather than `enforced` because no test yet watches the
window close.

The streaming row above it is the same family of fact one layer up, and it is
split because half of it holds. A request declaring a `Content-Length` is
decided from the head and its body passes
[`BodySize`](../crates/kynos/src/middleware/limits/body_size.rs) untouched, so
`Records<T>` receives it a frame at a time. A chunked request declares no
length, so a running count is the only bound there is and the interceptor
materialises the whole body before the handler is entered — records still
arrive one at a time, and nothing is saved.

What blocks it is the declared 413, not the erased body. A count that runs
while the handler reads only reaches its verdict once the handler has acted on
the bytes it was given, so streaming the body does not buy the cap back — it
moves the refusal behind whatever the handler already did with an oversized
payload. The two honest alternatives are worse than the buffer: a 413 sent
after those side effects, or a 411 refusing every length-less body and with it
every chunked upload. That is why the row reads `by-design` and not
`blocked-on-impl`; there is no missing constructor to write. The limit is
documented where the decision is made rather than only here, because that is
where someone mounting a cap will meet it.

### What the defaults let one connection hold

What a client can make the server hold at the default limits, per connection
and at the 10,000 `max_connections` allows. Every figure is arithmetic from
the defaults — `Http1Config`'s and `Http2Config`'s, which
[`server/tests.rs`](../crates/kynos/src/server/tests.rs) pins whole, and the
body extractors' `DEFAULT_LIMIT` — not a measurement, and every one is a floor
of the worst case rather than a ceiling:

| What the client sends | Held per connection | At 10,000 connections |
| --- | --- | --- |
| HTTP/1: one unfinished head | 416 KiB: a read buffer filled to `max_buffer_size`, 417,792 bytes, before the 431, and hyper's 8 KiB write buffer | 3.97 GiB |
| HTTP/2: 200 heads, each in flight | 4.125 MiB: 200 streams × a 16 KiB `max_header_list_size`, and the 1 MiB connection window of DATA no handler has polled | 40.3 GiB |
| HTTP/2: 200 requests whose responses it stops reading | 78.125 MiB: 200 streams × a 400 KiB `max_send_buffer_size` of response bytes queued past the window it never reopens, once each response reaches 400 KiB | 762.9 GiB |
| Either: bodies a buffering extractor collects | 2 MiB per request in flight: one per HTTP/1 connection, 200 per HTTP/2 one | 19.5 GiB over HTTP/1, 3.8 TiB over HTTP/2 |

A floor, because none of it counts what the table cannot read off a default:
the growth policy of hyper's read buffer, which may allocate past the bytes it
holds; rustls's buffers under TLS; what a decoded HTTP/2 header list occupies
past the octets of its fields plus 32 per field, all RFC 9113 §6.5.2 counts; each
request's dispatch future, the connection task, its permit and the peer
certificate chain [`architecture.md`](architecture.md#why-hyper-stays)
names; and kernel socket buffers. The HTTP/1 read buffer is reached by a head
alone: [`server/tests.rs`](../crates/kynos/src/server/tests.rs) serves a head
one byte short of it and answers 431 only once the whole default buffer has
been read.

Nor does it count an interceptor, since none is mounted by default.
`Compression`, where mounted, adds an encoder to each streamed or past-1 MiB
response in flight: up to 3.0 MiB for zstd and 11.2 MiB for brotli, which
[`middleware.md`](middleware.md) measures and turns into a sizing rule.

So a 512 MiB container serving defaults can be exhausted by HTTP/1 heads from
about 1,260 connections, by HTTP/2 ones from about 124, and by HTTP/2 readers
that stall on responses of 400 KiB or more from about 7. The bound on all of
it is `Server::max_connections`, and sizing it is the deployment's: divide the
memory budget by the row its traffic can reach, after lowering what it does not
need — `Http1Config::max_buffer_size`, `Http2Config`'s streams, header list,
windows and send buffer, the body limit.

The defaults neither shrink nor scale with available memory. Lowering
`max_buffer_size` alone would leave the HTTP/2 heads row ten times larger and
the send-buffer row nearly two hundred times larger at the same connection cap, and would also cap the bytes each body read may reserve. Scaling
from cgroup `memory.max` or physical RAM would divide by a per-connection figure
that is the `TBD` the idle-memory row in the table above waits on, and would
make a default the tests read off a new server depend on the host it runs on.
The idle-memory row is where that figure arrives, from `kynos-bench`
([getkono/kynos-bench#109](https://github.com/getkono/kynos-bench/issues/109),
[getkono/kynos-bench#102](https://github.com/getkono/kynos-bench/issues/102)),
and with it the evidence a default change would be argued from.

### The module-size budget

AGENTS.md: *"A module becomes a directory once it holds two
independently-changing concerns … Passing ~400 lines excluding tests is when to
ask that question, not an answer to it."* The files under `crates/*/src` past
that line, each of which asked it, are listed at the end of this section, and
`containment:check` holds the list against the tree as a set, naming the path
added or removed, so it moves only on purpose.

The line count is a prompt rather than a trigger because the rule interacts with
the one directly above it in AGENTS.md — *"Submodules are `pub` with no parent
re-exports"* — in a way worth stating. Splitting a module that declares several
public types lengthens every one of their paths, because no re-export may
preserve the old one. `error/rejection.rs` is the clearest case: it is one of
them, it declares every rejection type, and splitting it would turn
`error::rejection::PathRejection` into
`error::rejection::path::PathRejection`. Nineteen of them are that
shape, worth roughly a hundred public paths between them — and each is one
cohesive family, which is precisely what the concern test says may stay a file.
So they stay: a longer path is a worse name, and the rule's first clause already
permits the shorter one. That was settled before v0.1.0, while the surface could
still have moved for free. `http/forwarded.rs` joined them when its trust policy
had to name the field its proxies write: `ProxyHeader`, `TrustedProxies`,
`Network` and its two refusals are one policy and the blocks it names, `Forwarded`
is what it resolves, and the parsing beneath them is private.

Splitting a module that declares *one* type and a pile of `impl` blocks costs
nothing, because the type stays declared where it was and an inherent `impl` may
sit in any module of the crate. That is why `router/`, `emit/downgrade/`,
`derive/schema/` and `unchecked/` were split: `unchecked.rs` keeps its types and
the `tower` bridge, and the `impl` blocks registering a waiver sit in a private
`unchecked/route.rs`. Its other child, `unchecked/describe.rs`, left for a
different reason: `docs/testing.md`'s off-path table allows a `Document` per
file, and `unchecked.rs` serves requests. `router/describe.rs` left the list the first
way: `Router::build` and the match table it fills sit in a private
`router/build.rs`, so describing a router and building one are two files.
`derive/api_error/` and
`derive/security_scheme/` were split because each held two concerns, a derive's
attribute grammar and the code that expands it, and since nothing in
`kynos-macros` is public but the derives, the split cost no path.
`derive/security_scheme/carrier.rs` later took the derived `Carries` and the
`reads` declaring what it reads beside the credential, which change when a
carrier reads more rather than when the description does. The rest were not.

`middleware/limits/` was split at the path cost, because it was never one
family: four interceptors sharing no type, each with its own response and its
own reason to change. The concern test answers yes there, so
`limits::Timeout` became `limits::timeout::Timeout` and likewise for the rest.

The budget is the honest record of what stayed. A path leaves it when its module
is split, and one joins it only with the argument for why that module needs the
room, in the same commit.

Seventeen of them crossed the line after v0.1.0, and each was argued for as it did.
`response/status.rs` is the shape above rather than a new argument. It declares
eight public types — `Location`, `InvalidLocation`, `NoContent`, `Created`,
`Accepted`, `AcceptedLocation`, `Redirect` and `ValidRedirectCode` — so
splitting it would turn `response::status::Created` into
`response::status::created::Created` and do the same to the other seven. What
pushed it over was the third case in the rule that decides a wrapper's declared
response: a body may describe no 200, or one, or the wrapper's own status, and
the last of those is the one whose absence let a `Created<T>` overwrite a
representation the body had already declared. The case is four lines; the
account of why the body's half wins is the rest, and it is the half a later
reader needs. It stays over because `Location` is a field value by
construction: the check and its refusal belong to the type the three wrappers
declare required, not to a module of their own.

`error/problem.rs` is a different argument: splitting it would cost no public
path at all. It holds the wire representation of an error — `Problem`, `IntoProblem`, the two writers every description of an error
response goes through — and the narrowing that states which type URIs a status
publishes, which arrived from `__private/` when framework code came to need it
as well as the derive. The narrowing could sit in a private submodule for free,
and it does not, because the reason it is a function rather than tokens in
`kynos-macros` is that `about:blank` is `Problem::new`'s to spell. A file that
separated the spelling from the only thing holding it to one place would put the
next reader one file away from the argument. One concern, so one file — the
first clause of the rule, reached by the second's not applying.

`derive/schema/attributes.rs` takes `problem.rs`'s argument: nothing in
`kynos-macros` is public but the derives, so a split would cost no path. It holds what the `Schema` derive reads off one member's
attribute list — its names, whether it is described, required or open, and its
constraints — each a question the shape code asks of the same list. What pushed
it over was reading both sides of a split `rename`, so a member now has the name
serde writes and the one it reads. One concern, so one file.

`schema/constraints.rs` is `status.rs`'s shape. It declares `Constraints`, the
`Pointer` and `Violations` a check reports through, the `ConstraintProblem` and
`ConstraintDetail` a broken bound answers with, and the kind traits —
`Numeric`, `Textual`, `Items`, `UniqueItems`, `Properties`, `EachItem`,
`EachValue` — a bound reaches a value by, so a split would turn
`constraints::Numeric` into `constraints::kinds::Numeric` and likewise for the
rest. What pushed it over was enforcing the bounds it used to only describe,
and the two halves are one concern: a field bound's two projections, which a
new keyword changes together.

`__private/constraints.rs` is the third projection of the same keywords: one
function per key that the `Schema` derive's expansion calls, beside the
`const` checks a written bound passes through and the helpers that place an
aliased or defaulted member's failures. Its paths are what the expansion
names, so a split would move them for no reader. What pushed it over was
`items(...)` and `values(...)`, which walk a field's items and values. A new
keyword changes it with `schema/constraints.rs`, so one concern, one file.

`kynos-openapi`'s `validate/violation.rs` is `status.rs`'s shape. It declares
`Severity`, `Violation` and `SpecError`, the one vocabulary a validation run
reports in, so splitting it would turn `validate::violation::SpecError`, the
path every consumer matches on, into a longer one. What pushed it over was the
three variants for 3.2's `in: querystring` rules, each documented with the
reason the rule exists.

`emit/downgrade/unrecognised.rs` was born past the line, and is private, so no
split costs a path. It visits every object carrying `extensions` to report the
fields 3.1 cannot read that a flattened map absorbed. Its length is the
exhaustive destructuring of each object, which is what makes a field added to
the model a compile error there rather than a map it silently stops reading.
Every function in it asks the same question of a different object, so a split
would separate the visits from each other. One concern, so one file.

`server/mod.rs` is `status.rs`'s shape. It declares `Server` and `BoundServer`, so
splitting the builder from what it builds would turn `server::Server` into
`server::builder::Server`. What pushed it over was one more setter,
`request_body_idle_timeout`, whose documentation is the part a caller reads
before choosing `None`; the timer itself lives in `server/request_body.rs`.

`server/connection.rs` is private, so a split would cost no path, and it is
still one concern: handing hyper one accepted socket and deciding when to stop.
It is also the only file under `server/` the dependency rows below let name
`hyper`, so the builder, the service it is given and the wait over the codec
cannot leave it without a second site. What pushed it over was the HTTP/2 idle
timeout's arm in that wait and the in-flight guard the service takes per
stream; the counting they read lives in `server/protocol/http2.rs`, which names
no `hyper`.

`schema/mod.rs` is `status.rs`'s shape. It declares `Schema`, `MapKey`,
`ParamValue` and `UnknownVariant`, so a split would turn `schema::ParamValue`,
the bound every parameter field names, into a longer path. What pushed it over
was deriving `ParamValue` for a field-less enum, whose `FromStr` refuses with
`UnknownVariant`: the error is that trait's, and one concern with it. Most of
the length is the module's own tables of what each type is described as.

`kynos-profile`'s `lib.rs` is unpublished, so a split would cost no path, and
it is one concern: the catalog of what the request-path profile measures, each
row naming the request, the status it must be answered with and the base it
is measured against. What pushed it over was the ablation tables, one per
group, whose rows mostly name a base in another table; split by table, a row
would sit a file away from the base its difference is read against, and the
`catalog` binary and `profile_report.py` read them as one list anyway. The
fixtures those rows are served by are the part that changes for other reasons,
and they went to `src/app/`, one module per group.

`kynos-openapi`'s `pattern.rs` declares `translate` and
`UntranslatablePattern` and nothing else public, so a split would cost no path,
and it is one concern: walking an ECMA-262 pattern construct by construct and
deciding whether the engine reads each alike, reads it once rewritten, or must
refuse it. What pushed it over was `\0`, which the parser reads only as octal:
turning octal on made every other octal escape one more refusal to name, and
`[\b]` and `\cX`, which never parse, are named from the parser's error. Each
rule is an arm beside the construct it judges; split by construct, the rules
would sit a file away from the one visitor that walks them, and the property
tables are already files of their own.

`security/requirement.rs` is `status.rs`'s shape. It declares `Requirement`,
`CheckedBy`, `AnyOf`, `AllOf` and the three `Either` types, so a split would
turn `requirement::AnyOf`, the path every combined guard names, into a longer
one. What pushed it over was a scope refusal's challenge: a 403 from
`authorize` carries the scheme's `insufficient_scope_challenge` and one from
`authenticate` carries none, so the one helper each guard verifies through
now tells the two apart. That helper and the combinators are one concern —
how a requirement is checked — and a new combinator changes both.

`security/mod.rs` is `status.rs`'s shape. It declares `Guard`,
`SecurityScheme`, `Scope`, `Unscoped`, `Head`, `Authenticator`, `Authorizer`
and `Authenticates`, so a split would turn `security::SecurityScheme`, the path
every derived and
hand-written scheme names, into a longer one. What pushed it over was
`SecurityScheme::FORBIDS`, whose documentation says what the type system cannot
hold and the harness does. The traits are one concern — what a scheme is and
what verifies it — and an opt-in on the scheme changes what an authenticator
may return.

`middleware/limits/body_size.rs` is `status.rs`'s shape. It declares
`BodySize`, `BodySizeExceeded`, `BodyTooSlow` and `BodyRefused`, so a split
would turn `body_size::BodyRefused` into `body_size::deadline::BodyRefused`.
What pushed it over was `BodySize::deadline`, which issue #1137 put on the cap
rather than beside it so that no mounting order separates the clock from the
count. The two are one concern — refusing a request body before the handler
trusts it — and the deadline's private body wrapper is the declared-length
half of the same `intercept`, which reads back what the wrapper recorded.

`extract/connection.rs` is `status.rs`'s shape. It declares `MatchedPath`,
`ConnectInfo`, `TransportAddress`, `UnixAddress`, `PeerCredentials`,
`TlsIdentity` and `Connection`, so a split would turn `connection::TransportAddress` into
`connection::address::TransportAddress` and do the same to the rest. What
pushed it over was #1130's transport address: a Unix peer has no
`SocketAddr`, so `Connection` reports a `TransportAddress` and `ConnectInfo`
refuses what is not IP. The types are one concern, what a connection says
about where a request came from. An address family, a TLS identity or a
credential added later lands on `Connection` and changes it with the type
that describes it.

`schema/registry.rs` is `status.rs`'s shape. It declares `Registry` and the
three refusals it records, `SchemaConflict`, `UnenforceableKeyPattern` and
`InstantiationNameRefusal`, so a split would turn `registry::SchemaConflict`,
the type `Error::Schema` carries, into a longer path. What pushed it over was
issue #1149's named instantiations, which replace a component name inside
`resolve` itself: renaming is part of resolving, not beside it, and the
refusal is the registry's to record for `resolve`'s reason. One concern, so one
file.

`extract/body/multipart.rs` is `status.rs`'s shape. It declares
`MultipartForm`, `FilePart`, `Part`, `FromMultipart`, `FromPart`, `Admission`
and `TEXT_PART_LIMIT`, so a split would turn `multipart::FromPart`, the trait a
form field's type implements, into a longer path. What pushed it over was
issue #1218's per-part bounds: `admit` and `FromPart::LIMIT` are how a part is
read, and the reader beside them is their one consumer. Its part-header parser
already sits in `multipart/disposition.rs`, the one piece that changes for a
reason of its own.

`middleware/trace.rs` is `status.rs`'s shape. It declares `Trace`, `Level`,
`REDACTED` and `TraceSpan`, so a split would turn `trace::TraceSpan` into
`trace::span::TraceSpan`. What pushed it over was issue #1279's per-request
span, whose callsite is built at run time because its fields are the
application's. The span is `Trace`'s configuration read the other way round,
through the same header and identifier readers, so the two are one concern:
how a request is logged. Issue #1373's `parent_from` and `on_open` are that
span's configuration too, and stay beside it. A private module for the callsite alone would cost no
path, but would be a second site under `middleware/` naming `tracing`, which
the dependency rows below allow nowhere under `middleware/` but this file.

`__private/fuzz.rs` is compiled only under `cfg(fuzzing)`, so a split would
cost no path an application can name, and it is one concern: the door each
`fuzz/` target opens into a parser with no public path. Every function forwards
to the parser it is named after, adapting a crate-private type to one a target
can hold, and none shares state with another. What pushed it over was issue
#1220's eight targets over the rest of the client-facing parsers. Split by
parser, each file would hold one forwarding function, a module per target that
the targets already are.

`router/operation.rs` is `status.rs`'s shape. It declares `Route`,
`OperationCx`, `Tag`, `DeclaredTag` and `OperationIdCase`, so a split would turn
`operation::DeclaredTag`, the type every `add_tag` call names, into a longer
path. What pushed it over was issue #1271's `ADDS_ON` placements: a header an
interceptor adds on every response, or on problems alone, is filed by
`OperationCx::finish`, because only then has the last contributor declared its
responses. Filing a header is describing the operation, through the same
`declare_header` an explicit `add_response_header` goes through, so the two are
one concern: what one operation's description holds when it is finished.

`router/group.rs` is `status.rs`'s shape. It declares `Group`, `Methods`,
`MethodSet`, `SafeMethods` and `UnsafeMethods`, so a split would turn
`group::SafeMethods`, the argument `intercept_when` takes, into
`group::methods::SafeMethods`. What pushed it over was issue #1277's
`intercept_when`, whose documentation says which operations a scoped
interceptor covers, and issue #1331's `MethodSet`, which carries the set in the
type so the collision check can read it. The sets exist for that one method,
and resolving them per operation is part of mounting a group, so the two are
one concern: what a group puts in front of each operation it holds.

`middleware/stack.rs` is `status.rs`'s shape. It declares `Cons`, `When`,
`Both`, `InterceptorList`, `Flatten`, `CompatibleWith` and `CompatibleStack`,
so a split would turn `stack::When`, the element a group's type names, into a
longer path. What pushed it over was issue #1277's `When`, whose method set
the check reads to skip two interceptors that cover no operation in common. A
stack element and the check that reads it are one concern: which interceptors
a type says cover an operation, and whether two of them collide.

`router/docs/mod.rs` is `status.rs`'s shape. It declares `Docs`, `WithPage`,
`DescriptionOnly` and `DocsOperation`, so a split would turn
`docs::DocsOperation` into `docs::operation::DocsOperation`. What pushed it
over was issue #1381's `describe_description` and `describe_page`, whose
`DocsOperation` replaces the defaults of one half, field by field. The type is
one concern with the `Docs` it configures: how a reference's operations are
mounted and described, and a setting added to either half changes both.

`middleware/csrf.rs` is `status.rs`'s shape. It declares `Csrf`, `CsrfWhen`,
`CrossSite` and `CrossSiteReason`, so a split would turn
`csrf::CrossSiteReason`, the type an authenticator matches a refusal on, into a
longer path. What pushed it over was issue #1370's `Csrf::check`, which names
the rule that refused so an application refusing inside its authenticator can
label a metric by it. The reason is the decision's own output, so the two are
one concern: whether a request came from another site, and why not.

`middleware/trusted_hosts.rs` is the same shape for the same issue. It
declares `TrustedHosts`, `TrustedHostsWhen`, `UntrustedHost` and
`UntrustedHostReason`, so a split would turn `trusted_hosts::UntrustedHostReason`
into a longer path. What pushed it over was `check`, `when` and
`admit_no_authority`, which give the host check `Csrf`'s surface. The private
host canonicalisation beside them could move for free, and does not: it is what
an allowed host and a requested one are both read through, and the one
decision `check` and the interceptor share. One concern, so one file.

`middleware/request_id.rs` is `status.rs`'s shape. It declares `RequestId`,
`RequestIdSource`, `Counter`, `Random`, `CorrelationHeaders`, `XRequestId` and
`AssignedId`, so a split would turn `request_id::Random`, the source an
application mounts, into a longer path. What pushed it over was issue #1374's
`AssignedId`, which hands the identifier on without naming its header. It is
set by `intercept` from the same value the group's fields carry and nowhere
else, so the two are one concern: which identifier a request is correlated by.

`error/members.rs` is `status.rs`'s shape. It declares `ProblemPolicy`,
`ProblemIdentity`, `ProblemCx` and `ProblemOrigin`, so a split would turn
`members::ProblemPolicy`, the trait an application implements, into a longer
path. What pushed it over was issue #1422's identity, which made the policy
name a problem's type and title beside its members. Rendering a problem under
the policy and declaring what it renders read the same two function pointers,
and a file separating them would put the half that keeps the wire and the
description agreeing one file away from the other. One concern, so one file.

`middleware/security_headers.rs` is `status.rs`'s shape. It declares
`SecurityHeaders`, `StrictTransportSecurity`, `SecurityFields`, the
`HstsSetting` and `FramingSetting` traits and the four markers implementing
them, so a split would turn `security_headers::DenyFraming`, the type a
function returning the interceptor names, into a longer path. What pushed it
over was issue #1435's markers, which replaced the two `bool` parameters. A
marker is the opt-in its builder method records and the declared name its
group reads, so the three are one concern: which fields the interceptor sends
and declares.

`__private/problem.rs` is doc-hidden macro support, so a split would cost no
path an application names, but it would lengthen paths a user reads: the
`on_unimplemented` notes and bound notes `rustc` prints for a misused
`#[problem(...)]` attribute name `__private::problem::RetryAfterField`,
`HeldError`, `headers` and the member functions, and the `ui/macros/`
snapshots record them. It is one concern: the runtime half of the
`ApiError` derive's expansion, every item a function or bound that
expansion names. What pushed it over was issue #1477's slug check, and
that is the one piece that left: `problem/slug.rs` serves `problem_type!`
rather than the derive, and changes when the derive's slug rule does. Split
by attribute instead, a `#[problem(retry_after)]` field's writer, its
declaration and its clash check would each still sit beside the one
expansion that calls them, so the split would only move the file boundary.
One concern, so one file.

`middleware/rate_limit/key.rs` is `status.rs`'s shape. It declares
`RateLimitKey` and the keys implementing it — `ByPeerAddress`,
`ByClientAddress`, `ByHeader`, `ByPrincipal`, `Unadmitted`, `ByHandler`,
`ByRoute`, `Shared` and `And` — so a split would turn `key::ByPrincipal`, the
type an application's limiter names, into a longer path. What pushed it over
was issue #1490's refusal: the hidden item a key answers with the guard it
reads, which `ByPrincipal` answers only while its fallback is `Unadmitted`.
Every key is one answer to the same question, which bucket a request counts
against, and the partition prefixes that keep their buckets apart are only
checkable side by side. One concern, so one file.

The budget, which may only shrink:

- `crates/kynos-macros/src/derive/schema/attributes.rs`
- `crates/kynos-macros/src/lib.rs`
- `crates/kynos-openapi/src/annotation/mod.rs`
- `crates/kynos-openapi/src/emit/downgrade/unrecognised.rs`
- `crates/kynos-openapi/src/emit/downgrade/walk.rs`
- `crates/kynos-openapi/src/model/schema/object.rs`
- `crates/kynos-openapi/src/pattern.rs`
- `crates/kynos-openapi/src/validate/violation.rs`
- `crates/kynos-profile/src/lib.rs`
- `crates/kynos/src/__private/constraints.rs`
- `crates/kynos/src/__private/fuzz.rs`
- `crates/kynos/src/__private/problem.rs`
- `crates/kynos/src/error/members.rs`
- `crates/kynos/src/error/problem.rs`
- `crates/kynos/src/error/rejection.rs`
- `crates/kynos/src/extract/body/multipart.rs`
- `crates/kynos/src/extract/connection.rs`
- `crates/kynos/src/http/forwarded.rs`
- `crates/kynos/src/middleware/cache/mod.rs`
- `crates/kynos/src/middleware/compression/mod.rs`
- `crates/kynos/src/middleware/cors/mod.rs`
- `crates/kynos/src/middleware/csrf.rs`
- `crates/kynos/src/middleware/decompression/mod.rs`
- `crates/kynos/src/middleware/limits/body_size.rs`
- `crates/kynos/src/middleware/mod.rs`
- `crates/kynos/src/middleware/rate_limit/key.rs`
- `crates/kynos/src/middleware/request_id.rs`
- `crates/kynos/src/middleware/security_headers.rs`
- `crates/kynos/src/middleware/stack.rs`
- `crates/kynos/src/middleware/trace.rs`
- `crates/kynos/src/middleware/trusted_hosts.rs`
- `crates/kynos/src/response/range/served.rs`
- `crates/kynos/src/response/status.rs`
- `crates/kynos/src/response/stream/sse.rs`
- `crates/kynos/src/router/dispatch.rs`
- `crates/kynos/src/router/docs/mod.rs`
- `crates/kynos/src/router/group.rs`
- `crates/kynos/src/router/mod.rs`
- `crates/kynos/src/router/operation.rs`
- `crates/kynos/src/schema/constraints.rs`
- `crates/kynos/src/schema/mod.rs`
- `crates/kynos/src/schema/registry.rs`
- `crates/kynos/src/security/auth.rs`
- `crates/kynos/src/security/mod.rs`
- `crates/kynos/src/security/requirement.rs`
- `crates/kynos/src/server/connection.rs`
- `crates/kynos/src/server/mod.rs`
- `crates/kynos/src/test/mod.rs`

## Dependencies

Containment rows enforcing the graph in
[`architecture.md`](architecture.md#dependencies). `containment:check` reads
every row whose method it is off this table rather than restating it, and fails
the build when a crate is named outside the sites its row lists. A row is
backticked crates, then `named only in`, `under` or `at` backticked sites, or
`never named`; a site is relative to `crates/kynos/src/` unless it opens with a
member's name, and one ending in `/` is a tree.

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| compatibility | `hyper` is named only in `server/connection.rs` and `http/body.rs` | `mise run containment:check` | `enforced` |
| compatibility | `hyper-util` is named only in `server/connection.rs` | `mise run containment:check` | `enforced` |
| compatibility | `tokio-rustls` and `rustls` are named only under `server/tls/` | `mise run containment:check` | `enforced` |
| compatibility | `matchit` may be named only under `router/` | `mise run containment:check` | `enforced` |
| compatibility | `socket2` is named only in `server/tcp.rs` | `mise run containment:check` | `enforced` |
| compatibility | `rustix` is named only in `server/descriptors.rs` | `mise run containment:check` | `enforced` |
| compatibility | `h2` and `httparse` are never named | `mise run containment:check` | `enforced` |
| compatibility | `tower`, `tower-layer` and `tower-service` are named only in `unchecked.rs` and under `unchecked/` | `mise run containment:check` | `enforced` |
| compatibility | `http-body` and `http-body-util` are named only in `http/body.rs`, `http/body/watched.rs`, `middleware/cache/mod.rs`, `response/range/source.rs`, `server/request_body.rs`, `test/body.rs` and `test/mod.rs`, and under `extract/body/`, `middleware/compression/` and `middleware/limits/` | `mise run containment:check` | `enforced` |
| compatibility | `async-compression` is named only under `middleware/compression/` and `middleware/decompression/` | `mise run containment:check` | `enforced` |
| compatibility | `serde_html_form` is named only in `extract/body/form.rs`, `response/codec/form.rs` and `test/mod.rs` | `mise run containment:check` | `enforced` |
| compatibility | `tracing` is named only under `server/` and in `middleware/trace.rs` | `mise run containment:check` | `enforced` |
| compatibility | `futures-core` is named only under `response/stream/` and `extract/body/json_lines/` and in `http/body.rs`, `test/body.rs` and `test/mod.rs` | `mise run containment:check` | `enforced` |
| compatibility | `multer` is named only in `extract/body/multipart.rs` | `mise run containment:check` | `enforced` |
| compatibility | `prost` is named only in `kynos-macros/derive/protobuf.rs` | `mise run containment:check` | `enforced` |
| compatibility | `uuid1` is named only in `schema/impls/identifier.rs` | `mise run containment:check` | `enforced` |
| compatibility | `chrono04`, `jiff02` and `jiff1` are named only under `schema/impls/temporal/` | `mise run containment:check` | `enforced` |
| compatibility | `rust_decimal1` and `bigdecimal04` are named only under `schema/impls/decimal/` | `mise run containment:check` | `enforced` |
| compatibility | `percent-encoding` is named only in `__private/uri.rs` | `mise run containment:check` | `enforced` |
| compatibility | `jsonschema` is named only in `test/conformance.rs` | `mise run containment:check` | `enforced` |
| compatibility | `regex` and `regex-syntax` are named only in `__private/constraints/pattern.rs` and `kynos-openapi/pattern.rs` | `mise run containment:check` | `enforced` |
| compatibility | `serde_norway` is named only under `kynos-openapi/emit/` | `mise run containment:check` | `enforced` |
| compatibility | `indexmap` is named only under `kynos-openapi/` | `mise run containment:check` | `enforced` |
| compatibility | `proc-macro2`, `quote` and `syn` are named only under `kynos-macros/` | `mise run containment:check` | `enforced` |
| dx | Every crate in `[workspace.dependencies]` is consumed by a member | `cargo-udeps` or an equivalent manifest check | `needs-tooling` |
| compatibility | Every crate in the graph has a [tier](architecture.md#what-an-upstream-fix-may-change), and the public set is exactly what `cargo public-api --all-features` names | `mise run api:check`: every graph row with a crate names a tier; every foreign crate the listing names is in the Public dependencies list or the paragraph counting those awaiting their issue, and every crate in either is named; a crate tiered public API is in one of them, and one tiered lower is named by no public item | `enforced` |

## Macros

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| dx | No diagnostic names an internal type | Exhaustive `trybuild` UI snapshot suite, reviewed on every change | `enforced` |
| dx | Incremental rebuild after a one-line handler edit ≤ TBD at 100 operations | `cargo build --timings` in CI with a trend gate | `planned` |
| dx | `cargo expand` output compiles standalone and is human-readable | CI test compiling expanded fixtures directly | `planned` |
| reliability | All diagnostics carry user spans | UI tests asserting error locations point into user source | `enforced` |

Compile time needs a trend line rather than a spot check: it is the failure mode
that kills macro-heavy type-level frameworks, and it degrades gradually enough
that no single change ever looks responsible.

The incremental-rebuild ceiling stays `TBD`, and stays that way until something
measures one. Nothing here builds a hundred operations and times the rebuild
after a one-line handler edit, so there is no first measurement to set it from,
and [Thresholds](#thresholds) rules out the alternative. `planned` is the
honest status rather than `needs-tooling`: `cargo build --timings` ships with
the toolchain, so the row is waiting on wiring rather than on an installation.

## Observability

No OpenTelemetry module exists, and none will; the `trace` feature's
[`middleware/trace.rs`](../crates/kynos/src/middleware/trace.rs) is a facade
over `tracing` and the subscriber stays the application's.

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| operability | Spans conform to OpenTelemetry HTTP semantic conventions | Integration test asserting attribute names against a pinned semconv version | `by-design`, below |
| operability | Metric cardinality is bounded by operation count | Test asserting series count is invariant under 10k distinct request paths | `by-design`, below |
| operability | A response the client did not receive is distinguishable from one it did | [`tests/sse.rs`](../crates/kynos/tests/sse.rs) dropping a live event stream's reader and asserting `on_disconnect` fires exactly once, with a control that reads a finite response to its end; [`tests/middleware.rs`](../crates/kynos/tests/middleware.rs) asserting a compressed stream reaches `on_complete` with the encoded octets read and a failed one reaches only `on_disconnect` | `enforced` |
| operability | Every request an observer is told of ends in exactly one of a response and an abandonment | [`tests/dispatch.rs`](../crates/kynos/tests/dispatch.rs) dropping a request while its handler is pending, and one never polled, matched and not, and asserting each reaches `on_abandoned` and never `on_response`, against the exact event lists every answered request produces; [`tests/panics.rs`](../crates/kynos/tests/panics.rs) asserting a panic nothing recovers is reported abandoned | `enforced` |

Both `by-design` rows rest on the same refusal — Kynos ships no OpenTelemetry
module, for the reasons closing this section. What did land is the
seam they need: `Observer` receives the matched
[`Route`](../crates/kynos/src/router/operation.rs), so a label can be keyed by
operation rather than by request path, which is the property the second row
measures; `on_response`'s `Exchange` and `on_abandoned`'s `Abandonment` carry
the method the request arrived with, so a request no operation matched is
still labelled by method; and every hook receives the application context, so
the registry those labels feed is the one the context owns.

The third row is the one that was not simply missing but wrong. `on_response`
fires when the response head is ready, which for a stream or a download is
nowhere near when the peer has it — so a service that counted responses counted
deliveries it never made, and its latency figure measured producing a response
rather than sending one. `on_disconnect` reports the body dropped before its
last frame, which is the difference, and `on_complete` the body read to its
end, with the latency to its last frame and the octets it carried after
content coding; exactly one of the two follows each `on_response`, and both
ride on the body watch only a mounted observer adds.

Neither reports a client that leaves while the handler is still working, since
there is no body to drop until the handler has produced one. Nothing else did
either, once, so an in-flight gauge raised in `on_request` and lowered in
`on_response` only climbed. The fourth row closes that: the request's future
owns a drop guard from routing to its response head, and dropped before that
head, polled or not, it reports `on_abandoned` instead, a panic nothing
recovers included. The guard widens no request's boxed dispatch future above:
the method it keeps sits in a byte of what routing already recorded, where the
`HEAD` flag was, and only a token no description can declare, always refused
501, is boxed. Every request pays to build and drop the guard, observed or
not, and no block; only where an observer is mounted is the guard's report
owed, and naming a standard method to it never allocates. Every row of
[`requests.tsv`](../crates/kynos-profile/requests.tsv) prices the first; the
`scope.observer_noop`, `scope.trace_nosub` and `scope.trace_sub` rows price
the observed side with the rest of observing.

The module is not merely unwritten, though. Shipping one would put this
framework's release schedule in front of the OpenTelemetry project's, and would
fix by fiat what a span is called, which attributes it carries, which
semantic-convention version it targets and what a `traceparent` from an
untrusted caller is allowed to do — each an operator's decision.
[`examples/opentelemetry.rs`](../crates/kynos/examples/opentelemetry.rs) is the
answer instead: an interceptor whose `Reads` group is both the declaration and
the W3C propagation carrier, entered across `next.run` so the span covers the
handler. It carries no dependency into the library, and both rows above are
the application's to assert against its own instrumentation. An application
content with Kynos's own `request` span joins the caller's trace through
`TraceSpan::parent_from` instead, which holds the guard the application's
propagator returns while the span is created and names no foreign type.

## Workspace

| Category | Requirement | Method | Status |
| --- | --- | --- | --- |
| reliability | The declared MSRV builds `kynos` with every feature when Cargo resolves MSRV-aware (resolver 3, the edition 2024 default, or `incompatible-rust-versions = "fallback"`); requirements stay open-ended and are never capped to hold the MSRV under MSRV-unaware resolution | `mise run msrv:check`: a throwaway consumer crate outside the workspace, `edition = "2024"` at the workspace's `rust-version`, depending on `crates/kynos` with every feature, resolved afresh and checked on that toolchain; the `MSRV` job in `ci.yml`, on every pull request, and the `MSRV` job in `full.yml`, which `Comprehensive` needs | `enforced`, and blocking at release through the required `Comprehensive` check. Per pull request it reports without blocking, since `ci.yml`'s `MSRV` is not a required check, as `Dependencies` and `Public API` are not. Fresh resolution, so it can fail a pull request that changed nothing when an upstream release misdeclares its `rust-version`: that breaks users on the MSRV too |
| reliability | Every target builds, with every feature, and the suite passes on Windows, macOS and arm64 Linux as on x86-64 Linux | `mise run test`, the `portability` job in `full.yml` on `windows-latest`, `macos-latest` and `ubuntu-24.04-arm` | `enforced` for those three runners' architectures, x86-64 Windows, arm64 macOS and arm64 Linux, and at release rather than per pull request; the `cfg(windows)` shutdown signals are compiled there and not exercised, since no test delivers a console control event |
| reliability | Every crate's published archive builds from a pristine extraction, with every feature | `mise run publish:check` (`cargo package --all-features` over every member whose manifest allows publishing), dedicated CI job | `enforced` |
| reliability | Nothing a package publishes reads a path outside that package | `mise run containment:check`, resolving every `include_bytes!`, `include_str!` and `CARGO_MANIFEST_DIR` path literal against the package that holds it, and exempting only what the manifest's `exclude` names | `enforced`. `publish:check` cannot see this: its verify step builds the library, not the test targets, so a file the archive omits and a test target names resolves in the working tree and nowhere else |
| compatibility | A release reports whether its API broke | `cargo-semver-checks` via release-plz, verdict in the release pull request body | `partial`: default features only, and fail-open — it is evidence for the reviewer, not a gate |
| compatibility | A release pull request fails on an API break its version does not declare, across every feature; one labelled `ci:full` reports it | `mise run semver:check`, the `API compatibility` job in `full.yml`, comparing the workspace at `--all-features` against the last published version, which reads the release type from the workspace version | `enforced` on a `release-plz-` head, where release-plz has bumped the version: a minor bump declares a break, so what still fails is one no `!` commit declared, behind any flag. `partial` elsewhere: advisory, the verdict going to the job summary, because the version there is the one last published, so one break landed for the next minor release is reported by every later run until that release ships, and blocking would put a red mark meaning "the release has not happened yet" on all of them. Both fail when the tool produces no verdict at all, which is the fail-open hole the release-time copy has |
| security | No crate in the graph, at any feature, carries a RustSec advisory or is yanked, unless `deny.toml` waives it with a reason | `mise run deny:check` (`cargo deny check`), the `Dependencies` CI job | `enforced`, though not blocking: `Dependencies` is not a required check, so a red one marks the pull request without stopping its merge. It can fail a pull request that changed no dependency, when an advisory is published against something already locked: that is the point of it. One waiver today, RUSTSEC-2026-0009 in `time`, reached only through the `rcgen` dev-dependency and fixed only above the MSRV |
| compatibility | Every dependency is under a licence an MIT application can redistribute | `mise run deny:check`, against `deny.toml`'s permissive allow list | `enforced` |
| reliability | Every dependency comes from crates.io, and no requirement is a wildcard | `mise run deny:check` | `enforced` |
| reliability | Every declared dependency lower bound builds | `mise run minimal-versions:check` (`cargo -Z direct-minimal-versions` on the nightly, then `cargo check --workspace --all-features` on the MSRV, so a bound whose release needs a newer Rust fails), the nightly `minimal-versions.yml` job | `partial`: a scheduled job, not a pull-request gate, so a bound a change leaves stale surfaces the next night. Direct dependencies only, the library targets only, and `kynos-profile` excluded: a transitive minimum is another crate's promise, and neither a dev-dependency's bound nor the unpublished harness's reaches an application |
| reliability | A newer incompatible version of a direct dependency is visible before the version Kynos requires stops receiving fixes | `mise run deps:outdated` (`cargo upgrade --dry-run --incompatible allow` from `cargo-edit`), the nightly `outdated.yml` job, to its job summary and an artifact | `partial`: a report, never a failure, and it files nothing, so a major is seen only by whoever reads the run. Dependabot is `lockfile-only` and never shows one. What adopting it is follows the dependency's tier in [`architecture.md`](architecture.md#what-an-upstream-fix-may-change) |
| reliability | A release pull request shows every crate its published packages depend on that is not on its latest release | `mise run deps:latest` (resolver 3's `cargo update --dry-run --verbose`, so "latest" respects `rust-version`), the `Dependency currency` job in `full.yml`, as warnings, a job summary and an artifact | `partial`: warnings, never a refusal, since each entry is a decision for whoever merges: a `cargo update`, a raise of `rust-version`, or a requirement raise under the dependency's tier. It fails, blocking the release, only when it reaches no verdict. The normal and build graph of the publishable members, transitive crates included; workspace feature unification can add a crate only `kynos-profile` enables, never hide one |
| reliability | Every reachable feature combination compiles | `mise run features:check` (`cargo hack --feature-powerset`) | `enforced` |
| reliability | Every test target compiles and runs at baseline features, not only `--all-features` | `mise run test:baseline` | `enforced` |
| reliability | Every test target is built at the feature sets its own `#[cfg]` gates decide, not only at all-on, default and baseline | `mise run lint:codecs`, six `-p kynos --all-targets` Clippy runs over `openapi31 + macros` and each optional codec in turn | `enforced` for the codec flags, which is where a per-feature-gated target lives today; a target gated on some other flag would need its set added to that list |
| reliability | Tests are hermetic; no shared state, no ordering dependence, no retries | `cargo-nextest` process isolation, `retries = 0`, guarded by `crates/kynos/tests/hermeticity.rs` | `enforced` |
| dx | No module grows past the size the layout rule allows without that being recorded | `mise run containment:check`, against [the module-size budget](#the-module-size-budget)'s list of paths, compared as a set | `enforced` as a ratchet: no path joins the list silently, and dropping one is what splitting a module looks like. A failure names the path added or removed, so a split and a regression in one commit cannot cancel out |
| dx | A worktree's `target/` stays near the 17 GiB [PR #126](https://github.com/getkono/kynos/pull/126) measured, against the 44 GiB before it | `mise run tooling:check`, holding [`.cargo/config.toml`](../.cargo/config.toml) to declaring `profile.dev.debug` and `profile.dev.package."*".debug`, and to carrying no top-level table but `profile` | `partial`: it holds the cause and not the size. No job takes a `du -sh target` reading, so a build that grows for some other reason passes; the two keys' *values* are unchecked, and so are the two `CARGO_INCREMENTAL = "0"` task envs #126 added beside them. What it closes is the half nobody can review — below |
| reliability | Panic recovery refuses to compile under `panic = "abort"` | `mise run panic:check` | `enforced` |
| reliability | Commits follow Conventional Commits, merge commits exempt | `convco`, twice over: the `conventional-commit` `commit-msg` step runs `mise run commits:message` over the one message being written, exempting a merge on the presence of the `MERGE_HEAD` *file*; `mise run commits:check` and the `commits` CI job run `convco check` over a range, where the exemption is convco's own parent-count filter. `mise run commits:test` runs *both* halves over the same commits, since a divergence between them fails neither | `enforced`, with one case out of reach: amending an *existing* merge commit runs the hook with `MERGE_HEAD` already gone over a commit that still has two parents, so the hook rejects what the range form exempts, and `--no-verify` is the escape. `commits:test` pins that residual in both directions, so closing or widening it fails this row |
| reliability | Each commit a series lands passes `lint`, `docs:check`, `api:check` and `msrv:check`, not only its tip | `mise run commits:gates` ([`commit_gates.py`](../scripts/commit_gates.py)), each non-merge commit checked out on its own: the `pre-push` hook `mise run hooks:install` writes, over the refs a push names, and the `Per-commit gates` CI job over a pull request's commits and a master push's, a forced push's included. `mise run commits:gates:test` drives it, the job's range in a clone of a remote, and real `git push`es of the current branch, another branch and a delete, over stub gates | `partial`: advisory, since `Per-commit gates` is not a required check until a maintainer makes it one, so a red run marks a pull request without stopping its merge. Where a forced push leaves the commit it replaced unfetchable, only the pushed tip is checked. Three cases are out of reach besides: a gate is skipped on a commit that changes none of its inputs, which holds only while the input lists in the script are complete; a merge commit is left to the tip jobs; and `test` is no gate, since a red-test commit fails it by design. The hook is the developer's to skip with `--no-verify`, which CI then reports |
| compatibility | Every hand-rolled `Stream` implementation is private, except the one row in [`architecture.md`](architecture.md#public-api-surface), and there are exactly four of them | `mise run containment:check`, counting `Stream for` against the table and the three private sites its prose names | `enforced` |
| compatibility | No parent re-exports a submodule, so every public item has exactly one path | `mise run containment:check`, refusing a `pub use` that names `crate`, `self`, `super` or a module the same file declares, outside the `lib.rs` that carries the crate root and the prelude | `enforced` |
| dx | No item stands in for its implementation with a `todo!()` or `unimplemented!()` body | `mise run containment:check`, which sees code only after doc comments are stripped, so the `todo!()` elisions inside doc examples are not candidates | `enforced`, now that the API-skeleton exception has lapsed |
| dx | Every flag `crates/kynos` declares is graded in exactly one row of [`performance.md`](performance.md#the-feature-grading), and every graded flag is declared | `mise run containment:check`, holding the table's set against `[features]` rather than against a stated count, so the failure names the flag that is unaccounted for | `enforced` |
| dx | Every public item is documented | `missing_docs = "deny"` plus `mise run docs:check` | `enforced` |
| dx | Every public item has a compiling doc example | Doctests already run via `mise run test:doc`; *presence* of an example per item is unenforced | `planned` |
| compatibility | Public API item count is tracked as a budget | A ceiling on the line count of the `public-api.txt` snapshots `mise run api:check` already holds | `planned` |
| performance | The benchmark suite runs nightly with regression alerting | `kynos-bench`, so erosion surfaces as a trend rather than at release | `kynos-bench` |
| performance | What each feature costs a linked artifact and in monomorphized IR | `mise run cost:features` over a fixed fixture at each feature, in `full.yml` as a trend once master settles and as a release pull request's gate, deltas and the floor against a committed baseline | `partial`: a release is refused only for numbers nobody recorded, never a pull request for a cost, and no ceiling is set — one is set from a first recorded measurement, which is what the committed baselines are. That fixture mounts no codec, so the codec question is [Extraction](#extraction)'s row over a second one |

**The build-footprint row is held by its cause, because the effect is a number
nothing reads and the cause is one cargo will not report.** The figure is a
first recorded measurement in the sense [Thresholds](#thresholds) requires
rather than a ceiling anyone chose: PR #126 measured a worktree's `target/` at
44 GiB before and 17 GiB after, and priced six profiles against each other in
[`.cargo/config.toml`](../.cargo/config.toml), which is where that trade is
argued and where it stays.

What makes the row `partial` and not `planned` is that the profile producing
the figure is now held, and the failure it is held against is the one a reviewer
has no way to catch. Run against a scratch package: `[profile.dev] debgu = "…"`
is `warning: unused config key profile.dev.debgu` and an exit status of **zero**,
and `[profile.dve]` — a misspelled profile *table* — is not reported at all.
Both builds finish `unoptimized + debuginfo`, and every other check in this
repository stays green while the footprint returns. A file lost to a merge is
the same silence with none of the warning.

The gate refuses any top-level table but `profile` for a related reason rather
than for this row's: cargo reads that file on every invocation under the
repository, so a `[build] rustc-wrapper` or a `[source] replace-with` written
there executes everywhere with nothing reporting it, and the file's own comment
justifies its existence by the dev profile alone.

The values are deliberately outside it, as are the `CARGO_INCREMENTAL` lines.
`debug = 2` written over `line-tables-only` is a one-token diff on a line whose
comment prices the alternatives, and a dropped `env` is a diff on the task that
carried it; both are legible in review, which a key that has lost a letter is
not. Pinning the value would also turn that file's own escape hatch — `cargo
--config 'profile.dev.package."*".debug=2'`, offered there for reading a panic
through `hyper` — into a setting someone has to argue with a gate about.

**The re-export row is judged by where a path leads, not by a list of files.**
A `pub use` of a foreign crate is a facade: `http/mod.rs` republishes
`http::HeaderMap`, and `HeaderMap` gains no Kynos path by it. A `pub use` naming
`crate`, `self`, `super` or a module the same file declares is the opposite --
the item already has a path, and the re-export mints a second one. Writing the
rule that way means a module that moves does not also have to be moved in this
document. `pub(crate) use` is out of scope: the rule is about the paths a user
can write.

## Tooling gaps

One crate stands between this document and its enforcement:

| Tool | Unblocks | Notes |
| --- | --- | --- |
| `cargo-udeps` | The unused-`[workspace.dependencies]` row under dependencies | An equivalent manifest check would do as well |

`criterion` is intentionally absent from this list, and stays absent now that
three performance rows have come home. Timed measurement lives in
[`getkono/kynos-bench`](https://github.com/getkono/kynos-bench), because a
threshold is meaningless apart from the harness that produced it — and a
wall-clock ceiling loose enough to survive a shared `ubuntu-latest` runner is a
guessed ceiling by the standard [Thresholds](#thresholds) already sets. What
returned is counted instead: allocations, output bytes and `size_of`, each the
same integer on a loaded machine and an idle one.
