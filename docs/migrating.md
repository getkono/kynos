# Migrating

What each release makes unnecessary downstream. An upgrade fixes what stops
compiling, because the compiler points at it; the
[changelog](../crates/kynos/CHANGELOG.md) lists those breaks. Nothing points at
a workaround that still compiles, so it survives the upgrade beside the API
that replaced it. This guide lists those.

Each row reads: if you wrote the left column, write the middle one instead.
The [issue](https://github.com/getkono/kynos/issues) in the right column
carries the motivating example. Paths are
relative to `kynos`, and an item `kynos::prelude` exports is named bare.

This is a guide, not a contract: nothing here is normative.

## Keeping it current

A feature request's optional **Replaces** field names the downstream code the
feature makes unnecessary. When that issue ships, its answer becomes a row in
the section for the release that ships it. A release checks every `feat` entry
for its row, as [`releasing.md`](releasing.md#what-the-pipeline-does-not-check)
says. Where an application starting on that release would write the same
workaround, the feature also gets a row in [getting
started](../GETTING_STARTED.md#before-writing-it-yourself), which indexes these
by task.

## 0.6 to 0.7

| If you wrote | Write instead | Issue |
| --- | --- | --- |
| `FromStr`, `Display` and `schema::ParamValue` written by hand for a newtype, each delegating to its field | `#[derive(kynos::ParamValue)]` on the newtype | #1378 |
| `#[derive(Schema, QueryParams)]`, or `Schema` beside another parameter derive only so the group's `#[schema(...)]` bounds compile | the parameter derive alone, which registers and checks `#[schema(...)]` itself | #1378 |
| `#[error(transparent)]` and `#[problem(transparent)]` on one `ApiError` variant | `#[error(transparent)]` alone; a `#[problem(status = ...)]` beside it opts out | #1378 |
| A variant copied from another `ApiError` enum, and a `match` or `let ... else { unreachable!() }` moving a value across | `#[problem(variant_of = Other::Variant)]` on the variant, and `Narrow::try_from(other)` | #1378 |
| `TcpListener::bind`, `tokio::spawn(server.listener(..).serve())`, a hand-formatted request head and a status-line parser, to test what only a listener answers | `test::TestClient::connect(&running)` over `server::BoundServer::spawn`'s handle, then `running.shutdown()` | #1389 |
| A `TcpStream` writing a request head without its final CRLF, then reading until the server closes, to test `Http1Config::header_read_timeout` | `test::TestRequest::send_stalled_head()` on a client built `through_server` or `connect`, asserting on `test::TestClosed::after` and `received`; behind `server` and `http1` | #1448 |
| A `test::Coverage` newtype behind an `Arc`, whose only method calls `assert_declared_responses_covered(&my_document())` | `test::Coverage::for_document(my_document())`, a `.clone()` of it to each harness, and `assert_covered()` once | #1388 |
| A copy of the document with every other area's operations set to `None`, passed to `test::Coverage::assert_declared_responses_covered` | `coverage.assert_declared_responses_covered_where(&document, keep)`, or `assert_covered_where(keep)` on a bound `Coverage`, where `keep` selects the area's operations, by `op.operation.tags` or by path | #1418 |
| `a.assert_conformance(); b.assert_conformance(); ...`, one per `test::TestClient` sharing a `test::Coverage` | `coverage.assert_conformance()` once on a bound `Coverage`, or `coverage.assert_conformance_to(&document)` | #1418 |
| `router(..).openapi()` built a second time in a test, only for the document a `test::TestClient` already serves | `client.openapi()` | #1436 |
| `client.assert_conformance()` at the end of every test, or left out of some | `test::TestClient::new(service).strict()` once in the harness, which checks each response as it arrives | #1439 |
| `impl security::Scope for Grant { fn name(&self) -> &'static str { match self { … } } }` restating the enum's derived serde names, and a test holding the two together | `#[derive(kynos::Scope)]`, which names each variant as derived serde writes it, or by `#[scope(rename_all)]` and `#[scope(rename)]` on an enum serde does not name | #1372 |
| A unit struct and an `impl security::auth::Scopes` naming its `Scope`, `REQUIRED` and `FORBIDDEN_TYPE`, once per scope set | `#[derive(kynos::Scopes)]` and `#[scopes(Grant::Read, forbidden = INSUFFICIENT_SCOPE)]` on the struct | #1372 |
| A `macro_rules!` problem base, so `concat!` can build a scope set's 403 URI | `kynos::problem_base!` once, and `const INSUFFICIENT_SCOPE: &str = kynos::problem_type!("insufficient-scope")`, named by both `forbidden` and `error::rejection::AuthRejection::forbidden_as` | #1372 |
| A `serde_json::Value` round trip deleting declared responses before `test::Coverage::assert_declared_responses_covered`, with an `assert!(removed.is_some())` per row | `coverage.assert_declared_responses_covered_except(client.openapi(), &test::Exemptions::new().except("GET", "/health", 500, "only a panic answers 500"))`, which refuses an exemption naming no declared response, or one a test exercised | #1436 |
| A `middleware::rate_limit::decision::RateLimitPolicy` written by hand only so a test can move the time its windows count against | `middleware::rate_limit::quota::Quotas::new(key, store).with_clock(clock)`, where `clock` implements `middleware::rate_limit::clock::Clock` | #1392 |
| `http::Method::from_bytes(name.as_bytes()).unwrap()` before `test::TestClient::method(..)`, for a table of cases naming each method as text | `client.method("POST", path)`: `method` takes any `test::IntoMethod`, a `Method`, a `&Method` or a name | #1391 |
| `assert_eq!(resp.status().as_u16(), 401, "a revoked token is dead")`, which drops the body from the failure | `resp.assert_status_because(401, "a revoked token is dead")` | #1391 |
| An `assert_problem(resp, status, slug)` wrapper formatting `BASE + slug` | `test::TestClient::new(service).with_problem_base(BASE)` once, then `resp.assert_problem(403, "insufficient-scope")` | #1391 |
| `.peer(..)` on every request so a test reads one client whether built `test::TestClient::new` or `through_server` | nothing: both send from `127.0.0.1:0`; `with_peer` once where the address itself matters | #1391 |
| A `#[kynos::head]` twin whose body calls the same function as the `#[kynos::get]`, only so the document describes the HEAD | `#[kynos::get(.., head)]` on the GET alone, or `head = "..."` beside an explicit `operation_id`; a twin left beside it is refused, `HeadDescribedTwice` | #1394 |
| `assert_eq!(body["type"], "urn:example:problem:quota-exceeded")`, restating the URI a derived `ApiError` computed from its `base` | `assert_eq!(body["type"], QuotaExceeded::TYPE_URI.unwrap())` for a struct, which implements `error::problem::ProblemType`, or `err.type_uri()` for an enum's value; `problem_type::<QuotaExceeded>()` on an interceptor refuses under the same URI | #1426 |
| `#[derive(thiserror::Error, ApiError)]` with `#[error(transparent)]` and `X(#[from] X)` on every variant | `#[derive(ApiError)]` with `#[problem(transparent, from)]` on the enum, and `X(X)`: the derive implements the `Display` and `std::error::Error` `thiserror` did, `source` included, so code relying on either still compiles; on one variant of a mixed enum, which keeps `thiserror`, `#[problem(transparent, from)]` | #1407 |
| `impl From<HelperError> for OpAError` and the same `for OpBError`, each moving every variant across by hand | `#[problem(subset_of = (OpAError, OpBError))]` on `HelperError`, which answers as `OpAError` | #1407 |
| The same `Internal(ServerFault)` variant, or a `macro_rules!` adding it, in every `ApiError` enum, with a `From<InternalError>` and a `From` per store error written for each | one `ApiError` enum of the shared failures, and `#[problem(include)] Server(SharedError)` in each operation's enum, which `?` reaches from `SharedError` and from every error converting into it | #1396 |
| An `ApiError` enum's variants ordered, and a comment asking that nobody reorder them, so a status's joined description reads right | `#[problem(describe(403 = "..."))]` on the enum, with the variants in any order | #1403 |
| `operation_id = "getThing"` on `fn get_thing`, on every route, for a lowerCamelCase document | nothing on the route, and `.operation_id_case(router::operation::OperationIdCase::LowerCamel)` once on the root `Router` | #1395 |
| A second build of the router, through your own `Service` constructor, to get a `Service` for `server::Server::new` after `test::TestClient::new` took the first | `test::TestClient::new(service.clone())`, then `server::Server::new(service)`: a clone shares the built router, its context and its mounted docs | #1390 |
| A `middleware::decompression::Decompression` on each operation that reads a body, or a group split from its resource's head-only operations, so a `GET` or `DELETE` declares no 400, 413 or 415 it never sends | one `Decompression` over the resource's group: it runs and is declared only on the operations reading a body | #1451 |
| One `#[derive(SecurityScheme)]` per scope set on the same carrier, plus a macro implementing `Authenticator`, `Authorizer` and `Authenticates` for each | one scheme per carrier, and `Auth<AnyOf<(Session, Scoped<ApiToken, Write>)>>`: a `security::auth::Scoped` member demands its set of that alternative alone | #1408 |
| Per-suite `get`/`post`/`delete` wrappers that prepend a mount prefix and add `authorization` | `let user = client.at(PREFIX).bearer(&token);`, then `user.get(path)`: a `test::view::ClientView`, whose requests the client and its `test::Coverage` still record; one per credential where two are interleaved | #1437 |
| `format!("/api/v1{path}")` in every `test::TestClient` request | `client.at("/api/v1").get(path)` | #1437 |
| `.cookie("sid", &token)` beside every other `.cookie(..)` in a signed-in test, since a request's own cookies replaced a `with_default_header("cookie", ..)` whole | `test::TestClient::new(service).with_default_cookie("sid", &token)`: a request's own cookies join it, and one named `sid` is sent instead | #1400 |
| A helper splitting a `Set-Cookie` field on `;` to check `HttpOnly`, `SameSite` or `Max-Age=0`, or matching `starts_with("sid=;")` to see a logout clear it | `resp.set_cookie("sid")`, a `test::cookie::TestSetCookie` with each attribute typed, and `resp.assert_cookie_set("sid")` or `resp.assert_cookie_cleared("sid")`, which tell a removal from an empty value; behind `cookie` | #1400 |
| A merge-patch `Nullable<T>` of your own, with hand-written `Deserialize`, `Schema`, `schema::constraints::Numeric` and `Textual` impls | `Nullable<T>` (`schema::Nullable`), still beside `#[serde(default)]`, which the `Schema` derive now refuses to compile without, where a member missing one was listed in `required` | #1411 |
| A `#[derive(HeaderParams)]` group with a `set_cookie: String` field, filled from `Cookie::encode()`, plus an error type and `From` impls routing its `None` into each handler's 500 | `WithHeaders<T, response::cookie::SetCookieHeaders>`, built `cookie.into()` from a `response::cookie::Cookie`: an unencodable cookie answers 500 itself; behind `cookie` | #1393 |
| An `Observer` holding its own clone of a metrics registry the context already owns, cloned out before `build` | read it from the `context` that `Observer::on_response` now receives, as `on_request` does | #1432 |
| An `Interceptor` whose only job is a `Drop` guard decrementing an in-flight gauge, since a request abandoned before its response reached no `Observer` method | `Observer::on_request` +1, and `on_response` / `on_abandoned` −1: exactly one of the two follows each `on_request` | #1399 |
| `<unmatched>` as the method label of a request no operation matched, since `on_response` was handed no method | `exchange.method` (`middleware::Exchange`), the method the request arrived with, matched or not | #1399 |
| A newtype over `Arc<O>` forwarding each `Observer` hook, so one observer installs on two routers, and answering any hook it leaves out with the no-op | `.observe(Arc::clone(&observer))` on each router, or `.observe(boxed)` for a `Box<dyn middleware::Observer<C>>` chosen at runtime: `Arc<O>` and `Box<O>` forward every hook | #1545 |
| A `multipart/form-data` test body framed by hand with `format!("--{BOUNDARY}\r\n...")`, and a `content-type` header naming that boundary | `.multipart(test::multipart::TestMultipart::new().file(..))` on the `test::TestRequest`, or a value whose type derives `MultipartForm`; behind `multipart` | #1419 |
| `origins.fold(Csrf::new(), \|c, o\| c.trusting_origin(o))` | `middleware::csrf::Csrf::new().trusting_origins(origins)`, which takes what `Cors::allow_origins` takes | #1420 |
| A credential type wrapping `Result<Account, StoreError>`, so a lookup failure that is no outage could reach a 500, and an authorizer admitting its `Err` unchecked | `type Error = AuthError;` on the `security::Authenticator`, an `ApiError` holding `error::rejection::AuthRejection` in a transparent variant beside its own 500, and `?` inside `authenticate` | #1421 |
| `auth.into_inner().resolve()?` at the top of every protected handler, unwrapping that deferred failure | `auth.into_inner()`: the guard already answered with the authenticator's error | #1421 |
| A `QueryParams` field `diet: Option<String>`, split on `,` by hand and described as free text | `diet: Vec<Diet>` for `?diet=a&diet=b`, or `#[param(explode = false)] diet: Vec<Diet>` for one `?diet=a,b`; no pair is the empty list. Unlike the splitter, an item is not trimmed and an empty one is kept, so `?diet=` is a 400 for an enum | #1424 |
| `Router::problem_members::<M>()` and `impl error::members::ProblemMembers for M` | `Router::problems::<P>()` and `impl error::members::ProblemPolicy for P`, with `type Members = M` and `fn members(cx) -> M` returning what `for_problem` did | #1422 |
| An `ApiError` re-implementing a Kynos rejection only to give it the application's `type` and title | `ProblemPolicy::identity`, naming them by `ProblemOrigin` and status for every problem Kynos would send as `about:blank` | #1422 |
| `.problem_type::<T>()` on every Kynos interceptor, and an application interceptor wrapping one to add its members, only so its refusal matches the rest | one `Router::problems::<P>()`, whose identity for `ProblemOrigin::Refusal` and members reach every refusal an interceptor Kynos ships answers with; `problem_type` stays the per-interceptor override | #1422 |
| `cx.headers()["x-request-id"]`, or another read of `cx.method()`, `cx.uri()` or `cx.extensions()`, in what is now `ProblemPolicy::members` | the same through the `Option` each now returns, `None` for an interceptor's refusal and a recovered panic: `cx.headers().and_then(\|headers\| headers.get("x-request-id"))` | #1422 |
| A `const fn as_str` on an enum matching each variant to the name its `#[serde(rename_all)]` writes, plus a test that it agrees with serde | `#[derive(kynos::ParamValue)]` on the enum, and `status.as_str()` with `schema::UnitEnum` imported, which the prelude leaves out; that `as_str` is not `const` | #1431 |
| `const ALL: [Self; N]` and `ALL.into_iter().find(\|v\| v.as_str() == s)` | `T::VARIANTS` with `schema::UnitEnum` imported, or `s.parse()` through the `FromStr` the same derive implements | #1431 |
| `#[problem(type = "<base literal>removed")]` beside a `const` base, and a test that the two agree | `#[problem(base = PROBLEM_BASE, slug = "removed")]` on a struct, or `slug = "removed"` on a variant under its enum's `base` | #1425 |
| `-> Router<App, impl PanicPolicy, impl Sized + use<>, impl Sized + use<>>`, the `use<>` only so a call on a temporary compiles | `-> router::sealed::Sealed<App>`, and `.seal()` last in the body | #1435 |
| `middleware::security_headers::SecurityHeaders<false, true>`, or any other pair of `bool`s, in a type naming one | `SecurityHeaders<NoHsts, DenyFraming>`, each marker from `middleware::security_headers`: `Hsts` or `NoHsts` first, `DenyFraming` or `NoDenyFraming` second; `SecurityFields` takes the same two | #1435 |
| An `assert_code` helper comparing `content-type` and `body["code"]` | `resp.assert_problem_extension("code", code)`, which also holds `Content-Type` to `application/problem+json`, chained after `resp.assert_problem(status, type_uri)` | #1438 |
| `assert!(resp.header(name).is_some())`, whose failure names neither the request nor the field | `resp.assert_has_header(name)` | #1438 |
| `header(..).to_ascii_lowercase().contains("authorization")`, which `X-Authorization` also passes | `resp.assert_header_lists("access-control-allow-headers", "authorization")`, which compares whole list elements across every field line | #1438 |
| `assert!(resp.header("content-type").unwrap().starts_with("text/plain"))`, which `text/plainer` also passes | `resp.assert_content_type("text/plain")`, which compares the media type's essence in any case, its parameters aside | #1438 |
| `let body: Value = resp.json(); body["token"].as_str().expect("token")` | `resp.json_at::<String>("/token")`, an RFC 6901 pointer; behind `json` | #1438 |
| A driver sending five hand-built requests (wrong media type, malformed, oversized, stalled and schema-violating bodies), copied once per credential | `client.assert_body_rejections(\|\| client.post(path).bearer(&token)).await`, or `assert_body_rejections_violating(template, &body)` where no type mismatch breaks the schema | #1440 |
| `"x".repeat(3 * 1024 * 1024)` to pass the default body limit | nothing: `assert_body_rejections` sends a body that never ends, which the operation's own limit cuts off one octet past it | #1440 |
| `to_json()` through a `serde_json::Value` and `to_string_pretty` plus `'\n'`, compared with a committed file and rewritten under an environment variable | `test::document::assert_file_matches(path, &document)`, over `Document::to_canonical_json`; `KYNOS_UPDATE_DOCUMENTS=1` rewrites the file and fails the run | #1441 |
| A hand `impl Schema` building a string `openapi::SchemaObject` for a type `FromStr` and `Display` carry as text, restating its doc comment and component name, and an empty `impl schema::ParamValue` beside it | `#[derive(Schema, ParamValue)]` with `#[schema(string, min_length = .., examples(".."))]` on the type; serde converting through `#[serde(into = "String", try_from = "String")]`, or written by hand through `collect_str` and `FromStr` | #1410 |
| A `QueryParams` field `deleted: Option<bool>`, `.unwrap_or(false)` in each handler, and "(default false)" in its doc | `#[param(default = false)] deleted: bool`, or `#[param(default = DEFAULT_LIMIT)]` naming a `const`: the absent parameter binds it, and the description states it as the schema's `default` | #1412 |
| The same paging fields, bounds and docs copied into every query group, and `PageParams { cursor: p.cursor, limit: p.limit }` rebuilt in each handler | `#[param(flatten)] page: PageParams` in each group, then `p.page` | #1412 |
| `#[derive(Schema, PathParams)] struct SessionPath { id: Uuid }` and `Path(SessionPath { id }): Path<SessionPath>`, for a route of one variable | `Path(id): Path<Uuid>`, any `ParamValue`; a group's field doc comment is still where the parameter is described | #1413 |
| A `governor` limiter checked at the top of each handler, keyed on the authenticated account | `.guard_first()`, then `.intercept(RateLimit::new(Quotas::new(middleware::rate_limit::key::ByPrincipal::new(\|Auth(account): &Auth<S>\| ..), store)))`, which is spent before the body is read | #1423 |
| A hand-rolled 429 variant for a limit keyed on a body field | a `RateLimit` over `Quotas::new(middleware::rate_limit::key::ByHandler, store)` in the context, `limit.spend(&username).await?` in the handler, and a `#[problem(transparent, from)]` variant holding `middleware::rate_limit::refusal::RateLimited<T>` | #1423 |
| An enum mirroring `http::forwarded::ProxyHeader`, a `match` over its lowercase names, and a mapping back to Kynos's | `value.parse::<http::forwarded::ProxyHeader>()`, which reads `forwarded` or `x-forwarded-for` in any letter case | #1429 |
| A `contains('/')` check widening a bare address with `Network::new(address, 32 \| 128)` before `http::forwarded::TrustedProxies::parse_networks` | `parse_networks(header, entries)` alone, which reads a bare address as its host, or `http::forwarded::Network::host(address)`; unlike before, `10.1.2.3/8` is refused, not widened to `10.0.0.0/8` | #1429 |
| A configuration struct holding `Vec<Network>` and its own header enum, only so a test can compare it | the `http::forwarded::TrustedProxies` itself, which compares with `==` as configured, its networks in any order | #1429 |
| `#[header(value = "v1")]` beside `const API_VERSION: &str = "v1"` | `#[header(value = API_VERSION)]` on the same `()` field, checked at compile time as the literal was | #1430 |
| A `HeaderParams` group of `String` fields filled from constants by a hand-written `Interceptor` on every response, described as any string | `()` fields under `#[header(value = CONST)]`, and `.intercept(middleware::stamp::Stamp::new(group)?)` first: encoded once, described as each value, and it replaces a value a handler set | #1430 |
| `-> Group<App, Propagate, (), Cons<BodySize, Cons<BodySize, ()>>>`, copied from what each route's own interceptor is | `-> Group<App>`: `Group` takes three parameters, the group's own interceptors last, and `mount` returns `Self` | #1416 |
| Relying on the compiler to refuse an operation's own interceptor colliding with a `Group::intercept` after the `mount`, or with a router's over the group | nothing: `validate`, `openapi` and `build` refuse it with `router::error::RouterError::InterceptorsCollide`; a `Group::intercept` before the `mount` is still the compiler's. An operation pushed into an `Endpoints` under a colliding scope, which used to build, is refused too | #1416 |

## 0.5 to 0.6

| If you wrote | Write instead | Issue |
| --- | --- | --- |
| A coverage record of your own, with its own template matcher, for responses no `test::TestClient` received | `test::Coverage::record` | #1152 |
| A loopback socket, a hand-written request head and a status-line parser, to test what a configured server's timeouts answer | `test::TestClient::through_server`, which sends each request over `server::Server::serve_io` | #1152 |
| The `uuid`, `time-chrono`, `time-jiff`, `decimal-rust` or `decimal-big` feature | `uuid1`, `time-chrono04`, `time-jiff02`, `decimal-rust1` or `decimal-big04`: each names the crate major its impls are for, so the next major arrives beside it | #1214 |
| `#[derive(prost::Message)]` alone on a `Protobuf<T>` message, or a `prost` pinned to the version Kynos compiled | `#[derive(prost::Message, ProtobufMessage)]`, or `type_attribute(".", "#[derive(kynos::ProtobufMessage)]")` in `prost-build`: `extract::body::protobuf::Message` is Kynos's, and the `prost` it calls is your own: any version whose `Message` has `decode(impl Buf)` over `bytes` 1 and `encode_to_vec`, named `::prost` or by the type's `#[prost(prost_path = "...")]` | #1215 |
| Two `routes!` lists mounted one after the other, because one took at most sixteen operations | one `routes![..]`, of any length | #1275 |
| A `code` field on every failure, filled by a constructor and declared as a plain `string` | `#[problem(extension(code = CONST))]` on the variant: sent on every occurrence, and declared a JSON Schema `const` | #1273 |
| A oneshot, a `JoinHandle` and an address struct around `tokio::spawn(bound.serve())` | `server::BoundServer::spawn`, whose `server::Running` reads `local_addr()` and awaits `shutdown()` | #1280 |
| `#[tracing::instrument]` spans of your own that carry no request id | `middleware::trace::Trace::new().span(&[..])` intercepted after the `middleware::request_id::RequestId`: one `request` span carrying `request_id`, which every event and span beneath it inherits | #1279 |
| A literal `#[schema(maximum = 200)]` beside the `const` it must stay equal to | `#[schema(maximum = MAX_LIMIT)]`: a numeric or count bound names the `const` | #1146 |
| `.header("authorization", &format!("Bearer {token}"))` | `test::TestRequest::bearer(&token)` | #1153 |
| An `assert_code` helper comparing `body["type"]` and a `code` member by hand | `resp.assert_problem(status, type_uri)`, then `resp.problem().extension::<T>("code")` (`test::TestProblem`) | #1151 |
| `assert!(resp.header(name).is_none())`, whose failure names neither the request nor the value | `resp.assert_no_header(name)` | #1150 |
| A raw socket left idle mid-body, or a `body_stream` that never yields, to reach a 408 | `test::TestRequest::stalled_body(media_type)`, which reaches it at once in process; behind `server` | #1359 |

## 0.4 to 0.5

| If you wrote | Write instead | Issue |
| --- | --- | --- |
| Presenting, authenticating and authorizing a credential by hand, then patching the 403's challenge | `security::requirement::ScopeCheckedBy::check_scoped`, which authorizes the scheme's default scopes and the demanded ones in one call | #1000 |
| `extract::body::binary::Binary<M>` to carry a text body under a `text/*` media type | `extract::body::text_as::TextAs<M>`, which checks the body is UTF-8 | #987 |
| A hand-built hyper accept loop around your own transport, buffering each body before routing | `server::Server::serve_io`, which serves any `AsyncRead + AsyncWrite` connection, streams bodies and speaks HTTP/2 | #580 |
| A 403 deleted from the document before asserting coverage, for a scheme whose credential is right or wrong and grants nothing beyond itself | `#[security(forbids = false)]` on the derived scheme: no operation it alone guards declares a 403 | #1001 |
| A credential carrying `Result<_, StoreError>` into every handler, because an authenticator could refuse only with 401 or 403 | `#[security(unavailable)]` on the derived scheme, and `error::rejection::AuthRejection::unavailable::<S>()` from its authenticator: a 503, declared on every operation it guards | #993 |

## 0.3 to 0.4

| If you wrote | Write instead | Issue |
| --- | --- | --- |
| Patching `externalDocs` into the document after the router emits it | `Router::external_docs` | #472 |
| A mount prefix of your own joined into a `Location` with `format!` | the `extract::link::Link<E>` extractor: `Created::at(link.uri(params), body)` renders the target with every `Group` and `nest` prefix applied | #477 |
| `routes![op].0.intercept(..)`, or a second `routes!` only to scope an interceptor to one operation | `routes![list, create.intercept(..)]`: an interceptor after a member is scoped to that operation alone | #470 |
| The same literal in every `#[problem(base = "https://…")]` | a shared `const`: `#[problem(base = crate::PROBLEM_BASE)]` | #458 |
| `FromStr`, `Display` and `schema::ParamValue` written by hand for a field-less enum | `#[derive(kynos::ParamValue)]`, reading and writing the names serde does | #464 |
| A macro re-declaring shared failure variants in every `ApiError` enum | one variant, `#[problem(transparent)] Shared(#[from] SharedError)` | #459 |
| `WithHeaders<E, H>` with an `Option` header that only one failure sets | `#[problem(headers)]` on that failure's one header-group field | #460 |
| A random request-id source of your own | `middleware::request_id::Random`, given to `middleware::request_id::RequestId::source` | #476 |
| An interceptor sending `X-Content-Type-Options: nosniff` and framing denial | `middleware::security_headers::SecurityHeaders`, with `.deny_framing()` | #475 |
| A hand-built schema for a base64 string field | `#[schema(content_encoding = "base64", content_media_type = "…")]` on the field | #463 |
| Response coverage and template matching merged across several test clients by hand | one `test::Coverage`, shared through `test::TestClient::with_coverage(&coverage)` | #479 |
| A raw TCP harness to send a stalled, partial or oversized body | `test::TestRequest::body_stream` with `content_length` | #479 |
| Matching `server::error::ServerError::ShutdownTimeout` to tell a requested shutdown from a failure | `server::error::ServerError::is_requested_shutdown` | #478 |
