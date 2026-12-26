# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.0](https://github.com/getkono/kynos/compare/kynos-macros-v0.6.2...kynos-macros-v0.7.0) - 2026-12-26

### Added

- *(schema)* bound each item and map value with items(...) and values(...)
- *(schema)* bound a map's size with min_properties and max_properties
- *(macros)* let a fixed header value name a const
- *(macros)* derive Scopes on a unit struct naming its scopes
- *(macros)* derive Scope from the names serde writes
- *(macros)* [**breaking**] state that a derived ApiError owns ProblemType and type_uri
- *(macros)* publish a derived ApiError's type URI
- *(params)* [**breaking**] extract a lone path value as Path<T: ParamValue>
- *(schema)* refuse a #[param(flatten)] or #[param(default)] serde is not told
- *(params)* flatten a query group into another with #[param(flatten)]
- *(params)* bind and describe a query parameter's #[param(default = ...)]
- *(schema)* take format on a #[schema(string)] type
- *(schema)* put each #[schema(string)] example through the type's own serde
- *(router)* report a #[schema(string)] example its type refuses as a violation
- *(schema)* derive ParamValue for a #[schema(string)] type through its own text
- *(schema)* describe a string-encoded type with #[schema(string)]
- *(macros)* name a type URI under base with #[problem(slug = ...)]
- *(macros)* expose a derived unit enum's wire names through UnitEnum
- *(macros)* decode a QueryParams Vec<T> field as a list parameter
- *(macros)* [**breaking**] refuse a declared query parameter given more than once
- *(macros)* build an ApiError variant from what converts into a shared enum
- *(macros)* make a transparent ApiError enum a std::error::Error
- *(macros)* let subset_of name several wider ApiError enums
- *(macros)* build a transparent ApiError variant from its held error
- *(macros)* mark a whole ApiError enum transparent to display as it holds
- *(router)* recase the operationIds the framework derives
- *(macros)* mark a route attribute's defaulted operationIds
- *(macros)* write an ApiError status's description with describe
- *(schema)* derive Tagged for a type serde writes under its own tag
- *(macros)* refuse a Nullable field the Schema derive reads without a default
- *(macros)* describe a GET's HEAD with the route attribute's head argument
- *(macros)* forward a Provider struct's types to the context holding it
- *(router)* collect routes! into a nameable Endpoints that keeps its stacks
- *(macros)* mark a Provider field as a scheme's authenticator
- *(router)* [**breaking**] refuse a group mixing guarded and unguarded operations
- *(error)* declare a crate-wide problem base once
- *(macros)* send a failure's delay as Retry-After with #[problem(retry_after)]
- *(extract)* [**breaking**] let a parameter group stand without a Schema derive
- *(security)* [**breaking**] hand the authenticator the request head and a classified credential
- *(macros)* take one wider ApiError variant with #[problem(variant_of)]
- *(macros)* read #[error(transparent)] as #[problem(transparent)]
- *(macros)* derive ParamValue for a newtype through its field
- *(router)* [**breaking**] keep endpoint interceptors out of a mounted Group's type
- *(schema)* let a parameter group name the problem its fields answer with
- *(schema)* [**breaking**] answer a broken declared bound with a whole ConstraintProblem

### Documentation

- *(middleware)* say duplicate interceptor claims are refused
- *(security)* narrow the Scope derive's other claims to derived serde
- *(security)* state the Scope derive's limit on hand-written serde
- *(errors)* rest the about:blank rationale on the None half alone
- point the APIs reached for first at the features that replace workarounds
- *(macros)* say where a forwarding Provider's implementations are written
- *(macros)* say why the QueryParams derive emits no Schema
- *(macros)* say why a one-field named struct under #[serde(transparent)] is a newtype

### Fixed

- pass Clippy on Rust 1.101
- *(macros)* emit the time-chrono04 marker with no let binding
- *(macros)* walk a slug's bytes by iterator, so the walk always ends
- *(macros)* read a required fixed header field where it is encoded
- *(macros)* refuse a scope attribute on an enum serde names
- *(macros)* refuse a scope rename under serde's rename_all
- *(schema)* refuse an untold #[param] key only where serde reads the group
- *(schema)* read the #[param] refusal without let chains, which the MSRV lacks
- *(macros)* [**breaking**] hold an ApiError's kebab-cased type URI name to the slug rule
- *(error)* [**breaking**] refuse a problem_type! slug the ApiError derive refuses
- *(macros)* [**breaking**] refuse an enum-level ApiError title or type
- *(macros)* refuse a slug segment that names another type URI
- *(schema)* keep UnitEnum out of kynos::prelude
- *(macros)* keep a held error's lone branch title under describe
- *(router)* leave range handling out of the HEAD a GET describes
- *(params)* read a query group's problem through its Schema

### Other

- *(schema)* [**breaking**] rename the serde tag trait to SerdeTagged

## [0.6.1](https://github.com/getkono/kynos/compare/kynos-macros-v0.6.0...kynos-macros-v0.6.1) - 2026-11-20

### Added

- *(macros)* warn at a chrono type a derive or route sees under time-chrono04

## [0.6.0](https://github.com/getkono/kynos/compare/kynos-macros-v0.5.0...kynos-macros-v0.6.0) - 2026-11-17

### Added

- *(extract)* [**breaking**] own the protobuf message contract and drop prost from the graph ([#1265](https://github.com/getkono/kynos/pull/1265))
- *(security)* let a carrier declare the request headers it reads beside the credential ([#1329](https://github.com/getkono/kynos/pull/1329))
- *(macros)* give an ApiError variant a constant extension member, declared as const ([#1326](https://github.com/getkono/kynos/pull/1326))
- *(macros)* derive an ApiError enum as a subset of a wider one ([#1291](https://github.com/getkono/kynos/pull/1291))
- *(router)* let routes! take more than sixteen operations ([#1286](https://github.com/getkono/kynos/pull/1286))
- *(schema)* [**breaking**] version-suffixed scalar-format features ([#1263](https://github.com/getkono/kynos/pull/1263))
- *(macros)* [**breaking**] send #[problem(extension)] members through Serialize ([#1199](https://github.com/getkono/kynos/pull/1199))
- *(schema)* name one generic instantiation with name_instantiation! ([#1196](https://github.com/getkono/kynos/pull/1196))
- *(error)* log a derived 5xx ApiError's source chain ([#1179](https://github.com/getkono/kynos/pull/1179))
- *(macros)* let #[schema(as = T)] convert through a function named by via ([#1178](https://github.com/getkono/kynos/pull/1178))
- *(macros)* let #[schema] numeric and count bounds name a const ([#1165](https://github.com/getkono/kynos/pull/1165))
- *(error)* [**breaking**] let a broken declared bound answer with the application's problem type ([#1169](https://github.com/getkono/kynos/pull/1169))

### Fixed

- *(error)* refuse a constant extension member that serializes to null ([#1334](https://github.com/getkono/kynos/pull/1334))
- *(error)* publish a raw-identifier extension field under its unprefixed name ([#1330](https://github.com/getkono/kynos/pull/1330))
- *(extract)* bound each multipart part by its field before reading it ([#1270](https://github.com/getkono/kynos/pull/1270))
- *(macros)* keep the Schema `as` conversion out of the field type's hygiene ([#1192](https://github.com/getkono/kynos/pull/1192))
- *(router)* fail a QUERY without Content-Type and require a QUERY operation's body ([#1177](https://github.com/getkono/kynos/pull/1177))
- *(macros)* keep Reply, MultipartForm and parameter group bindings out of the field type's hygiene ([#1187](https://github.com/getkono/kynos/pull/1187))
- *(macros)* keep ApiError's bindings out of the field type's hygiene ([#1173](https://github.com/getkono/kynos/pull/1173))

## [0.5.0](https://github.com/getkono/kynos/compare/kynos-macros-v0.4.0...kynos-macros-v0.5.0) - 2026-10-31

### Added

- *(macros)* let #[derive(HeaderParams)] set DESCRIBED = false ([#1075](https://github.com/getkono/kynos/pull/1075))
- *(multipart)* [**breaking**] read and write every ParamValue as a text part ([#1013](https://github.com/getkono/kynos/pull/1013))
- *(macros)* let a Reply variant hold a response type such as Created ([#1007](https://github.com/getkono/kynos/pull/1007))
- *(security)* let a guard whose scheme never forbids declare 401 alone ([#1010](https://github.com/getkono/kynos/pull/1010))
- *(security)* let an authenticator answer 503 when its store is unavailable ([#995](https://github.com/getkono/kynos/pull/995))
- *(security)* [**breaking**] challenge an api_key and mutual-TLS 401 ([#932](https://github.com/getkono/kynos/pull/932))

### Documentation

- correct the prose a third audit pass found drifting ([#962](https://github.com/getkono/kynos/pull/962))
- correct the rustdoc a second audit pass found drifting from its code ([#949](https://github.com/getkono/kynos/pull/949))
- align kynos-openapi and kynos-macros rustdoc with the code ([#909](https://github.com/getkono/kynos/pull/909))

### Fixed

- *(macros)* name HeaderParams and CookieParams in their shape refusals ([#1112](https://github.com/getkono/kynos/pull/1112))
- *(macros)* call prelude traits by fully qualified paths in derive expansions ([#1096](https://github.com/getkono/kynos/pull/1096))
- *(macros)* refuse a repeated assets! dir, exclude or warn_over key ([#1074](https://github.com/getkono/kynos/pull/1074))
- *(macros)* name prelude items by their absolute paths in expansions ([#1072](https://github.com/getkono/kynos/pull/1072))
- *(macros)* [**breaking**] declare a problem's extension members in its response ([#1006](https://github.com/getkono/kynos/pull/1006))
- *(macros)* describe an Option<T> parameter by T's schema ([#996](https://github.com/getkono/kynos/pull/996))
- *(security)* [**breaking**] refuse a derived http kind without a token scheme ([#947](https://github.com/getkono/kynos/pull/947))
- *(security)* [**breaking**] challenge a derived http-scheme 401 with its scheme token ([#942](https://github.com/getkono/kynos/pull/942))
- build on the declared MSRV without let-chains ([#937](https://github.com/getkono/kynos/pull/937))
- *(security)* [**breaking**] challenge a bearer scope refusal with insufficient_scope ([#926](https://github.com/getkono/kynos/pull/926))
- *(router)* [**breaking**] refuse two tag types describing one name differently ([#896](https://github.com/getkono/kynos/pull/896))
- *(macros)* tell option-less security kinds given a value to write the bare kind ([#871](https://github.com/getkono/kynos/pull/871))
- *(macros)* name an identifier enum's variants by the side serde reads ([#870](https://github.com/getkono/kynos/pull/870))
- *(macros)* judge a split rename_all_fields by the sides each variant resolves ([#869](https://github.com/getkono/kynos/pull/869))
- *(macros)* [**breaking**] refuse unknown, qualified and repeated keys in security, problem and schema ([#866](https://github.com/getkono/kynos/pull/866))
- *(macros)* describe an identifier enum's skipped variants, which serde still reads ([#862](https://github.com/getkono/kynos/pull/862))
- *(extract)* [**breaking**] refuse a response header group that cannot encode ([#857](https://github.com/getkono/kynos/pull/857))
- *(macros)* [**breaking**] refuse device_authorization_url outside the device flow ([#856](https://github.com/getkono/kynos/pull/856))
- *(macros)* [**breaking**] keep a cookie derive from moving the emitted version when openapi32 is enabled ([#854](https://github.com/getkono/kynos/pull/854))
- *(macros)* merge a variant's one-sided rename_all with rename_all_fields before refusing it ([#850](https://github.com/getkono/kynos/pull/850))
- *(macros)* [**breaking**] refuse a field_identifier enum's catch-all in the Schema derive ([#848](https://github.com/getkono/kynos/pull/848))
- *(security)* [**breaking**] send a realm in the default Basic challenge ([#844](https://github.com/getkono/kynos/pull/844))
- *(macros)* [**breaking**] refuse unknown and repeated keys in every helper-attribute grammar ([#837](https://github.com/getkono/kynos/pull/837))
- *(macros)* [**breaking**] refuse a bodied Reply variant at 204, 205 or 304 ([#835](https://github.com/getkono/kynos/pull/835))
- *(macros)* [**breaking**] make MultipartForm's decoder agree with the schema it publishes ([#826](https://github.com/getkono/kynos/pull/826))
- *(macros)* keep a doc comment's Markdown indentation in emitted descriptions ([#811](https://github.com/getkono/kynos/pull/811))
- *(macros)* refuse a tagged enum with no described variant ([#810](https://github.com/getkono/kynos/pull/810))
- *(macros)* report an overflowing assets! warn_over as malformed ([#807](https://github.com/getkono/kynos/pull/807))
- *(macros)* describe an undocumented Reply status by its class, not as a success ([#806](https://github.com/getkono/kynos/pull/806))
- *(macros)* [**breaking**] refuse a #[kynos::operation] method the router cannot mount ([#809](https://github.com/getkono/kynos/pull/809))
- *(multipart)* escape rejection keys as RFC 6901 pointers ([#657](https://github.com/getkono/kynos/pull/657))
- *(params)* [**breaking**] refuse a path value that cannot address its route in relative_uri ([#646](https://github.com/getkono/kynos/pull/646))

### Performance

- *(extract)* borrow path captures and decode only declared query values ([#910](https://github.com/getkono/kynos/pull/910))
- *(multipart)* cut the per-part allocations of a multipart round trip ([#917](https://github.com/getkono/kynos/pull/917))

## [0.4.0](https://github.com/getkono/kynos/compare/kynos-macros-v0.3.0...kynos-macros-v0.4.0) - 2026-10-13

### Added

- *(macros)* declare a fixed header value with #[header(value = "...")]
- *(schema)* [**breaking**] name each generic instantiation the Schema derive describes
- *(macros)* describe a string field's content with content_encoding and content_media_type
- *(macros)* let an ApiError failure send its own header group
- *(schema)* describe a field as another type with #[schema(as = T)]
- *(schema)* [**breaking**] enforce a map key's pattern ([#528](https://github.com/getkono/kynos/pull/528))
- *(schema)* [**breaking**] enforce the pattern field constraint ([#526](https://github.com/getkono/kynos/pull/526))

### Documentation

- *(schema)* qualify the mutual-reference panic to inlined instantiations
- *(schema)* document content_encoding and content_media_type on a field
- badge every feature-gated item with its feature on docs.rs ([#518](https://github.com/getkono/kynos/pull/518))
- *(agents)* state the runtime and placeholder rules the gates enforce
- *(schema)* state how a member is named, and the split rename refusal

### Fixed

- *(schema)* [**breaking**] name a generic instantiation's const arguments by their values
- *(params)* carry a path, header or cookie field's #[schema] bounds into its parameter
- *(macros)* refuse `as` on an internally tagged newtype variant's payload
- *(params)* carry a QueryParams field's #[schema] bounds into its parameter ([#548](https://github.com/getkono/kynos/pull/548))
- *(macros)* drop the run of spaces inside two SecurityScheme refusals ([#540](https://github.com/getkono/kynos/pull/540))
- *(schema)* refuse a recursive generic type instead of overflowing the stack ([#516](https://github.com/getkono/kynos/pull/516))
- *(extract)* [**breaking**] enforce declared bounds in JSON Lines, QueryString, map keys and multipart ([#517](https://github.com/getkono/kynos/pull/517))
- *(schema)* [**breaking**] enforce derived field constraints in Json and Form ([#456](https://github.com/getkono/kynos/pull/456))
- *(macros)* name both sides of a PathParams template mismatch ([#498](https://github.com/getkono/kynos/pull/498))
- *(security)* challenge for a Bearer token from derived OAuth2 and OIDC schemes ([#493](https://github.com/getkono/kynos/pull/493))
- *(macros)* validate header and cookie wire names ([#483](https://github.com/getkono/kynos/pull/483))
- *(cookie)* describe a derived cookie as style: cookie under openapi32 ([#451](https://github.com/getkono/kynos/pull/451))
- *(macros)* accept a split rename whose written side serde also reads
- *(macros)* [**breaking**] refuse a split rename whose sides differ in MultipartForm
- *(macros)* [**breaking**] name a raw identifier and a split rename as serde does, and refuse a rename no schema is true of

### Other

- *(extract)* [**breaking**] move QueryString into its own querystring module
- *(security)* [**breaking**] move basic-auth Credentials into security::carrier

## [0.3.0](https://github.com/getkono/kynos/compare/kynos-macros-v0.2.0...kynos-macros-v0.3.0) - 2026-09-27

### Documentation

- *(macros)* limit the parameter-property name claim to fields no Kynos attribute renames
- *(macros)* name parameters by the Schema derive's case rule, not serde's
- *(macros)* list what the parameter derives refuse
- *(params)* state the ParamValue bound and drop the #216 notes
- *(macros)* say the path capture lookup sits behind an ordered check
- *(macros)* link the QueryParams object-field limit to #216
- *(macros)* state the object-field limit of the QueryParams derive
- *(macros)* say the path parameter check is ordered
- *(macros)* state what the parameter derives actually check
- *(macros)* name the two shapes serde lends every key in the Schema rustdoc
- *(schema)* state the tag, transparent and two-refusal cases of ClosedFlatten
- *(schema)* state which flattened types a closed object admits
- *(macros)* list where the Schema derive refuses a wire-form override
- *(schema)* state the transparent override scan by each direction's single pick

### Fixed

- *(macros)* refuse serde alias and read rename_all in the parameter derives
- *(params)* [**breaking**] bound each parameter field by ParamValue
- *(macros)* [**breaking**] describe a struct's serde tag, and refuse it where no schema is true
- *(macros)* withhold ClosedFlatten from a struct carrying a serde tag
- *(schema)* [**breaking**] bound a closed object's flattened field by ClosedFlatten
- *(macros)* refuse a wire-form override on a flattened PhantomData serde reads
- *(macros)* scan a transparent struct only through the field serde picks per direction

### Other

- *(schema)* [**breaking**] move the flatten markers to kynos::schema::flatten

## [0.2.0](https://github.com/getkono/kynos/compare/kynos-macros-v0.1.0...kynos-macros-v0.2.0) - 2026-09-24

### Documentation

- *(macros)* scope the flattened-field refusal to fields the skip rule checks
- *(macros)* restate why positional_members reads skip attributes
- *(macros)* state the tuple-member skip exemptions
- *(macros)* carve the flattened and unwritten cases out of the skip rule
- *(macros)* state rule 30's open-field half by the AdmitsAny bound
- *(schema)* record how a variant name two variants share is described
- *(macros)* list the deny_unknown_fields refusals beside their snapshots
- *(macros)* list a skipped adjacently tagged payload as refused, with its snapshot
- *(macros)* bind the newtype comparison to the component name alone
- *(schema)* state what open takes and drops where it is written
- *(errors)* say what the branch title is, and where the dedup drops it

### Fixed

- *(schema)* let a map of Unchecked values sit open beside a field serde never reads
- *(macros)* bound an open field beside a field serde never reads by AdmitsAny
- *(schema)* let an Unchecked map payload be flattened as an open map
- *(macros)* describe a variant name two variants share under the first alone
- *(macros)* describe every name serde reads a variant under
- *(macros)* describe every name serde reads a field under
- *(macros)* close each externally tagged object branch to its variant key
- *(macros)* refuse only a flattened open field for being in a closed object
- *(macros)* close an object serde reads under deny_unknown_fields
- *(macros)* describe a PhantomData member as the null serde writes
- *(macros)* check an adjacent skipped payload on every described variant
- *(macros)* count a tuple's minItems only up to its last member serde does not default
- *(macros)* scan a transparent tuple only on the member serde picks
- *(macros)* honour a container default on a tuple struct
- *(macros)* refuse a skipped adjacently tagged newtype payload that is not an Option
- *(macros)* say the transparent refusal compares fields, not schemas
- *(macros)* refuse a transparent struct only where serde's two picks differ
- *(macros)* recognise a PhantomData a macro wraps in a group
- *(macros)* refuse a transparent struct by the field serde picks each way
- *(macros)* refuse a transparent struct serde may read and write through different fields
- *(macros)* describe a transparent struct by its one described field
- *(macros)* refuse a container serde reads or writes through another type
- *(macros)* name the working remedy for a flattened map and struct alike
- *(macros)* decide a flattened field by open alone, whatever default it carries
- *(macros)* let a flattened open map skip itself on write
- *(macros)* describe no Flatten claim for a variant serde never writes
- *(macros)* [**breaking**] hold a tagged newtype variant's payload to Flatten
- *(macros)* allow #[schema(open)] only over a map
- *(macros)* read serde's transparent before claiming Flatten
- *(macros)* read the `open` key without a let chain
- *(macros)* flatten only what names its own members
- *(kynos)* narrow each derived error response to the type it publishes
- *(macros)* unindent the paragraph rustdoc reads as a code block

## [0.1.0](https://github.com/getkono/kynos/releases/tag/kynos-macros-v0.1.0) - 2026-08-29

### Added

- *(openapi)* [**breaking**] keep `openapi32` additive for a downstream `match`
- *(assets)* mint a validator per stored content coding
- *(kynos)* compile a directory into the binary as described operations
- *(kynos)* [**breaking**] let a scheme say where its credential is carried
- *(kynos)* [**breaking**] let a multipart form travel in both directions
- *(macros)* expand the Tag derive into its metadata
- *(macros)* expand the SecurityScheme derive into its scheme
- *(macros)* expand the Reply derive into a response
- *(macros)* expand the ApiError derive into its problem
- *(macros)* expand the Schema derive into a description
- *(macros)* expand each parameter derive into an implementation
- *(kynos)* [**breaking**] let conflicting interceptors fail to compile
- *(kynos)* let a short circuit name the statuses it answers with
- *(macros)* parse and validate the reply attribute
- *(macros)* [**breaking**] reject a format annotation on a field
- *(macros)* parse and validate the problem attribute
- *(kynos)* [**breaking**] make an async fn mountable
- *(macros)* derive one Provides implementation per context field
- *(macros)* expand every derive to a placeholder implementation
- *(macros)* generate typed endpoint uris
- *(response)* add typed response header contracts
- make panic recovery a static policy
- *(macros)* add the procedural macro surface
- *(openapi)* add the OpenAPI 3.1 and 3.2 document model

### Documentation

- correct what a v0.1.0 reader would be misled by
- *(macros)* let the OPTIONS attribute say what now answers a preflight
- *(macros)* stop the derive documentation promising what it does not do

### Fixed

- *(macros)* [**breaking**] refuse a 3.2-only member rather than dropping it
- *(assets)* keep a coding whose base is not a resource
- *(kynos)* send the charset RFC 7617 asks a basic challenge to name
- *(macros)* emit the oauth2 flows the attribute declared
- *(macros)* stop a route's tag being parsed and discarded
- run the compile-fail suite in CI, and stop three signatures freezing wrong
- *(openapi)* stop dropping a responses object and shuffling violations
- *(macros)* let the generic operation attribute keep its own argument
- *(macros)* correct three ways a derive misreads or mis-emits

### Other

- *(kynos)* [**breaking**] split the parameter groups' two directions into traits
- *(macros)* [**breaking**] name the typed uri for what it renders
- *(macros)* [**breaking**] name each parameter derive after its trait
- *(kynos)* [**breaking**] give each extractor its own rejection
- *(kynos)* [**breaking**] make the escape hatches usable and the schemes describable
