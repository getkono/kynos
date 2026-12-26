//! Every derive expands to a well-formed implementation.
//!
//! What is checked is that each expansion *compiles* and that the trait is
//! actually implemented — which is the difference between a derive that emits a
//! well-formed body and one that panics the compiler at expansion time. Until
//! that difference existed, no example, doctest or compile-fail case could name
//! a user type at all.
//!
//! A derive is a type-level surface, so what a derived decoder does is not
//! checked here, with recorded exceptions, which no other target exercises:
//! the path, query, header and cookie decoders' refusal of a value that breaks
//! a bound; the query decoder's refusal of a declared value that is not UTF-8,
//! and its decoding of `+` as a space and of an escaped `+` as a `+`; the
//! query decoder's binding of an absent defaulted parameter and of a flattened
//! group, and the router's refusal of a default breaking its bounds or a name
//! a flattened group repeats; the cookie decoder's refusal of a
//! declared cookie that is not ASCII; the header decoder's refusal of a missing required header or a value that is not
//! ASCII, its reading of an absent optional header as `None`, the value a
//! fixed header is written, compared and described as, and the 500 a value
//! that is no field value is refused with; the text a derived `ParamValue`
//! reads and writes; the scope a derived `Scope` names each variant; the
//! octets a derived `ProtobufMessage` reads and writes,
//! and the syntax error it makes of a body `prost` refuses; the response a
//! derived `Reply` or `ApiError` writes, and the type URI an `ApiError`
//! publishes beside it; and a derived carrier's reading of
//! its `reads` group beside the credential.
//! Their tests call the derived code directly, with no server. What *is*
//! checked beyond compiling is the description a derive emits.

#![cfg(feature = "macros")]
#![allow(dead_code)]

use kynos::{
    ApiError, HeaderParams, ParamValue, PathParams, QueryParams, Reply, Schema, SecurityScheme,
    Tag,
    extract::params::{
        header::HeaderParams, path::PathParams as PathParamsTrait,
        query::QueryParams as QueryParamsTrait,
    },
    response::{IntoResponse, Responses},
    router::operation::Tag as TagTrait,
    schema::{ParamValue as ParamValueTrait, Schema as SchemaTrait, UnitEnum, UnknownVariant},
    security::{
        SecurityScheme as SecuritySchemeTrait,
        carrier::{
            ApiKey, BearerToken, Carries, Credentials, PeerCertificates, SchemeCredentials,
            presented::{MalformedReason, Presented},
        },
    },
};

#[derive(Schema, serde::Serialize)]
struct User {
    id: u64,
    name: String,
}

/// An internally tagged enum, which is the shape that becomes a
/// `discriminator`. The derive reads serde's attributes rather than asking for
/// the same facts twice.
#[derive(Schema, serde::Serialize)]
#[serde(tag = "kind")]
enum Shape {
    Circle { radius: f64 },
    Square { side: f64 },
}

/// A generic type mangles each instantiation's component name from its
/// arguments', so the derive must carry the generics through rather than
/// assuming there are none.
#[derive(Schema)]
struct Page<T> {
    items: Vec<T>,
    total: u64,
}

#[derive(PathParams)]
struct UserPath {
    user_id: u64,
}

#[derive(QueryParams)]
struct ListQuery {
    page: u32,
    #[param(rename = "per_page")]
    per: u32,
}

#[derive(HeaderParams)]
struct Conditional {
    #[header(rename = "If-None-Match")]
    if_none_match: String,
}

/// A transport concern rather than an API input: decoded, and left out of the
/// description.
#[derive(HeaderParams)]
#[header(described = false)]
struct Provenance {
    #[header(rename = "Origin")]
    origin: Option<String>,
    #[header(rename = "Referer")]
    referer: Option<String>,
}

#[cfg(feature = "cookie")]
#[derive(kynos::CookieParams)]
struct Session {
    #[cookie(rename = "session_id")]
    session: String,
}

/// A multipart body travels in both directions from one declaration, and each
/// arity a field's type can declare is exercised: one part, none or one, and
/// one per element.
#[cfg(feature = "multipart")]
#[derive(Schema, kynos::MultipartForm)]
struct Upload {
    name: String,
    caption: Option<String>,
    #[serde(default)]
    images: Vec<kynos::extract::body::multipart::FilePart>,
}

/// A protobuf message, which `prost` encodes and Kynos only carries.
#[cfg(feature = "protobuf")]
#[derive(Clone, PartialEq, prost::Message, kynos::ProtobufMessage)]
struct Sample {
    #[prost(uint64, tag = "1")]
    value: u64,
    #[prost(string, tag = "2")]
    series: String,
}

/// `prost` reached through a re-export under another name, as a renamed
/// dependency or another crate's re-export names it: both derives follow the
/// one `prost_path`.
#[cfg(feature = "protobuf")]
mod reexporting {
    pub(crate) use prost as protobuf;
}

#[cfg(feature = "protobuf")]
#[derive(Clone, PartialEq, prost::Message, kynos::ProtobufMessage)]
#[prost(prost_path = "crate::reexporting::protobuf")]
struct ReexportedSample {
    #[prost(uint64, tag = "1")]
    value: u64,
}

#[derive(Tag)]
#[tag(name = "users", description = "Managing user accounts")]
struct Users;

/// With no `name`, the tag is its own identifier — so there is no string to
/// misspell.
#[derive(Tag)]
struct Admin;

#[derive(SecurityScheme)]
#[security(bearer, name = "BearerAuth", credential = String)]
struct BearerAuth;

/// Cookie authentication needs no new type and no `cookie` feature: a scheme
/// is pure description, and the authenticator parses the header itself.
#[derive(SecurityScheme)]
#[security(api_key(in = "cookie", name = "session"))]
#[security(name = "SessionCookie")]
struct SessionCookie;

#[derive(SecurityScheme)]
#[security(basic)]
struct BasicLogin;

#[derive(SecurityScheme)]
#[security(http(scheme = "Digest"))]
struct DigestLogin;

#[derive(SecurityScheme)]
#[security(mutual_tls)]
struct PartnerCertificate;

/// A deployment that may run with no credentials configured hands absence to
/// its authenticator rather than answering 401 before asking it.
#[derive(SecurityScheme)]
#[security(bearer, carrier = optional)]
struct OptionalBearer;

#[derive(SecurityScheme)]
#[security(oauth2(client_credentials(token_url = "https://auth.example.com/token")))]
struct Delegated;

#[derive(SecurityScheme)]
#[security(openid_connect(url = "https://auth.example.com/.well-known/openid-configuration"))]
struct Federated;

/// The scopes `Audited` demands, named by a type rather than by strings.
#[derive(Clone, Copy)]
enum Grant {
    Audit,
    ReadReports,
}

impl kynos::security::Scope for Grant {
    fn name(&self) -> &'static str {
        match self {
            Self::Audit => "audit",
            Self::ReadReports => "reports:read",
        }
    }
}

/// A scheme naming its scope type once, and its default scopes as values of it.
#[derive(SecurityScheme)]
#[security(bearer, scope = Grant, scopes(Grant::Audit, Grant::ReadReports))]
struct Audited;

/// The whole `#[problem(...)]` grammar, so the expansion is exercised by a
/// compiled use rather than only by compile-fail cases.
///
/// `detail` comes from `Display`, which is why `thiserror` sits alongside: the
/// `#[error("...")]` a Rust reader sees is the sentence an API consumer gets.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum StoreError {
    #[error("no user with id {id}")]
    #[problem(status = 404, title = "User not found")]
    NotFound {
        #[problem(extension)]
        id: u64,
        trace: String,
    },

    #[error("that email is already registered")]
    #[problem(status = 409, type = "https://errors.example.com/email-taken")]
    Conflict,
}

/// Each source of a variant name the `Schema` derive reads: the container's
/// `rename_all`, a variant's own `rename`, and an `alias` serde reads alone.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Schema,
    ParamValue,
    kynos::Scope,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Checking,
    #[serde(alias = "metadata")]
    AwaitingMetadata,
    #[serde(rename = "SEEDING")]
    Seeding,
}

/// A derived `ParamValue` is what a parameter field's bound asks for.
#[derive(Schema, QueryParams)]
struct PhaseQuery {
    phase: Option<Phase>,
}

/// A group deriving `Schema` and no serde, so the probe the `Schema` derive
/// emits for each `#[param(default)]` and `#[param(flatten)]` serde is not
/// told resolves to a group serde does not read, under Clippy.
#[derive(Schema, QueryParams)]
struct UnreadPage {
    #[param(default = 50)]
    limit: u32,
}

#[derive(Schema, QueryParams)]
struct UnreadListing {
    #[param(flatten)]
    page: UnreadPage,
    #[param(default = false)]
    deleted: bool,
}

#[derive(Reply)]
enum CreateReply {
    #[reply(status = 201, description = "the user as stored")]
    Created(User),
    #[reply(status = 409)]
    Conflict,
}

fn implements_schema<T: SchemaTrait>() {}
fn implements_path_params<T: PathParamsTrait>() {}
fn implements_query_params<T: QueryParamsTrait>() {}
fn implements_header_params<T: HeaderParams>() {}
#[cfg(feature = "cookie")]
fn implements_cookie_params<T: kynos::extract::params::cookie::CookieParams>() {}
fn implements_param_value<T: ParamValueTrait>() {}
fn implements_unit_enum<T: UnitEnum>() {}
fn implements_tag<T: TagTrait>() {}
fn implements_scope<T: kynos::security::Scope>() {}
fn implements_scopes<T: kynos::security::auth::Scopes>() {}
fn implements_security_scheme<T: SecuritySchemeTrait>() {}
fn implements_responses<T: IntoResponse + Responses>() {}
#[cfg(feature = "multipart")]
fn implements_multipart<
    T: kynos::extract::body::multipart::FromMultipart
        + kynos::response::codec::multipart::IntoMultipart,
>() {
}
#[cfg(feature = "protobuf")]
fn implements_protobuf_message<T: kynos::extract::body::protobuf::Message>() {}

#[test]
fn every_derive_implements_its_trait() {
    implements_schema::<User>();
    implements_schema::<Shape>();
    implements_schema::<Page<u32>>();
    implements_path_params::<UserPath>();
    implements_query_params::<ListQuery>();
    implements_query_params::<PhaseQuery>();
    implements_query_params::<UnreadListing>();
    implements_schema::<UnreadListing>();
    implements_param_value::<Phase>();
    implements_unit_enum::<Phase>();
    implements_header_params::<Conditional>();
    #[cfg(feature = "cookie")]
    implements_cookie_params::<Session>();
    #[cfg(feature = "multipart")]
    implements_multipart::<Upload>();
    #[cfg(feature = "protobuf")]
    implements_protobuf_message::<Sample>();
    #[cfg(feature = "protobuf")]
    implements_protobuf_message::<ReexportedSample>();
    implements_tag::<Users>();
    implements_tag::<Admin>();
    implements_scope::<Phase>();
    implements_scope::<Permission>();
    implements_scopes::<Auditing>();
    implements_scopes::<AuditOnly>();
    implements_security_scheme::<BearerAuth>();
    implements_security_scheme::<SessionCookie>();
    implements_responses::<StoreError>();
    implements_responses::<CreateReply>();
}

/// A derived `Message` is `prost`'s encoding and `prost`'s decoding, and a
/// body `prost` refuses is a syntax error carrying `prost`'s own sentence.
#[cfg(feature = "protobuf")]
#[test]
fn a_derived_protobuf_message_is_the_one_prost_reads_and_writes() {
    use kynos::extract::body::{codec::DecodeError, protobuf::Message};

    let sample = Sample {
        value: 7,
        series: "cpu".to_owned(),
    };
    let encoded = Message::encode(&sample);

    assert_eq!(encoded, prost::Message::encode_to_vec(&sample));
    assert_eq!(encoded.capacity(), encoded.len());
    assert_eq!(
        <Sample as Message>::decode(bytes::Bytes::from(encoded)),
        Ok(sample)
    );

    // Field 1, varint wire type, and then no varint: the buffer ends first.
    let truncated = bytes::Bytes::from_static(&[0x08]);
    let prost_says = <Sample as prost::Message>::decode(truncated.clone())
        .expect_err("a truncated message")
        .to_string();
    assert_eq!(
        <Sample as Message>::decode(truncated),
        Err(DecodeError::Syntax(prost_says))
    );
}

/// The signature a signed request carries beside its bearer token.
#[derive(HeaderParams)]
struct RequestSignature {
    #[header(rename = "Signature")]
    signature: String,
}

/// A carrier reading a header beside its credential.
#[derive(SecurityScheme)]
#[security(bearer, reads = RequestSignature)]
struct SignedRequest;

/// The same, handing absence to the authenticator.
#[derive(SecurityScheme)]
#[security(bearer, carrier = optional, reads = RequestSignature)]
struct OptionalSignedRequest;

/// A hand-written carrier's declaration, written by the derive alone.
#[derive(SecurityScheme)]
#[security(bearer, carrier = manual, reads = RequestSignature)]
struct ManualSignedRequest;

/// A group that reads headers it does not describe.
#[derive(SecurityScheme)]
#[security(bearer, reads = Provenance)]
struct ProvenancedBearer;

fn presents<S: Carries<Presented = P>, P>() {}

/// Each scheme kind is read back as its own credential type, so a kind that
/// fell through to the bearer reader would stop compiling here; an optional
/// carrier reads the same type and hands absence on instead.
#[test]
fn each_scheme_kind_presents_its_own_credential() {
    presents::<BearerAuth, BearerToken>();
    presents::<SessionCookie, ApiKey>();
    presents::<BasicLogin, Credentials>();
    presents::<DigestLogin, SchemeCredentials>();
    presents::<PartnerCertificate, PeerCertificates>();
    presents::<OptionalBearer, BearerToken>();
    presents::<SignedRequest, (BearerToken, RequestSignature)>();
    presents::<OptionalSignedRequest, (BearerToken, RequestSignature)>();

    const {
        assert!(!<BearerAuth as Carries>::OPTIONAL);
        assert!(!<SignedRequest as Carries>::OPTIONAL);
        assert!(<OptionalBearer as Carries>::OPTIONAL);
        assert!(<OptionalSignedRequest as Carries>::OPTIONAL);
    }
}

/// The head of a request carrying `fields`.
fn request_parts(fields: &[(&str, &str)]) -> kynos::http::Parts {
    let fields: Vec<(&str, &[u8])> = fields
        .iter()
        .map(|(name, value)| (*name, value.as_bytes()))
        .collect();
    let mut request = kynos::http::Request::new(kynos::http::body::Body::empty());
    *request.headers_mut() = header_map(&fields);
    request.into_parts().0
}

/// The reason `presented` is malformed, if it is.
fn malformed_for<T>(presented: Presented<T>) -> Option<MalformedReason> {
    match presented {
        Presented::Malformed(malformed) => Some(malformed.reason()),
        Presented::Absent | Presented::Present(_) => None,
    }
}

/// A derived carrier with `reads` decodes the group only beside a well-formed
/// credential: an anonymous request is absent whatever else it carries, and a
/// credential whose group does not decode is malformed.
#[test]
fn a_derived_carrier_reads_its_group_beside_the_credential() {
    let signed = request_parts(&[("authorization", "Bearer t-1"), ("signature", "s-1")]);
    let (token, read) = SignedRequest::present(&signed)
        .require()
        .expect("a signed request is read");
    assert_eq!(token.as_str(), "t-1");
    assert_eq!(read.signature, "s-1");

    for anonymous in [request_parts(&[]), request_parts(&[("signature", "s-1")])] {
        assert!(matches!(
            SignedRequest::present(&anonymous),
            Presented::Absent
        ));
        assert!(matches!(
            OptionalSignedRequest::present(&anonymous),
            Presented::Absent
        ));
    }

    let unsigned = request_parts(&[("authorization", "Bearer t-1")]);
    for read in [
        malformed_for(SignedRequest::present(&unsigned)),
        malformed_for(OptionalSignedRequest::present(&unsigned)),
    ] {
        assert_eq!(read, Some(MalformedReason::AccompanyingHeaders));
    }

    // A malformed credential keeps its own reason; the group is not read.
    let malformed = request_parts(&[("authorization", "Basic dTpw"), ("signature", "s-1")]);
    assert_eq!(
        malformed_for(SignedRequest::present(&malformed)),
        Some(MalformedReason::OtherScheme)
    );
}

/// The header names `S` declares it reads beside its credential, each with
/// whether it is required.
fn declared_reads<S: SecuritySchemeTrait>() -> Vec<(String, Option<bool>)> {
    let mut registry = kynos::schema::registry::Registry::new();
    S::reads(&mut registry)
        .into_iter()
        .map(|parameter| (parameter.name, parameter.required))
        .collect()
}

/// `reads = T` declares `T`'s headers, with or without the derived carrier,
/// and only where `T` is described; a scheme naming none declares none.
#[test]
fn a_derived_scheme_declares_the_group_it_reads() {
    let signature = vec![("Signature".to_owned(), Some(true))];
    assert_eq!(declared_reads::<SignedRequest>(), signature);
    assert_eq!(declared_reads::<OptionalSignedRequest>(), signature);
    assert_eq!(declared_reads::<ManualSignedRequest>(), signature);
    assert_eq!(declared_reads::<ProvenancedBearer>(), []);
    assert_eq!(declared_reads::<BearerAuth>(), []);
}

#[test]
fn declared_names_reach_the_trait_constants() {
    assert_eq!(<UserPath as PathParamsTrait>::NAMES, ["user_id"]);
    assert_eq!(<Conditional as HeaderParams>::NAMES, ["If-None-Match"]);
    const { assert!(<Conditional as HeaderParams>::DESCRIBED) };
    // `described = false` changes the description alone: the names, and so
    // the conflict check, stay as derived.
    const { assert!(!<Provenance as HeaderParams>::DESCRIBED) };
    assert_eq!(<Provenance as HeaderParams>::NAMES, ["Origin", "Referer"]);
    #[cfg(feature = "cookie")]
    assert_eq!(
        <Session as kynos::extract::params::cookie::CookieParams>::NAMES,
        ["session_id"]
    );
    assert_eq!(<Users as TagTrait>::NAME, "users");
    assert_eq!(<BearerAuth as SecuritySchemeTrait>::NAME, "BearerAuth");
    assert_eq!(
        <SessionCookie as SecuritySchemeTrait>::NAME,
        "SessionCookie"
    );
}

/// A tag with no explicit name takes the type's own identifier.
#[test]
fn a_tag_defaults_to_its_type_name() {
    assert_eq!(<Admin as TagTrait>::NAME, "Admin");
}

/// A named type is registered as a component rather than inlined.
#[test]
fn a_derived_schema_claims_a_component_name() {
    assert_eq!(
        <User as SchemaTrait>::name().map(|name| name.as_str().to_owned()),
        Some("User".to_owned())
    );
}

#[derive(Clone, Debug, PartialEq)]
struct Pool(u32);

#[derive(Clone, Debug, PartialEq)]
struct Cache(&'static str);

#[derive(kynos::Provider)]
struct App {
    pool: Pool,
    cache: Cache,
    /// Not every field is a dependency, and opting one out must not need a
    /// newtype.
    #[provide(skip)]
    #[allow(dead_code)]
    name: &'static str,
}

fn provides<C: kynos::di::Provides<Pool> + kynos::di::Provides<Cache>>(
    context: &C,
) -> (Pool, Cache) {
    (context.provide(), context.provide())
}

#[test]
fn the_provider_derive_supplies_every_field_it_was_not_told_to_skip() {
    let app = App {
        pool: Pool(7),
        cache: Cache("local"),
        name: "orders",
    };
    assert_eq!(provides(&app), (Pool(7), Cache("local")));
}

/// Admits every token, so the scheme a context routes to it is observable.
#[derive(Clone, Debug, PartialEq)]
struct Gate(&'static str);

impl<C: Sync> kynos::security::Authenticator<kynos::security::schemes::Bearer, C> for Gate {
    type Error = kynos::error::rejection::AuthRejection;

    fn authenticate(
        &self,
        _: kynos::security::carrier::presented::Presented<kynos::security::carrier::BearerToken>,
        _: kynos::security::Head<'_>,
        _: &C,
    ) -> impl Future<Output = Result<String, kynos::error::rejection::AuthRejection>> {
        std::future::ready(Ok(self.0.to_owned()))
    }
}

impl<C: Sync> kynos::security::Authenticator<kynos::security::schemes::Bearer<u32>, C> for Gate {
    type Error = kynos::error::rejection::AuthRejection;

    fn authenticate(
        &self,
        _: kynos::security::carrier::presented::Presented<kynos::security::carrier::BearerToken>,
        _: kynos::security::Head<'_>,
        _: &C,
    ) -> impl Future<Output = Result<u32, kynos::error::rejection::AuthRejection>> {
        std::future::ready(Ok(0))
    }
}

#[derive(kynos::Provider)]
struct Guarded {
    pool: Pool,
    /// Kept back, as `authenticates` alone implies, and repeated for a second
    /// scheme.
    #[provide(authenticates = kynos::security::schemes::Bearer)]
    #[provide(authenticates = kynos::security::schemes::Bearer<u32>)]
    gate: Gate,
    /// Handed out as well, which `provided` opts back in.
    #[provide(authenticates = kynos::security::schemes::Bearer<u64>, provided)]
    shared: Shared,
}

/// The `provided` authenticator, distinct from `Gate` so both fields can be
/// told apart.
#[derive(Clone, Debug, PartialEq)]
struct Shared(Gate);

impl<C: Sync> kynos::security::Authenticator<kynos::security::schemes::Bearer<u64>, C> for Shared {
    type Error = kynos::error::rejection::AuthRejection;

    fn authenticate(
        &self,
        _: kynos::security::carrier::presented::Presented<kynos::security::carrier::BearerToken>,
        _: kynos::security::Head<'_>,
        _: &C,
    ) -> impl Future<Output = Result<u64, kynos::error::rejection::AuthRejection>> {
        std::future::ready(Ok(0))
    }
}

fn authenticators<C>(context: &C) -> (&Gate, &Gate, &Shared)
where
    C: kynos::security::Authenticates<kynos::security::schemes::Bearer, Authenticator = Gate>
        + kynos::security::Authenticates<kynos::security::schemes::Bearer<u32>, Authenticator = Gate>
        + kynos::security::Authenticates<
            kynos::security::schemes::Bearer<u64>,
            Authenticator = Shared,
        > + kynos::di::Provides<Pool>
        + kynos::di::Provides<Shared>,
{
    (
        kynos::security::Authenticates::<kynos::security::schemes::Bearer>::authenticator(context),
        kynos::security::Authenticates::<kynos::security::schemes::Bearer<u32>>::authenticator(
            context,
        ),
        kynos::security::Authenticates::<kynos::security::schemes::Bearer<u64>>::authenticator(
            context,
        ),
    )
}

#[test]
fn authenticates_borrows_the_field_for_each_scheme_it_names() {
    let app = Guarded {
        pool: Pool(1),
        gate: Gate("gate"),
        shared: Shared(Gate("shared")),
    };
    let (bearer, numbered, shared) = authenticators(&app);
    assert_eq!(bearer, &Gate("gate"));
    assert_eq!(numbered, &Gate("gate"));
    assert_eq!(shared, &Shared(Gate("shared")));
    assert_eq!(
        <Guarded as kynos::di::Provides<Shared>>::provide(&app),
        Shared(Gate("shared"))
    );
}

/// A context holding its services behind an `Arc`, which the `via` path
/// reaches through `Deref` as field access does.
#[derive(Clone)]
struct Shell {
    inner: std::sync::Arc<ShellInner>,
    /// The context's own dependency, beside the forwarded ones.
    cache: Cache,
}

struct ShellInner {
    services: Services,
}

/// Provided on itself as well as on `Shell`, and on a second context.
#[derive(kynos::Provider)]
#[provider(for = Shell, via = inner.services)]
#[provider(for = Tupled, via = 0)]
struct Services {
    pool: Pool,
    #[provide(authenticates = kynos::security::schemes::Bearer)]
    gate: Gate,
    #[provide(skip)]
    #[allow(dead_code)]
    name: &'static str,
}

impl kynos::di::Provides<Cache> for Shell {
    fn provide(&self) -> Cache {
        self.cache.clone()
    }
}

struct Tupled(Services);

fn forwarded<C>(context: &C) -> (Pool, &Gate)
where
    C: kynos::di::Provides<Pool>
        + kynos::security::Authenticates<kynos::security::schemes::Bearer, Authenticator = Gate>,
{
    (
        context.provide(),
        kynos::security::Authenticates::<kynos::security::schemes::Bearer>::authenticator(context),
    )
}

#[test]
fn a_forwarded_provider_supplies_the_context_holding_it() {
    let services = || Services {
        pool: Pool(3),
        gate: Gate("inner"),
        name: "orders",
    };
    let shell = Shell {
        inner: std::sync::Arc::new(ShellInner {
            services: services(),
        }),
        cache: Cache("shell"),
    };
    assert_eq!(forwarded(&shell), (Pool(3), &Gate("inner")));
    assert_eq!(provides(&shell), (Pool(3), Cache("shell")));
    assert_eq!(forwarded(&shell.inner.services), (Pool(3), &Gate("inner")));
    assert_eq!(forwarded(&Tupled(services())), (Pool(3), &Gate("inner")));
}

/// An HTTP authentication scheme knows its own challenge, so a 401 and the
/// description cannot disagree about what a client should do next.
#[test]
fn an_http_scheme_supplies_its_challenge() {
    assert_eq!(
        <BearerAuth as SecuritySchemeTrait>::challenge(),
        Some("Bearer")
    );
}

/// RFC 9110 section 15.5.2 requires a challenge on every 401, including one
/// refusing a credential no registered scheme carries: an API key names the
/// unregistered `ApiKey`, and a client certificate what `MutualTls` names. An
/// `http` scheme names its own `auth-scheme` token bare, its parameters being
/// the application's to add through `challenge = "..."`.
#[test]
fn a_kind_outside_authorization_still_challenges() {
    assert_eq!(
        <SessionCookie as SecuritySchemeTrait>::challenge(),
        Some("ApiKey")
    );
    assert_eq!(
        <PartnerCertificate as SecuritySchemeTrait>::challenge(),
        Some("MutualTLS")
    );
    assert_eq!(
        <DigestLogin as SecuritySchemeTrait>::challenge(),
        Some("Digest")
    );
}

/// A derived `basic` scheme challenges as `Basic` does, realm included, since
/// RFC 7617 section 2 requires one on every Basic challenge.
#[test]
fn a_derived_basic_scheme_challenges_with_a_realm() {
    assert_eq!(
        <BasicLogin as SecuritySchemeTrait>::challenge(),
        Some(r#"Basic realm="api", charset="UTF-8""#)
    );
}

/// An OAuth 2.0 access token and an OpenID Connect one are bearer tokens read
/// from `Authorization`, so a 401 refusing either names `Bearer`, as RFC 6750
/// section 3 says.
#[test]
fn a_delegated_scheme_challenges_for_a_bearer_token() {
    assert_eq!(
        <Delegated as SecuritySchemeTrait>::challenge(),
        Some("Bearer")
    );
    assert_eq!(
        <Federated as SecuritySchemeTrait>::challenge(),
        Some("Bearer")
    );
}

/// A scope refusal under any bearer kind answers RFC 6750 section 3.1's
/// `insufficient_scope`, as `Bearer` does; a kind with no registered error for
/// it sends none.
#[test]
fn a_bearer_kind_challenges_a_scope_refusal_with_insufficient_scope() {
    const INSUFFICIENT: Option<&str> = Some(r#"Bearer error="insufficient_scope""#);

    assert_eq!(
        <BearerAuth as SecuritySchemeTrait>::insufficient_scope_challenge(),
        INSUFFICIENT
    );
    assert_eq!(
        <Delegated as SecuritySchemeTrait>::insufficient_scope_challenge(),
        INSUFFICIENT
    );
    assert_eq!(
        <Federated as SecuritySchemeTrait>::insufficient_scope_challenge(),
        INSUFFICIENT
    );
    assert_eq!(
        <BasicLogin as SecuritySchemeTrait>::insufficient_scope_challenge(),
        None
    );
    assert_eq!(
        <SessionCookie as SecuritySchemeTrait>::insufficient_scope_challenge(),
        None
    );
}

fn scoped_by<S: SecuritySchemeTrait<Scope = P>, P>() {}

/// `scope = Type` names the scheme's scope type, a scheme naming none is
/// `Unscoped`, and the scheme-level `scopes(..)` reach the requirement as the
/// names `Scope::name` gives them, in the order written.
#[test]
fn a_derived_scheme_names_its_scope_type_and_demands_its_defaults_by_name() {
    scoped_by::<Audited, Grant>();
    scoped_by::<BearerAuth, kynos::security::Unscoped>();

    let mut registry = kynos::schema::registry::Registry::new();
    let mut operation = kynos::router::operation::OperationCx::new(&mut registry);
    <kynos::security::auth::Auth<Audited> as kynos::extract::describe::Describe>::describe(
        &mut operation,
    );

    assert_eq!(
        operation.finish().security,
        Some(vec![kynos::openapi::SecurityRequirement::scoped(
            "Audited",
            ["audit", "reports:read"],
        )])
    );
}

// --- A derived scheme describes itself as its kind ---------------------------
//
// `describe` is the Security Scheme Object the document's `components` carry,
// so each kind is pinned against the JSON the specification gives it: the
// kind's own fields, then the prose and the deprecation every kind shares.

/// The Security Scheme Object `S` describes itself as, as JSON.
fn described_scheme<S: SecuritySchemeTrait>() -> serde_json::Value {
    serde_json::to_value(S::describe()).expect("a security scheme serializes")
}

#[derive(SecurityScheme)]
#[security(bearer(format = "JWT"))]
struct SignedBearer;

#[derive(SecurityScheme)]
#[security(api_key(in = "header", name = "X-Api-Key"))]
struct KeyInHeader;

#[derive(SecurityScheme)]
#[security(api_key(in = "query", name = "key"))]
struct KeyInQuery;

#[derive(SecurityScheme)]
#[security(api_key(in = "cookie", name = "session"))]
struct KeyInCookie;

#[derive(SecurityScheme)]
#[security(oauth2(
    authorization_code(
        authorization_url = "https://auth.example.com/authorize",
        token_url = "https://auth.example.com/token",
        refresh_url = "https://auth.example.com/refresh",
        scopes("read" = "Read your records", "write"),
    ),
    client_credentials(token_url = "https://auth.example.com/token"),
    implicit(authorization_url = "https://auth.example.com/authorize"),
    password(token_url = "https://auth.example.com/token", scopes("admin")),
))]
struct EveryFlow;

/// Each kind describes the fields the specification gives it and nothing
/// shared: a scheme with no prose of its own carries no `description`.
#[test]
fn a_derived_scheme_describes_the_fields_of_its_kind() {
    for (described, expected) in [
        (
            described_scheme::<BearerAuth>(),
            serde_json::json!({"type": "http", "scheme": "bearer"}),
        ),
        (
            described_scheme::<SignedBearer>(),
            serde_json::json!({"type": "http", "scheme": "bearer", "bearerFormat": "JWT"}),
        ),
        (
            described_scheme::<BasicLogin>(),
            serde_json::json!({"type": "http", "scheme": "basic"}),
        ),
        (
            described_scheme::<DigestLogin>(),
            serde_json::json!({"type": "http", "scheme": "Digest"}),
        ),
        (
            described_scheme::<KeyInHeader>(),
            serde_json::json!({"type": "apiKey", "name": "X-Api-Key", "in": "header"}),
        ),
        (
            described_scheme::<KeyInQuery>(),
            serde_json::json!({"type": "apiKey", "name": "key", "in": "query"}),
        ),
        (
            described_scheme::<KeyInCookie>(),
            serde_json::json!({"type": "apiKey", "name": "session", "in": "cookie"}),
        ),
        (
            described_scheme::<PartnerCertificate>(),
            serde_json::json!({"type": "mutualTLS"}),
        ),
        (
            described_scheme::<Federated>(),
            serde_json::json!({
                "type": "openIdConnect",
                "openIdConnectUrl": "https://auth.example.com/.well-known/openid-configuration",
            }),
        ),
        (
            described_scheme::<Delegated>(),
            serde_json::json!({
                "type": "oauth2",
                "flows": {
                    "clientCredentials": {
                        "tokenUrl": "https://auth.example.com/token",
                        "scopes": {},
                    },
                },
            }),
        ),
    ] {
        assert_eq!(described, expected);
    }
}

/// Every flow a 3.1 scheme can declare is described under its own key with
/// the URLs it was given, and a scope declared without prose maps to the
/// empty string.
#[test]
fn a_derived_oauth2_scheme_describes_every_flow_it_declares() {
    assert_eq!(
        described_scheme::<EveryFlow>(),
        serde_json::json!({
            "type": "oauth2",
            "flows": {
                "implicit": {
                    "authorizationUrl": "https://auth.example.com/authorize",
                    "scopes": {},
                },
                "password": {
                    "tokenUrl": "https://auth.example.com/token",
                    "scopes": {"admin": ""},
                },
                "clientCredentials": {
                    "tokenUrl": "https://auth.example.com/token",
                    "scopes": {},
                },
                "authorizationCode": {
                    "authorizationUrl": "https://auth.example.com/authorize",
                    "tokenUrl": "https://auth.example.com/token",
                    "refreshUrl": "https://auth.example.com/refresh",
                    "scopes": {"read": "Read your records", "write": ""},
                },
            },
        })
    );
}

/// Prose a scheme was given, from its doc comment.
#[derive(SecurityScheme)]
#[security(mutual_tls)]
struct DocumentedCertificate;

/// Prose the attribute overrides.
#[derive(SecurityScheme)]
#[security(
    api_key(in = "query", name = "key"),
    description = "From the attribute."
)]
struct OverriddenKey;

#[derive(SecurityScheme)]
#[security(
    oauth2(client_credentials(token_url = "https://auth.example.com/token")),
    description = "Delegated access."
)]
struct DescribedDelegated;

#[derive(SecurityScheme)]
#[security(
    openid_connect(url = "https://auth.example.com/.well-known/openid-configuration"),
    description = "Federated sign-in."
)]
struct DescribedFederated;

#[derive(SecurityScheme)]
#[security(http(scheme = "Digest"), description = "A digest login.")]
struct DescribedDigest;

/// A scheme's `description` is its attribute's, else its doc comment, on every
/// kind.
#[test]
fn a_derived_scheme_describes_its_prose_from_the_attribute_else_the_doc() {
    for (described, expected) in [
        (
            described_scheme::<DocumentedCertificate>(),
            serde_json::json!({
                "type": "mutualTLS",
                "description": "Prose a scheme was given, from its doc comment.",
            }),
        ),
        (
            described_scheme::<OverriddenKey>(),
            serde_json::json!({
                "type": "apiKey",
                "name": "key",
                "in": "query",
                "description": "From the attribute.",
            }),
        ),
        (
            described_scheme::<DescribedDigest>(),
            serde_json::json!({
                "type": "http",
                "scheme": "Digest",
                "description": "A digest login.",
            }),
        ),
        (
            described_scheme::<DescribedDelegated>(),
            serde_json::json!({
                "type": "oauth2",
                "flows": {
                    "clientCredentials": {
                        "tokenUrl": "https://auth.example.com/token",
                        "scopes": {},
                    },
                },
                "description": "Delegated access.",
            }),
        ),
        (
            described_scheme::<DescribedFederated>(),
            serde_json::json!({
                "type": "openIdConnect",
                "openIdConnectUrl": "https://auth.example.com/.well-known/openid-configuration",
                "description": "Federated sign-in.",
            }),
        ),
    ] {
        assert_eq!(described, expected);
    }
}

/// The 3.2 additions a scheme can declare: its deprecation on every kind, the
/// device authorization flow, and the authorization server's metadata URL.
#[cfg(feature = "openapi32")]
mod three_two_schemes {
    use super::{SecurityScheme, described_scheme};

    #[derive(SecurityScheme)]
    #[security(bearer, deprecated)]
    struct RetiredBearer;

    #[derive(SecurityScheme)]
    #[security(api_key(in = "header", name = "X-Api-Key"), deprecated)]
    struct RetiredKey;

    #[derive(SecurityScheme)]
    #[security(mutual_tls, deprecated, description = "Retired certificates.")]
    struct RetiredCertificate;

    #[derive(SecurityScheme)]
    #[security(
        openid_connect(url = "https://auth.example.com/.well-known/openid-configuration"),
        deprecated
    )]
    struct RetiredFederated;

    #[derive(SecurityScheme)]
    #[security(
        oauth2(
            device_authorization(
                device_authorization_url = "https://auth.example.com/device",
                token_url = "https://auth.example.com/token",
                scopes("read"),
            ),
            metadata_url = "https://auth.example.com/.well-known/oauth-authorization-server",
        ),
        deprecated
    )]
    struct RetiredDevice;

    /// `deprecated` marks every kind, beside the prose it shares; the device
    /// flow and `oauth2MetadataUrl` are described where only 3.2 has them.
    #[test]
    fn a_derived_scheme_describes_what_only_3_2_expresses() {
        for (described, expected) in [
            (
                described_scheme::<RetiredBearer>(),
                serde_json::json!({"type": "http", "scheme": "bearer", "deprecated": true}),
            ),
            (
                described_scheme::<RetiredKey>(),
                serde_json::json!({
                    "type": "apiKey",
                    "name": "X-Api-Key",
                    "in": "header",
                    "deprecated": true,
                }),
            ),
            (
                described_scheme::<RetiredCertificate>(),
                serde_json::json!({
                    "type": "mutualTLS",
                    "description": "Retired certificates.",
                    "deprecated": true,
                }),
            ),
            (
                described_scheme::<RetiredFederated>(),
                serde_json::json!({
                    "type": "openIdConnect",
                    "openIdConnectUrl": "https://auth.example.com/.well-known/openid-configuration",
                    "deprecated": true,
                }),
            ),
            (
                described_scheme::<RetiredDevice>(),
                serde_json::json!({
                    "type": "oauth2",
                    "flows": {
                        "deviceAuthorization": {
                            "deviceAuthorizationUrl": "https://auth.example.com/device",
                            "tokenUrl": "https://auth.example.com/token",
                            "scopes": {"read": ""},
                        },
                    },
                    "oauth2MetadataUrl": "https://auth.example.com/.well-known/oauth-authorization-server",
                    "deprecated": true,
                }),
            ),
        ] {
            assert_eq!(described, expected);
        }
    }
}

// The count that ties the witnesses above to the macros `kynos-macros`
// actually declares lives in `ledger.rs`, which reads the sibling crate's
// source. That read leaves this package, so the target carrying it is excluded
// from the published archive rather than shipped unable to run.

// --- `#[deprecated]` reaching the description -------------------------------
//
// The derive reads Rust's own attribute rather than a `#[schema(deprecated)]`
// key of its own, so the compiler's warning and the description's keyword
// cannot disagree. These pin the emitted shape; `docs/schema.md` states the
// rule.

/// A shape retired in favour of something else.
///
/// Deliberately carries no `#[allow(deprecated)]` of its own: deriving `Schema`
/// on a deprecated type must not warn at the type's own definition, and this is
/// where that is checked. It fails to compile under `-D warnings` if the
/// derive stops emitting the allow inside its impl.
#[deprecated(
    since = "1.0.0",
    note = "the note addresses a Rust caller and never reaches the description"
)]
#[derive(Schema, serde::Serialize)]
struct RetiredShape {
    id: u64,
}

/// A parameter value retired whole, checked as `RetiredShape` is: it carries
/// no `#[allow(deprecated)]` of its own, so the `ParamValue` derive's impls
/// must allow naming it.
#[deprecated(since = "1.0.0", note = "a retired parameter value")]
#[derive(Schema, ParamValue)]
enum RetiredSort {
    Oldest,
}

/// Carries one field nobody should send any more.
#[derive(Schema, serde::Serialize)]
struct PartlyRetired {
    id: u64,
    #[deprecated(since = "1.0.0")]
    legacy_name: String,
}

/// An internally tagged enum with one retired branch.
#[derive(Schema, serde::Serialize)]
#[serde(tag = "kind")]
enum Settlement {
    Card {
        last4: String,
    },
    #[deprecated(since = "1.0.0")]
    Cheque,
}

/// Every variant is a unit, and one of them is retired.
#[derive(Schema, serde::Serialize)]
enum Channel {
    Web,
    #[deprecated(since = "1.0.0")]
    Fax,
}

/// Every variant is a unit and none is retired: the compact shape stands.
#[derive(Schema, serde::Serialize)]
enum Currency {
    Gbp,
    Jpy,
}

/// The schema `T` emits, as JSON.
fn emitted<T: SchemaTrait>() -> serde_json::Value {
    let mut registry = kynos::schema::registry::Registry::new();
    serde_json::to_value(T::schema(&mut registry)).expect("a schema serializes")
}

/// A derived `ParamValue`'s text form is the schema's `enum`, held to serde as
/// the oracle: `Display` writes what serde writes, `FromStr` reads each name
/// the schema lists as the variant serde reads it as, and refuses other text
/// listing exactly those names. A recorded exception to a derive being a
/// type-level surface, since the names are the decoder.
#[test]
fn a_derived_param_value_reads_and_writes_the_names_its_schema_lists() {
    let schema = emitted::<Phase>();
    let listed: Vec<&str> = schema["enum"]
        .as_array()
        .expect("a unit enum is an `enum` of names")
        .iter()
        .map(|name| name.as_str().expect("each name is a string"))
        .collect();
    assert_eq!(
        listed,
        ["checking", "awaiting_metadata", "metadata", "SEEDING"]
    );

    // Every variant once, in declaration order; each `as_str` is what serde
    // writes, and `Display` writes it.
    assert_eq!(
        Phase::VARIANTS,
        [Phase::Checking, Phase::AwaitingMetadata, Phase::Seeding]
    );
    for &variant in Phase::VARIANTS {
        assert_eq!(
            serde_json::Value::from(variant.as_str()),
            serde_json::to_value(variant).expect("a unit variant serializes"),
        );
        assert_eq!(variant.to_string(), variant.as_str());
    }

    for name in &listed {
        let read: Phase = serde_json::from_value(serde_json::Value::from(*name))
            .expect("serde reads each listed name");
        assert_eq!(name.parse::<Phase>(), Ok(read), "{name}");
    }

    // Matched exactly, as serde matches: the identifier is not a name.
    assert_eq!(
        "Checking".parse::<Phase>(),
        Err(UnknownVariant::new(&[
            "checking",
            "awaiting_metadata",
            "metadata",
            "SEEDING"
        ]))
    );
    assert!(serde_json::from_value::<Phase>(serde_json::Value::from("Checking")).is_err());

    // `Display` honours the caller's width, fill and precision, as `str` does.
    assert_eq!(format!("{:>10}", Phase::Checking), "  checking");
    assert_eq!(format!("{:*<10}", Phase::Seeding), "SEEDING***");
    assert_eq!(format!("{:.3}", Phase::Checking), "che");
}

/// Scopes serde does not name, so the derive's own attribute does.
#[derive(Clone, Copy, kynos::Scope)]
#[scope(rename_all = "kebab-case")]
enum Permission {
    ReadReports,
    r#Move,
    #[scope(rename = "admin:all")]
    Admin,
}

/// A derived `Scope` names each variant as serde writes it, held to serde as
/// the oracle, so the scopes a configuration parses are the ones a token and
/// the description carry; and, for an enum serde does not name, as its own
/// attribute says, `r#` stripped. A recorded exception to a derive being a
/// type-level surface, since the names are what an authorizer compares.
#[test]
fn a_derived_scope_is_named_as_serde_writes_it() {
    use kynos::security::Scope as _;

    for &variant in Phase::VARIANTS {
        assert_eq!(
            serde_json::Value::from(variant.name()),
            serde_json::to_value(variant).expect("a unit variant serializes"),
        );
    }

    assert_eq!(
        [Permission::ReadReports, Permission::Move, Permission::Admin].map(|grant| grant.name()),
        ["read-reports", "move", "admin:all"]
    );
}

/// The type a refusal of `AuditOnly` names, joined from the crate's base.
const INSUFFICIENT_SCOPE: &str = kynos::problem_type!("insufficient-scope");

/// A scope set naming two scopes, and no 403 type of its own.
#[derive(kynos::Scopes)]
#[scopes(Grant::Audit, Grant::ReadReports)]
struct Auditing;

/// A scope set naming the 403 type its authorizer refuses with.
#[derive(kynos::Scopes)]
#[scopes(Grant::Audit, forbidden = INSUFFICIENT_SCOPE)]
struct AuditOnly;

/// A scheme of `Grant` scopes demanding none by default, so a `Scoped`
/// requirement over it lists exactly its set's.
#[derive(SecurityScheme)]
#[security(bearer, scope = Grant)]
struct GrantBearer;

/// The operation a `Scoped<GrantBearer, R>` argument describes.
fn scoped_operation<R: kynos::security::auth::Scopes<Scope = Grant>>() -> kynos::openapi::Operation
{
    let mut registry = kynos::schema::registry::Registry::new();
    let mut operation = kynos::router::operation::OperationCx::new(&mut registry);
    <kynos::security::auth::Scoped<GrantBearer, R> as kynos::extract::describe::Describe>::describe(
        &mut operation,
    );
    operation.finish()
}

/// A derived `Scopes` demands the scopes it lists, in order, by the names
/// `Scope::name` gives them, and its 403 publishes the type `forbidden`
/// names, or none of its own.
#[test]
fn a_derived_scope_set_demands_what_it_lists_and_names_its_403() {
    let auditing = scoped_operation::<Auditing>();
    assert_eq!(
        auditing.security,
        Some(vec![kynos::openapi::SecurityRequirement::scoped(
            "GrantBearer",
            ["audit", "reports:read"],
        )])
    );
    let declared = |operation: &kynos::openapi::Operation| {
        serde_json::to_string(&operation.responses).expect("responses serialize")
    };
    assert!(!declared(&auditing).contains(INSUFFICIENT_SCOPE));

    let audit_only = scoped_operation::<AuditOnly>();
    assert_eq!(
        audit_only.security,
        Some(vec![kynos::openapi::SecurityRequirement::scoped(
            "GrantBearer",
            ["audit"],
        )])
    );
    assert_eq!(
        INSUFFICIENT_SCOPE,
        "https://errors.example.com/insufficient-scope"
    );
    assert!(declared(&audit_only).contains(INSUFFICIENT_SCOPE));
}

/// An enum declaring its own `as_str` and `VARIANTS`, which the derive's
/// `UnitEnum` must not clash with.
#[derive(Debug, PartialEq, Schema, ParamValue, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Severity {
    Low,
    High,
}

impl Severity {
    const VARIANTS: [Self; 1] = [Self::High];

    fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "Low severity",
            Self::High => "High severity",
        }
    }
}

/// The derive's names sit on a trait, so a type's own items of the same names
/// still compile and, with a `&self` receiver, still win a path or a method
/// call even where the trait is imported, and the wire names stay reachable
/// through the trait.
#[test]
fn a_derived_unit_enum_leaves_the_types_own_items_alone() {
    assert_eq!(Severity::High.as_str(), "High severity");
    assert_eq!(Severity::VARIANTS, [Severity::High]);
    assert_eq!(UnitEnum::as_str(&Severity::High), "high");
    assert_eq!(
        <Severity as UnitEnum>::VARIANTS,
        [Severity::Low, Severity::High]
    );
    assert_eq!(Severity::High.to_string(), "high");
}

/// Code importing only the prelude, whose method calls and associated paths
/// the derive's `UnitEnum` must leave resolving as they did before it.
mod unit_enum_beside_the_prelude {
    use kynos::prelude::*;

    /// A strum-style trait declaring its own `VARIANTS`.
    trait VariantNames {
        const VARIANTS: &'static [&'static str];
    }

    /// The issue's own shape: a by-value `const fn as_str(self)`.
    #[derive(
        Clone, Copy, Debug, PartialEq, Schema, ParamValue, serde::Serialize, serde::Deserialize,
    )]
    #[serde(rename_all = "lowercase")]
    enum Status {
        Open,
        Dismissed,
    }

    impl Status {
        const fn as_str(self) -> &'static str {
            match self {
                Self::Open => "Open status",
                Self::Dismissed => "Dismissed status",
            }
        }
    }

    impl VariantNames for Status {
        const VARIANTS: &'static [&'static str] = &["Open", "Dismissed"];
    }

    /// Were `UnitEnum` in the prelude, a call through a reference would
    /// resolve to its `as_str(&self)` and `Status::VARIANTS` would not compile.
    #[test]
    fn a_by_value_as_str_and_a_foreign_variants_keep_resolving() {
        let status = &Status::Dismissed;
        assert_eq!(status.as_str(), "Dismissed status");
        let found = [Status::Open, Status::Dismissed]
            .iter()
            .find(|status| status.as_str() == "Open status");
        assert_eq!(found, Some(&Status::Open));
        assert_eq!(Status::VARIANTS, ["Open", "Dismissed"]);
        assert_eq!(kynos::schema::UnitEnum::as_str(status), "dismissed");
    }
}

/// A newtype over one parameter value, written by serde as itself.
#[derive(Debug, PartialEq, Schema, ParamValue, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct Cursor {
    token: String,
}

/// A derived newtype `ParamValue` reads and writes through its field: the
/// field's text, the field's refusal, and the caller's formatting flags, as
/// serde writes the newtype as the field. The same recorded exception as the
/// enum's, since the delegation is the decoder.
#[test]
fn a_derived_newtype_param_value_reads_and_writes_through_its_field() {
    assert_eq!("42".parse::<Score>(), Ok(Score(42)));
    assert_eq!("-1".parse::<Score>(), "-1".parse::<u32>().map(Score));
    assert_eq!(Score(42).to_string(), "42");
    assert_eq!(format!("{:>4}", Score(42)), "  42");
    assert_eq!(
        serde_json::to_value(Cursor {
            token: "abc".to_owned()
        })
        .expect("a string serializes"),
        serde_json::Value::from("abc"),
    );
    assert_eq!(
        "abc".parse::<Cursor>(),
        Ok(Cursor {
            token: "abc".to_owned()
        })
    );
    assert_eq!(
        Cursor {
            token: "abc".to_owned()
        }
        .to_string(),
        "abc"
    );
    implements_param_value::<Cursor>();
}

/// What a title reference names, which is no string of its own: serde would
/// write it as an object.
#[derive(Debug, Clone, PartialEq)]
struct MediaId {
    provider: String,
    id: u64,
}

/// A title reference, `<provider>:<id>`.
#[derive(Debug, Clone, PartialEq, Schema, ParamValue, serde::Serialize, serde::Deserialize)]
#[schema(string, min_length = 3, max_length = 24)]
#[schema(examples("tmdb:550", "anilist:21"))]
#[serde(into = "String", try_from = "String")]
struct TitleRef(MediaId);

impl std::fmt::Display for TitleRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.0.provider, self.0.id)
    }
}

impl std::str::FromStr for TitleRef {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (provider, id) = text
            .split_once(':')
            .ok_or_else(|| format!("{text:?} names no provider"))?;
        let id = id.parse().map_err(|_| format!("{id:?} is no id"))?;
        Ok(Self(MediaId {
            provider: provider.to_owned(),
            id,
        }))
    }
}

impl TryFrom<String> for TitleRef {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<TitleRef> for String {
    fn from(title: TitleRef) -> Self {
        title.to_string()
    }
}

/// A string whose example its own `FromStr` refuses.
#[derive(Schema)]
#[schema(string, examples("tmdb"))]
struct MisdescribedRef(MediaId);

/// A string whose example breaks its own bound.
#[derive(Schema)]
#[schema(string, max_length = 4, examples("tmdb:550"))]
struct OverlongRef(MediaId);

macro_rules! displayed_as_title_ref {
    ($($ty:ident),*) => {$(
        impl std::fmt::Display for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Display::fmt(&TitleRef(self.0.clone()), f)
            }
        }

        impl std::str::FromStr for $ty {
            type Err = String;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                text.parse::<TitleRef>().map(|title| Self(title.0))
            }
        }
    )*};
}

displayed_as_title_ref!(MisdescribedRef, OverlongRef);

/// A `#[schema(string)]` type is the string its `Display` writes, whatever it
/// declares: `type: string`, its own prose, its text's bounds and examples,
/// and its own component name. serde, converting through `String`, agrees.
#[test]
fn a_string_type_is_described_as_its_text() {
    assert_eq!(
        emitted::<TitleRef>(),
        serde_json::json!({
            "type": "string",
            "description": "A title reference, `<provider>:<id>`.",
            "minLength": 3,
            "maxLength": 24,
            "examples": ["tmdb:550", "anilist:21"],
        })
    );
    assert_eq!(
        <TitleRef as SchemaTrait>::name().map(|name| name.to_string()),
        Some("TitleRef".to_owned())
    );

    let title: TitleRef = "tmdb:550".parse().expect("the example parses");
    let written = serde_json::to_value(title.clone()).expect("a title serializes");
    assert_eq!(written, serde_json::json!("tmdb:550"));
    assert_eq!(
        serde_json::from_value::<TitleRef>(written).ok(),
        Some(title)
    );
}

/// The text's bounds are checked on the text `Display` writes, at the
/// value's own pointer.
#[test]
fn a_string_type_checks_its_bounds_on_its_text() {
    use kynos::schema::constraints::{Pointer, Violations};

    let fits: TitleRef = "tmdb:550".parse().expect("a reference parses");
    assert!(Violations::of(&fits, Pointer::root()).is_ok());

    let long: TitleRef = "a-provider-named-at-length:550"
        .parse()
        .expect("a reference parses");
    let failures = Violations::of(&long, Pointer::root()).expect_err("30 characters break 24");
    assert_eq!(failures.keys().collect::<Vec<_>>(), [""]);
}

/// A reference in the `uri-reference` format, which its own `FromStr` checks.
#[derive(Schema)]
#[schema(string, format = "uri-reference", examples("tmdb:550"))]
struct LinkedRef(MediaId);

displayed_as_title_ref!(LinkedRef);

/// `format` on a `#[schema(string)]` type is the type's own claim about its
/// text, described beside `type: string`.
#[test]
fn a_string_type_names_its_format() {
    assert_eq!(
        emitted::<LinkedRef>(),
        serde_json::json!({
            "type": "string",
            "format": "uri-reference",
            "description": "A reference in the `uri-reference` format, which its own `FromStr` checks.",
            "examples": ["tmdb:550"],
        })
    );
}

/// The problem a broken [`EncodedRef`] answers with.
const BAD_REFERENCE: kynos::schema::constraints::ConstraintProblem =
    kynos::schema::constraints::ConstraintProblem::of_type(
        "https://errors.example.com/bad-reference",
    );

/// A reference carried base64-encoded.
#[derive(Schema)]
#[schema(string, content_encoding = "base64", content_media_type = "text/plain")]
#[schema(constraint_problem = BAD_REFERENCE)]
struct EncodedRef(MediaId);

displayed_as_title_ref!(EncodedRef);

/// The content keys describe the text, and `constraint_problem` beside
/// `string` is the type's own problem, as on any other type.
#[test]
fn a_string_type_describes_its_content_and_names_its_problem() {
    assert_eq!(
        emitted::<EncodedRef>(),
        serde_json::json!({
            "type": "string",
            "description": "A reference carried base64-encoded.",
            "contentEncoding": "base64",
            "contentMediaType": "text/plain",
        })
    );
    assert_eq!(
        <EncodedRef as SchemaTrait>::CONSTRAINT_PROBLEM,
        Some(BAD_REFERENCE)
    );
}

/// A reference whose provider is lowercase letters.
#[cfg(feature = "pattern")]
#[derive(Schema)]
#[schema(string, pattern = "^[a-z]+:")]
struct PatternedRef(MediaId);

#[cfg(feature = "pattern")]
displayed_as_title_ref!(PatternedRef);

/// `pattern` is described, and checked on the text `Display` writes.
#[cfg(feature = "pattern")]
#[test]
fn a_string_type_checks_its_pattern_on_its_text() {
    use kynos::schema::constraints::{Pointer, Violations};

    assert_eq!(emitted::<PatternedRef>()["pattern"], "^[a-z]+:");
    let fits: PatternedRef = "tmdb:550".parse().expect("a reference parses");
    assert!(Violations::of(&fits, Pointer::root()).is_ok());
    let shouted: PatternedRef = "TMDB:550".parse().expect("a reference parses");
    let failures = Violations::of(&shouted, Pointer::root()).expect_err("uppercase breaks it");
    assert_eq!(failures.keys().collect::<Vec<_>>(), [""]);
}

/// A side of a trade, written `buy` or `sell`.
#[derive(Debug, PartialEq, Schema)]
#[schema(string, examples("buy", "sell"))]
enum TradeSide {
    Buy,
    Sell,
}

impl std::fmt::Display for TradeSide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        })
    }
}

impl std::str::FromStr for TradeSide {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "buy" => Ok(Self::Buy),
            "sell" => Ok(Self::Sell),
            other => Err(format!("{other:?} is no side")),
        }
    }
}

/// An enum carrying `string` is its text, not its variants.
#[test]
fn a_string_enum_is_described_as_its_text() {
    assert_eq!(
        emitted::<TradeSide>(),
        serde_json::json!({
            "type": "string",
            "description": "A side of a trade, written `buy` or `sell`.",
            "examples": ["buy", "sell"],
        })
    );
}

/// What `/titles/{title}` captures: a string type as a path parameter.
#[derive(PathParams)]
struct ByTitle {
    title: TitleRef,
}

/// A derived `ParamValue` on a `#[schema(string)]` type keeps the type's own
/// `FromStr` and `Display`, so the type is a path parameter.
#[test]
fn a_string_type_is_a_parameter_through_its_own_text() {
    implements_param_value::<TitleRef>();
    implements_path_params::<ByTitle>();
    assert_eq!(
        "tmdb:550"
            .parse::<TitleRef>()
            .map(|title| title.to_string()),
        Ok("tmdb:550".to_owned())
    );
}

/// What `/misdescribed/{title}/{overlong}` captures: two string types whose
/// examples their own types refuse.
#[derive(PathParams)]
struct ByBrokenExamples {
    title: MisdescribedRef,
    overlong: OverlongRef,
}

impl kynos::schema::ParamValue for MisdescribedRef {}
impl kynos::schema::ParamValue for OverlongRef {}

#[kynos::get("/misdescribed/{title}/{overlong}")]
async fn by_broken_examples(
    kynos::extract::params::path::Path(path): kynos::extract::params::path::Path<ByBrokenExamples>,
) -> kynos::response::status::NoContent {
    let _ = path;
    kynos::response::status::NoContent
}

/// An example the type's own `FromStr` refuses, or whose value breaks the
/// text's own bounds, is a violation located at the example, so the router
/// refuses to build rather than publish it.
#[test]
fn a_router_refuses_a_string_example_its_type_does_not_carry() {
    use kynos::router::error::ExampleRefusal;

    let router = kynos::Router::<()>::new().mount(kynos::routes![by_broken_examples]);
    assert_eq!(
        refused_examples(&router),
        [
            (
                "#/components/schemas/MisdescribedRef/examples/0".to_owned(),
                "MisdescribedRef",
                "tmdb".to_owned(),
                ExampleRefusal::Unparsed,
            ),
            (
                "#/components/schemas/OverlongRef/examples/0".to_owned(),
                "OverlongRef",
                "tmdb:550".to_owned(),
                ExampleRefusal::OutOfBounds {
                    failures: vec!["must be at most 4 characters long".to_owned()],
                },
            ),
        ]
    );
}

/// Each `StringExample` violation building `router` reports: where, the
/// type's last path segment, the example, and why.
fn refused_examples(
    router: &kynos::Router<()>,
) -> Vec<(
    String,
    &'static str,
    String,
    kynos::router::error::ExampleRefusal,
)> {
    use kynos::router::error::RouterError;

    let Err(kynos::Error::Invalid { violations }) = router.openapi() else {
        panic!("a router describing refused examples was built");
    };
    violations
        .into_iter()
        .filter_map(|violation| match violation.error {
            RouterError::StringExample {
                schema,
                example,
                refusal,
            } => Some((
                violation.location,
                schema.rsplit("::").next().unwrap_or(schema),
                example,
                refusal,
            )),
            _ => None,
        })
        .collect()
}

/// A plain serde derive on a newtype: serde writes the member, `"550"`, while
/// `Display` writes `ref:550`.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[schema(string, examples("ref:550"))]
struct PrefixedRef(String);

/// A plain serde derive on a struct with named fields, which reads an object
/// rather than the string; its `Serialize` is written by hand through the
/// text.
#[derive(Schema, serde::Deserialize)]
#[schema(string, examples("tmdb:550"))]
struct HalfDerivedRef {
    provider: String,
    id: u64,
}

/// A `Serialize` that refuses every value.
#[derive(Schema)]
#[schema(string, examples("tmdb:550"))]
struct UnwritableRef(MediaId);

impl serde::Serialize for HalfDerivedRef {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl serde::Serialize for UnwritableRef {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("never written"))
    }
}

impl std::fmt::Display for PrefixedRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ref:{}", self.0)
    }
}

impl std::str::FromStr for PrefixedRef {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.strip_prefix("ref:")
            .map(|id| Self(id.to_owned()))
            .ok_or_else(|| format!("{text:?} is no reference"))
    }
}

impl std::fmt::Display for HalfDerivedRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.provider, self.id)
    }
}

impl std::str::FromStr for HalfDerivedRef {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse::<TitleRef>().map(|title| Self {
            provider: title.0.provider,
            id: title.0.id,
        })
    }
}

displayed_as_title_ref!(UnwritableRef);

impl kynos::schema::ParamValue for PrefixedRef {}
impl kynos::schema::ParamValue for HalfDerivedRef {}
impl kynos::schema::ParamValue for UnwritableRef {}

/// What `/serde/{title}/{prefixed}/{half}/{unwritable}` captures: one string
/// type serde carries as its text, and three it does not.
#[derive(PathParams)]
struct BySerde {
    title: TitleRef,
    prefixed: PrefixedRef,
    half: HalfDerivedRef,
    unwritable: UnwritableRef,
}

#[kynos::get("/serde/{title}/{prefixed}/{half}/{unwritable}")]
async fn by_serde(
    kynos::extract::params::path::Path(path): kynos::extract::params::path::Path<BySerde>,
) -> kynos::response::status::NoContent {
    let _ = path;
    kynos::response::status::NoContent
}

/// A serde derive with no attribute is invisible to the `Schema` derive, so
/// each example is put through the type's own serde: `Serialize` must write
/// the `Display` text as a JSON string and `Deserialize` must read the example
/// as one. `TitleRef`, converting through `String`, carries its examples.
#[test]
fn a_router_refuses_a_string_example_its_serde_does_not_carry_as_text() {
    use kynos::router::error::ExampleRefusal;

    let router = kynos::Router::<()>::new().mount(kynos::routes![by_serde]);
    let refused = refused_examples(&router);
    let [prefixed, half, unwritable] = refused.as_slice() else {
        panic!("three refused examples: {refused:?}");
    };

    assert_eq!(
        prefixed,
        &(
            "#/components/schemas/PrefixedRef/examples/0".to_owned(),
            "PrefixedRef",
            "ref:550".to_owned(),
            ExampleRefusal::Miswritten {
                written: "\"550\"".to_owned(),
                displayed: "ref:550".to_owned(),
            },
        )
    );
    assert!(
        matches!(
            half,
            (_, "HalfDerivedRef", _, ExampleRefusal::Undeserializable { reason })
                if reason.contains("expected struct HalfDerivedRef")
        ),
        "{half:?}"
    );
    assert!(
        matches!(
            unwritable,
            (_, "UnwritableRef", _, ExampleRefusal::Unserializable { reason })
                if reason == "never written"
        ),
        "{unwritable:?}"
    );
}

/// A deprecated type says so, and says nothing about the note.
#[test]
#[allow(deprecated)]
fn a_deprecated_type_is_marked() {
    let schema = emitted::<RetiredShape>();

    assert_eq!(schema["deprecated"], serde_json::json!(true));
    assert!(
        !schema.to_string().contains("addresses a Rust caller"),
        "the note reached the description: {schema}"
    );
}

/// A deprecated field is marked on the property, not on the type it borrows.
#[test]
fn a_deprecated_field_is_marked() {
    let schema = emitted::<PartlyRetired>();

    assert_eq!(
        schema["properties"]["legacy_name"]["deprecated"],
        serde_json::json!(true)
    );
    assert_eq!(
        schema["properties"]["id"].get("deprecated"),
        None,
        "a field nobody deprecated carries the keyword"
    );
    assert_eq!(
        schema.get("deprecated"),
        None,
        "one deprecated field deprecated the whole type"
    );
}

/// A deprecated variant is marked on its own branch and no other.
#[test]
fn a_deprecated_variant_is_marked() {
    let schema = emitted::<Settlement>();
    let branches = schema["oneOf"]
        .as_array()
        .expect("a tagged enum is a oneOf");

    let marked: Vec<bool> = branches
        .iter()
        .map(|branch| branch.get("deprecated") == Some(&serde_json::json!(true)))
        .collect();

    assert_eq!(marked, vec![false, true], "{schema}");
}

/// Deprecating one name of an all-unit enum drops the compact shape for one
/// that has somewhere to put the keyword.
///
/// `enum: ["Web", "Fax"]` is one schema shared by every name, so it cannot say
/// that one of them is retired. The `oneOf` of `const` branches describes the
/// same wire values and gives each its own schema. Emitting nothing was the
/// alternative, and it would leave the description disagreeing with the type in
/// the one direction nobody can see.
#[test]
fn deprecating_one_name_gives_every_name_its_own_schema() {
    let schema = emitted::<Channel>();
    let branches = schema["oneOf"].as_array().expect("{schema}");

    assert_eq!(branches.len(), 2);
    assert_eq!(branches[0]["const"], serde_json::json!("Web"));
    assert_eq!(branches[0].get("deprecated"), None);
    assert_eq!(branches[1]["const"], serde_json::json!("Fax"));
    assert_eq!(branches[1]["deprecated"], serde_json::json!(true));
}

/// The control: without a deprecation the compact shape is unchanged.
#[test]
fn an_all_unit_enum_keeps_the_compact_shape() {
    assert_eq!(
        emitted::<Currency>(),
        serde_json::json!({
            "type": "string",
            "enum": ["Gbp", "Jpy"],
            "description": "Every variant is a unit and none is retired: the compact shape stands."
        })
    );
}

/// One field of each kind `required` tells apart: always present, optional by
/// its type, and optional because serde's wire form lets it be absent both
/// ways. `skip_serializing_if` is accepted only beside a `default`, which is
/// what makes `elided` absent on read as well as on write.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Draft {
    plain: u64,
    maybe: Option<u64>,
    #[serde(default)]
    defaulted: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    elided: String,
}

/// `required` names only what serde always reads and writes.
///
/// An `Option` may be absent because its type says so, and a
/// `#[serde(default)]` field because serde fills it in on read. Listing either
/// would describe a document the type never demands. The read below holds the
/// other half: a document naming only what `required` lists is one serde
/// accepts, so the schema cannot promise a request body that is refused.
#[test]
fn required_lists_only_what_serde_always_reads_and_writes() {
    assert_eq!(emitted::<Draft>()["required"], serde_json::json!(["plain"]));
    assert!(
        serde_json::from_str::<Draft>(r#"{"plain":1}"#).is_ok(),
        "a document carrying only the required fields must read"
    );
}

/// A container `#[serde(default)]`, which serde honours by filling every
/// missing field from the struct's own `Default`. `label` also carries
/// `skip_serializing_if`, which the container `default` makes absent-tolerant
/// on read as well as on write.
#[derive(Default, Schema, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Settings {
    retries: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    label: String,
}

/// Under a container `default`, no field is required.
///
/// serde reads `{}` into `Settings::default()`, so a `required` list naming
/// any field would call a document invalid that the type accepts, and a
/// `skip_serializing_if` field under it is accepted rather than refused.
#[test]
fn a_container_default_leaves_every_field_optional() {
    assert_eq!(emitted::<Settings>().get("required"), None);
    assert!(
        serde_json::from_str::<Settings>("{}").is_ok(),
        "an empty document must read under a container default"
    );
}

/// A merge patch: one member that may be cleared, and one that may not.
#[derive(Schema, serde::Deserialize)]
struct EntryPatch {
    #[serde(default)]
    #[schema(max_length = 4)]
    notes: kynos::schema::Nullable<String>,
    title: Option<String>,
}

/// A `Nullable` member is described as its `Option` is, its bound applying to
/// the value, and the `default` the derive asks of it keeps it out of
/// `required`: a patch naming nothing reads, as RFC 7396 says it may.
#[test]
fn a_nullable_member_is_optional_and_bounded_by_its_value() {
    let schema = emitted::<EntryPatch>();
    assert_eq!(schema.get("required"), None);
    assert_eq!(
        schema["properties"]["notes"],
        serde_json::json!({ "type": ["string", "null"], "maxLength": 4 })
    );

    let patch: EntryPatch = serde_json::from_str("{}").expect("an empty patch reads");
    assert!(patch.notes.is_absent());
    let patch: EntryPatch = serde_json::from_str(r#"{"notes":"longer"}"#).expect("the patch reads");
    let mut violations = kynos::schema::constraints::Violations::new();
    patch.check_constraints(kynos::schema::constraints::Pointer::root(), &mut violations);
    assert!(
        !violations.is_empty(),
        "a value past `max_length` breaks it"
    );
}

// --- A named field serde skips in one direction -----------------------------
//
// serde reads a `skip_serializing` field and never writes it, so it is a
// property under the `required` rule; it writes a `skip_deserializing` field
// and never reads it, so an object naming only what it reads leaves it out.
// These pin the emitted shape against what serde writes and reads;
// `docs/schema.md` states the rule. None carries a doc comment, which would add
// prose to the shapes compared.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Unsent {
    plain: u64,
    #[serde(skip_serializing, default)]
    defaulted: u64,
    #[serde(skip_serializing)]
    maybe: Option<u64>,
}

#[derive(Default, Schema, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct UnsentUnderDefault {
    plain: u64,
    #[serde(skip_serializing)]
    elided: u64,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Amendment {
    Now(u64),
    #[serde(skip_serializing)]
    Queued {
        at: u64,
        #[serde(skip_serializing)]
        note: u64,
    },
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Revised {
    id: u64,
    #[serde(skip_serializing, default)]
    revision: u64,
    #[serde(flatten)]
    #[schema(open)]
    extra: std::collections::BTreeMap<String, String>,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Annotated {
    id: u64,
    #[serde(flatten, skip_serializing)]
    #[schema(open)]
    extra: std::collections::BTreeMap<String, u64>,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Stamped {
    id: u64,
    #[serde(skip_deserializing)]
    stamp: u64,
}

/// A field serde reads and never writes is a property, left out of `required`
/// where serde reads it absent.
///
/// Left out of the schema, `defaulted` would admit the `"x"` serde refuses.
#[test]
fn a_named_field_serde_reads_and_never_writes_is_an_optional_property() {
    assert_eq!(
        emitted::<Unsent>(),
        serde_json::json!({
            "type": "object",
            "properties": {
                "plain": emitted::<u64>(),
                "defaulted": emitted::<u64>(),
                "maybe": emitted::<Option<u64>>(),
            },
            "required": ["plain"],
        })
    );
    let written = serde_json::to_value(Unsent {
        plain: 1,
        defaulted: 2,
        maybe: Some(3),
    })
    .expect("a struct serializes");
    assert_eq!(written, serde_json::json!({"plain": 1}));
    assert!(serde_json::from_value::<Unsent>(written).is_ok());
    assert!(
        serde_json::from_str::<Unsent>(r#"{"plain":1,"defaulted":"x"}"#).is_err(),
        "serde must refuse the value the property's schema refuses"
    );

    assert_eq!(
        emitted::<UnsentUnderDefault>(),
        serde_json::json!({
            "type": "object",
            "properties": {"plain": emitted::<u64>(), "elided": emitted::<u64>()},
        })
    );
    assert!(serde_json::from_str::<UnsentUnderDefault>("{}").is_ok());
}

/// Inside a variant serde never writes, a field serde never writes is only
/// read, so it is required as any other field serde reads.
#[test]
fn a_named_field_serde_never_writes_is_required_where_its_variant_is_never_written() {
    assert_eq!(
        emitted::<Amendment>()["oneOf"][1]["properties"]["Queued"],
        serde_json::json!({
            "type": "object",
            "properties": {"at": emitted::<u64>(), "note": emitted::<u64>()},
            "required": ["at", "note"],
        })
    );
    assert!(
        serde_json::from_str::<Amendment>(r#"{"Queued":{"at":1}}"#).is_err(),
        "serde must refuse the object `required` refuses"
    );
    assert!(serde_json::from_str::<Amendment>(r#"{"Queued":{"at":1,"note":2}}"#).is_ok());
}

/// Beside an open map, a field serde reads and never writes is named, so the
/// map's `unevaluatedProperties` does not reach it.
///
/// Left out, `revision` would meet the map's string schema, which refuses the
/// `{"id":1,"revision":2}` serde reads.
#[test]
fn a_named_field_serde_never_writes_is_named_beside_an_open_map() {
    let schema = emitted::<Revised>();
    assert_eq!(schema["properties"]["revision"], emitted::<u64>());
    assert_eq!(schema["required"], serde_json::json!(["id"]));
    assert_eq!(schema["unevaluatedProperties"], emitted::<String>());

    let read = serde_json::from_str::<Revised>(r#"{"id":1,"revision":2}"#)
        .expect("serde reads the field beside the map");
    assert_eq!(read.revision, 2);
    assert!(read.extra.is_empty(), "the field reached the map");
}

/// A flattened map serde never writes is still the object's open members on
/// read.
///
/// Left out, the object would admit the `{"id":1,"k":"v"}` serde refuses.
#[test]
fn a_flattened_map_serde_never_writes_is_still_open() {
    let schema = emitted::<Annotated>();
    assert_eq!(schema["unevaluatedProperties"], emitted::<u64>());
    assert_eq!(schema["required"], serde_json::json!(["id"]));

    let written = serde_json::to_value(Annotated {
        id: 1,
        extra: std::collections::BTreeMap::from([("k".to_owned(), 2)]),
    })
    .expect("a struct serializes");
    assert_eq!(written, serde_json::json!({"id": 1}));
    assert!(serde_json::from_str::<Annotated>(r#"{"id":1,"k":2}"#).is_ok());
    assert!(
        serde_json::from_str::<Annotated>(r#"{"id":1,"k":"v"}"#).is_err(),
        "serde must refuse the member `unevaluatedProperties` refuses"
    );
}

/// A field serde writes and never reads is left out of an object that
/// constrains no member it does not name, which admits it written and ignores
/// it read, as serde does.
#[test]
fn a_named_field_serde_never_reads_is_left_out() {
    assert_eq!(
        emitted::<Stamped>(),
        serde_json::json!({
            "type": "object",
            "properties": {"id": emitted::<u64>()},
            "required": ["id"],
        })
    );
    let written = serde_json::to_value(Stamped { id: 1, stamp: 2 }).expect("a struct serializes");
    assert_eq!(written, serde_json::json!({"id": 1, "stamp": 2}));
    assert!(serde_json::from_str::<Stamped>(r#"{"id":1,"stamp":"x"}"#).is_ok());
}

// --- A PhantomData member is the null serde writes and reads ----------------
//
// serde writes a `PhantomData` as `null` and requires it on read like any other
// member, so the schema names it as `null` rather than leaving it out. None
// carries a doc comment, for the reason the section above gives.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Marked<T> {
    id: u64,
    marker: std::marker::PhantomData<T>,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct MarkedTuple<T>(u64, std::marker::PhantomData<T>);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct FlatMarked<T> {
    id: u64,
    #[serde(flatten)]
    marker: std::marker::PhantomData<T>,
}

/// A named `PhantomData` is a required `null` property.
///
/// serde writes `{"id":1,"marker":null}` and refuses `{"id":1}`, which an
/// object leaving the field out admits.
#[test]
fn a_named_phantom_field_is_the_required_null_serde_writes() {
    assert_eq!(
        emitted::<Marked<User>>(),
        serde_json::json!({
            "type": "object",
            "properties": {"id": emitted::<u64>(), "marker": emitted::<()>()},
            "required": ["id", "marker"],
        })
    );

    let written = serde_json::to_value(Marked::<User> {
        id: 1,
        marker: std::marker::PhantomData,
    })
    .expect("a struct serializes");
    assert_eq!(written, serde_json::json!({"id": 1, "marker": null}));
    assert!(serde_json::from_value::<Marked<User>>(written).is_ok());
    assert!(
        serde_json::from_str::<Marked<User>>(r#"{"id":1}"#).is_err(),
        "serde must refuse the document `required` refuses"
    );
}

/// A positional `PhantomData` is the `null` serde writes in its position.
#[test]
fn a_positional_phantom_member_is_the_null_serde_writes() {
    assert_eq!(
        emitted::<MarkedTuple<User>>(),
        serde_json::json!({
            "type": "array",
            "prefixItems": [emitted::<u64>(), emitted::<()>()],
            "items": false,
            "minItems": 2,
        })
    );

    let written = serde_json::to_value(MarkedTuple::<User>(1, std::marker::PhantomData))
        .expect("a tuple serializes");
    assert_eq!(written, serde_json::json!([1, null]));
    assert!(serde_json::from_value::<MarkedTuple<User>>(written).is_ok());
    assert!(
        serde_json::from_str::<MarkedTuple<User>>("[1]").is_err(),
        "serde must refuse the array `minItems` refuses"
    );
}

/// A flattened `PhantomData` puts no member in the object serde writes and
/// reads none from it, so it is in no schema and claims no `Flatten` bound.
#[test]
fn a_flattened_phantom_field_is_left_out() {
    assert_eq!(
        emitted::<FlatMarked<User>>(),
        serde_json::json!({
            "type": "object",
            "properties": {"id": emitted::<u64>()},
            "required": ["id"],
        })
    );

    let written = serde_json::to_value(FlatMarked::<User> {
        id: 1,
        marker: std::marker::PhantomData,
    })
    .expect("a struct serializes");
    assert_eq!(written, serde_json::json!({"id": 1}));
    assert!(serde_json::from_value::<FlatMarked<User>>(written).is_ok());
}

// --- An object serde reads under deny_unknown_fields is closed --------------
//
// serde refuses a key naming no field it reads, so the object admits no member
// it does not name: `additionalProperties: false` where it composes nothing,
// and `unevaluatedProperties: false` where a flattened field contributes
// members through an `allOf`. None carries a doc comment, which would add prose
// to the shapes compared.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Strict {
    id: u64,
    #[serde(skip)]
    cache: u64,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Origin {
    host: String,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StrictOrigin {
    id: u64,
    #[serde(flatten)]
    origin: Origin,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, tag = "kind")]
enum StrictEvent {
    Created { at: u64 },
    Cleared,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, tag = "t", content = "c")]
enum StrictMessage {
    Text { body: String },
    Ping,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
enum StrictCommand {
    Move { x: u64 },
    Stop,
}

/// A struct serde reads under `deny_unknown_fields` admits only the members it
/// names.
///
/// Left open, it would admit the `{"id":1,"z":2}` serde refuses, and the
/// `{"id":1,"cache":2}` naming a field serde skips.
#[test]
fn a_struct_denying_unknown_fields_is_a_closed_object() {
    assert_eq!(
        emitted::<Strict>(),
        serde_json::json!({
            "type": "object",
            "properties": {"id": emitted::<u64>()},
            "required": ["id"],
            "additionalProperties": false,
        })
    );

    assert!(serde_json::from_str::<Strict>(r#"{"id":1}"#).is_ok());
    assert!(
        serde_json::from_str::<Strict>(r#"{"id":1,"z":2}"#).is_err(),
        "serde must refuse the member `additionalProperties` refuses"
    );
    assert!(
        serde_json::from_str::<Strict>(r#"{"id":1,"cache":2}"#).is_err(),
        "serde must refuse the skipped field `additionalProperties` refuses"
    );
}

/// Beside a flattened struct, the object is closed by `unevaluatedProperties`,
/// which sees the members the flattened struct names across the `allOf`.
///
/// `additionalProperties: false` would refuse `host`, which serde reads into
/// the flattened struct; `tests/flatten.rs` holds the emitted schema to both
/// documents against a validator.
#[test]
fn a_struct_denying_unknown_fields_beside_a_flattened_struct_is_closed_across_it() {
    let schema = emitted::<StrictOrigin>();
    assert_eq!(schema["unevaluatedProperties"], serde_json::json!(false));
    assert_eq!(schema.get("additionalProperties"), None);
    assert_eq!(
        schema["allOf"].as_array().map(Vec::len),
        Some(1),
        "the flattened struct is composed, not named"
    );

    assert!(serde_json::from_str::<StrictOrigin>(r#"{"id":1,"host":"h"}"#).is_ok());
    assert!(
        serde_json::from_str::<StrictOrigin>(r#"{"id":1,"host":"h","z":2}"#).is_err(),
        "serde must refuse the member `unevaluatedProperties` refuses"
    );
}

/// An internally tagged struct variant is a closed object of its tag and its
/// fields, and a unit variant stays open, since serde ignores every key beside
/// its tag whatever the container says.
#[test]
fn an_internally_tagged_enum_denying_unknown_fields_closes_its_struct_variants() {
    let schema = emitted::<StrictEvent>();
    assert_eq!(
        schema["oneOf"][0],
        serde_json::json!({
            "type": "object",
            "properties": {
                "kind": {"type": "string", "const": "Created"},
                "at": emitted::<u64>(),
            },
            "required": ["kind", "at"],
            "additionalProperties": false,
        })
    );
    assert_eq!(schema["oneOf"][1], tag_only("kind", "Cleared"));

    assert!(
        serde_json::from_str::<StrictEvent>(r#"{"kind":"Created","at":1,"z":2}"#).is_err(),
        "serde must refuse the member `additionalProperties` refuses"
    );
    assert!(
        serde_json::from_str::<StrictEvent>(r#"{"kind":"Cleared","z":2}"#).is_ok(),
        "serde reads a unit variant whatever sits beside its tag"
    );
}

/// An adjacently tagged branch is a closed object of its tag and its content,
/// and a struct variant's content is closed too.
#[test]
fn an_adjacently_tagged_enum_denying_unknown_fields_closes_every_branch() {
    let schema = emitted::<StrictMessage>();
    assert_eq!(
        schema["oneOf"][0]["additionalProperties"],
        serde_json::json!(false)
    );
    assert_eq!(
        schema["oneOf"][0]["properties"]["c"]["additionalProperties"],
        serde_json::json!(false)
    );
    assert_eq!(
        schema["oneOf"][1],
        serde_json::json!({
            "type": "object",
            "properties": {"t": {"type": "string", "const": "Ping"}},
            "required": ["t"],
            "additionalProperties": false,
        })
    );

    assert!(
        serde_json::from_str::<StrictMessage>(r#"{"t":"Ping","z":1}"#).is_err(),
        "serde must refuse the member beside the tag that `additionalProperties` refuses"
    );
    assert!(
        serde_json::from_str::<StrictMessage>(r#"{"t":"Text","c":{"body":"b","z":1}}"#).is_err(),
        "serde must refuse the member of the content that `additionalProperties` refuses"
    );
}

/// An externally tagged struct variant's payload is a closed object.
#[test]
fn an_externally_tagged_enum_denying_unknown_fields_closes_its_struct_payloads() {
    let schema = emitted::<StrictCommand>();
    assert_eq!(
        schema["oneOf"][0]["properties"]["Move"]["additionalProperties"],
        serde_json::json!(false)
    );
    assert_eq!(
        schema["oneOf"][1],
        serde_json::json!({"type": "string", "const": "Stop"})
    );

    assert!(
        serde_json::from_str::<StrictCommand>(r#"{"Move":{"x":1,"z":2}}"#).is_err(),
        "serde must refuse the member `additionalProperties` refuses"
    );
}

// --- A field serde reads under an alias is described under each name --------
//
// serde reads a field under its own name or under any `alias` it carries, and
// refuses a document naming two of them as a duplicate field. So each name is a
// property, a required field is present under exactly one name, and an optional
// one under at most one. None carries a doc comment, which would add prose to
// the shapes compared.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Aliased {
    #[serde(alias = "bee")]
    b: u64,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct OptionallyAliased {
    #[serde(alias = "bee")]
    b: Option<u64>,
    #[serde(default, alias = "sea", alias = "see")]
    c: u64,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenamedAliased {
    #[serde(alias = "created_at")]
    created_at: u64,
    #[serde(alias = "id")]
    id: u64,
}

/// A required field serde reads under an alias is a property under each name,
/// present under exactly one of them.
///
/// Naming `b` alone, and requiring it, refused the `{"bee":1}` serde reads and
/// admitted the `{"b":1,"bee":2}` it refuses.
#[test]
fn a_required_aliased_field_is_present_under_exactly_one_name() {
    assert_eq!(
        emitted::<Aliased>(),
        serde_json::json!({
            "type": "object",
            "properties": {"b": emitted::<u64>(), "bee": emitted::<u64>()},
            "allOf": [{"oneOf": [{"required": ["b"]}, {"required": ["bee"]}]}],
        })
    );

    for document in [r#"{"b":1}"#, r#"{"bee":1}"#] {
        assert!(
            serde_json::from_str::<Aliased>(document).is_ok(),
            "{document}"
        );
    }
    for document in ["{}", r#"{"b":1,"bee":2}"#] {
        assert!(
            serde_json::from_str::<Aliased>(document).is_err(),
            "serde must refuse what no `oneOf` branch or two of them admit: {document}"
        );
    }
}

/// An optional field serde reads under an alias is a property under each name,
/// present under at most one of them, with every pair of names refused
/// together.
#[test]
fn an_optional_aliased_field_is_present_under_at_most_one_name() {
    assert_eq!(
        emitted::<OptionallyAliased>(),
        serde_json::json!({
            "type": "object",
            "properties": {
                "b": emitted::<Option<u64>>(),
                "bee": emitted::<Option<u64>>(),
                "c": emitted::<u64>(),
                "sea": emitted::<u64>(),
                "see": emitted::<u64>(),
            },
            "allOf": [
                {"not": {"required": ["b", "bee"]}},
                {"not": {"anyOf": [
                    {"required": ["c", "sea"]},
                    {"required": ["c", "see"]},
                    {"required": ["sea", "see"]},
                ]}},
            ],
        })
    );

    for document in ["{}", r#"{"bee":1,"see":2}"#, r#"{"b":1,"sea":2}"#] {
        assert!(
            serde_json::from_str::<OptionallyAliased>(document).is_ok(),
            "{document}"
        );
    }
    for document in [
        r#"{"b":1,"bee":2}"#,
        r#"{"c":1,"see":2}"#,
        r#"{"sea":1,"see":2}"#,
    ] {
        assert!(
            serde_json::from_str::<OptionallyAliased>(document).is_err(),
            "serde must refuse the pair `not` refuses: {document}"
        );
    }
}

/// An alias is the literal name serde reads, which `rename_all` does not touch,
/// and one naming the field's own wire name adds nothing.
#[test]
fn an_alias_is_read_as_written_and_a_redundant_one_adds_nothing() {
    assert_eq!(
        emitted::<RenamedAliased>(),
        serde_json::json!({
            "type": "object",
            "properties": {
                "createdAt": emitted::<u64>(),
                "created_at": emitted::<u64>(),
                "id": emitted::<u64>(),
            },
            "required": ["id"],
            "allOf": [{"oneOf": [{"required": ["createdAt"]}, {"required": ["created_at"]}]}],
        })
    );

    for document in [r#"{"createdAt":1,"id":2}"#, r#"{"created_at":1,"id":2}"#] {
        assert!(
            serde_json::from_str::<RenamedAliased>(document).is_ok(),
            "{document}"
        );
    }
    assert!(
        serde_json::from_str::<RenamedAliased>(r#"{"createdAt":1,"created_at":1,"id":2}"#).is_err(),
        "serde must refuse the field under two names"
    );
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StrictAliased {
    #[serde(alias = "identifier")]
    id: u64,
}

/// A closed object names every name serde reads a field under, so it admits
/// the alias and still nothing serde refuses.
///
/// The `allOf` bounding the names makes `unevaluatedProperties` the closing
/// keyword, which sees the object's own `properties` as
/// `additionalProperties` would.
#[test]
fn a_closed_object_admits_a_field_under_its_alias() {
    assert_eq!(
        emitted::<StrictAliased>(),
        serde_json::json!({
            "type": "object",
            "properties": {"id": emitted::<u64>(), "identifier": emitted::<u64>()},
            "allOf": [{"oneOf": [{"required": ["id"]}, {"required": ["identifier"]}]}],
            "unevaluatedProperties": false,
        })
    );

    assert!(serde_json::from_str::<StrictAliased>(r#"{"identifier":1}"#).is_ok());
    assert!(
        serde_json::from_str::<StrictAliased>(r#"{"identifier":1,"z":2}"#).is_err(),
        "serde must refuse the member `unevaluatedProperties` refuses"
    );
}

// --- An externally tagged branch is its variant key alone -------------------
//
// serde reads an externally tagged enum from an object holding exactly one
// entry, with or without `deny_unknown_fields`, so every branch that is an
// object is closed. A unit variant is its name as a bare string.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Directive {
    Move { x: u64 },
    Say(String),
    Warp(u64, u64),
    Halt,
}

/// Each non-unit branch of an externally tagged enum admits only its variant
/// key.
///
/// Left open, a branch would admit the `{"Move":{"x":1},"z":3}` serde refuses.
#[test]
fn an_externally_tagged_branch_admits_only_its_variant_key() {
    let schema = emitted::<Directive>();
    for (index, variant) in ["Move", "Say", "Warp"].into_iter().enumerate() {
        let branch = &schema["oneOf"][index];
        assert_eq!(branch["required"], serde_json::json!([variant]), "{schema}");
        assert_eq!(
            branch["additionalProperties"],
            serde_json::json!(false),
            "{schema}"
        );
    }
    assert_eq!(
        schema["oneOf"][3],
        serde_json::json!({"type": "string", "const": "Halt"})
    );

    for document in [r#"{"Move":{"x":1}}"#, r#"{"Say":"s"}"#, r#"{"Warp":[1,2]}"#] {
        assert!(
            serde_json::from_str::<Directive>(document).is_ok(),
            "{document}"
        );
    }
    for document in [
        r#"{"Move":{"x":1},"z":3}"#,
        r#"{"Say":"s","z":3}"#,
        r#"{"Warp":[1,2],"z":3}"#,
        r#"{"z":3,"Say":"s"}"#,
    ] {
        assert!(
            serde_json::from_str::<Directive>(document).is_err(),
            "serde must refuse the member `additionalProperties` refuses: {document}"
        );
    }
}

// --- The derived query decoder reads only octets that are text -------------
//
// The recorded runtime exception checked here, because no other target
// exercises this refusal or the decoder's `+` handling and the macro crate
// cannot run an expansion: a declared value that is not UTF-8 is refused, `+`
// decodes to a space and an escaped `+` stays a `+`. It calls the derived
// decoder directly, with no server.

#[derive(Schema, QueryParams)]
struct Named {
    name: String,
    note: Option<String>,
    #[param(rename = "sortBy")]
    sort: Option<String>,
}

/// A declared value whose percent-decoded octets are not UTF-8 is refused,
/// naming the parameter by its wire name, rather than repaired into text the
/// client never sent. A name is matched once percent-decoded, an undeclared
/// pair is ignored whatever its octets, `+` decodes to a space and an escaped
/// `+` (`%2B`) is kept as a `+`.
#[test]
fn a_query_value_that_is_not_utf8_is_refused_naming_its_parameter() {
    use kynos::{error::rejection::QueryRejection, extract::params::query::DecodeQuery};

    for (query, parameter) in [
        ("name=caf%E9", "name"),
        ("name=%FF%FE", "name"),
        ("name=ok&note=%FF", "note"),
        ("name=ok&sortBy=%FF", "sortBy"),
        ("na%6De=%FF", "name"),
    ] {
        match <Named as DecodeQuery>::decode(Some(query)) {
            Err(QueryRejection::Invalid { name, detail }) => {
                assert_eq!(name, parameter, "{query}");
                assert_eq!(detail, "the percent-decoded value is not UTF-8", "{query}");
            }
            Err(other) => panic!("{query}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{query}: accepted as {:?}", decoded.name),
        }
    }

    for (query, expected) in [
        ("name=caf%C3%A9", "caf\u{e9}"),
        ("other=%FF&name=x", "x"),
        ("%FF=1&name=x", "x"),
        ("na%6De=x", "x"),
        ("name=a+b", "a b"),
        ("name=a%2Bb", "a+b"),
    ] {
        match <Named as DecodeQuery>::decode(Some(query)) {
            Ok(decoded) => assert_eq!(decoded.name, expected, "{query}"),
            Err(rejection) => panic!("{query}: refused: {rejection}"),
        }
    }
}

/// A declared parameter named by a second pair is refused, naming it by its
/// wire name, whether the two values agree, differ, or one is not text: a
/// field carries one value, and keeping either would guess at which one the
/// client meant. A name is matched once percent-decoded, so an escaped
/// spelling repeats it too; an undeclared name may repeat freely.
#[test]
fn a_query_parameter_given_twice_is_refused_naming_it() {
    use kynos::{error::rejection::QueryRejection, extract::params::query::DecodeQuery};

    for (query, parameter) in [
        ("name=a&name=b", "name"),
        ("name=a&name=a", "name"),
        ("name=%FF&name=ok", "name"),
        ("name=ok&note=a&note=b", "note"),
        ("name=ok&sortBy=a&na%6De=b", "name"),
        ("name=ok&sortBy=&sortBy", "sortBy"),
    ] {
        match <Named as DecodeQuery>::decode(Some(query)) {
            Err(QueryRejection::Invalid { name, detail }) => {
                assert_eq!(name, parameter, "{query}");
                assert_eq!(
                    detail, "the parameter is given more than once, and it carries one value",
                    "{query}"
                );
            }
            Err(other) => panic!("{query}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{query}: accepted as {:?}", decoded.name),
        }
    }

    match <Named as DecodeQuery>::decode(Some("other=1&name=x&other=2&sort=a&sort=b")) {
        Ok(decoded) => assert_eq!(decoded.name, "x"),
        Err(rejection) => panic!("an undeclared name repeated: refused: {rejection}"),
    }
}

/// The derived encoder writes each present pair under its wire name, every
/// octet outside RFC 3986 `unreserved` escaped in both halves, and omits an
/// absent optional one; what it writes decodes back to the group it encoded.
#[test]
fn a_derived_query_encoder_escapes_each_component_and_round_trips() {
    use kynos::extract::params::query::{DecodeQuery, EncodeQuery};

    let group = Named {
        name: "a b+c&d=\u{e9}".to_owned(),
        note: None,
        sort: Some("x~y.z_-".to_owned()),
    };
    let encoded = group.encode();

    assert_eq!(encoded, "name=a%20b%2Bc%26d%3D%C3%A9&sortBy=x~y.z_-");
    let decoded = <Named as DecodeQuery>::decode(Some(&encoded)).expect("what it encoded");
    assert_eq!(
        (decoded.name, decoded.note, decoded.sort),
        (group.name, group.note, group.sort)
    );
}

/// A group declaring no parameter.
#[derive(Schema, QueryParams)]
struct Unparameterised {}

/// A group declaring no parameter reads no pair, so any query, even one
/// whose octets are not UTF-8, decodes to it.
#[test]
fn a_group_without_parameters_decodes_from_any_query() {
    use kynos::extract::params::query::DecodeQuery;

    for query in [None, Some(""), Some("name=x&%FF=%FE"), Some("a&b=&=c")] {
        assert!(
            <Unparameterised as DecodeQuery>::decode(query).is_ok(),
            "{query:?}"
        );
    }
}

// --- A derived query parameter keeps its field's bounds ---------------------
//
// A recorded runtime exception for the reason the UTF-8 one is: a field's
// `#[schema(...)]` bounds reach its parameter's schema, and the derived decoder
// refuses a value that breaks one, or that breaks a bound its type declares.

/// A named number with a bound of its own, so a field's bound lands beside a
/// `$ref` and the type's is checked as well.
#[derive(Schema, ParamValue, Debug, PartialEq)]
struct Score(#[schema(maximum = 100)] u32);

#[derive(QueryParams)]
struct Bounded {
    #[schema(min_length = 2)]
    #[param(rename = "q")]
    search: String,
    #[schema(minimum = 1, maximum = 1000)]
    limit: Option<u32>,
    #[schema(minimum = 1)]
    score: Option<Score>,
}

/// The parameters `T` describes, as JSON.
fn query_parameters<T: QueryParamsTrait>() -> serde_json::Value {
    let mut registry = kynos::schema::registry::Registry::new();
    serde_json::to_value(T::parameters(&mut registry)).expect("parameters serialize")
}

/// `T`'s schema as a field or parameter of type `T` refers to it.
fn resolved<T: SchemaTrait>() -> serde_json::Value {
    let mut registry = kynos::schema::registry::Registry::new();
    serde_json::to_value(registry.resolve::<T>()).expect("a schema serializes")
}

/// `schema` with `bounds` written beside its own keywords.
fn bounded(mut schema: serde_json::Value, bounds: &serde_json::Value) -> serde_json::Value {
    for (keyword, bound) in bounds.as_object().expect("bounds are an object") {
        schema[keyword] = bound.clone();
    }
    schema
}

/// Each parameter's schema is its type's under the field's bounds, beside the
/// `$ref` for a named type, as the `Schema` derive writes the property. An
/// `Option<T>` field is described by `T`'s schema, never one admitting `null`:
/// a query string has no spelling of `null`, so `required: false` alone says
/// the parameter may be absent.
#[test]
fn a_query_parameter_carries_its_fields_bounds() {
    assert_eq!(
        query_parameters::<Bounded>(),
        serde_json::json!([
            {
                "name": "q",
                "in": "query",
                "required": true,
                "schema": bounded(resolved::<String>(), &serde_json::json!({"minLength": 2})),
            },
            {
                "name": "limit",
                "in": "query",
                "required": false,
                "schema": bounded(
                    resolved::<u32>(),
                    &serde_json::json!({"minimum": 1.0, "maximum": 1000.0}),
                ),
            },
            {
                "name": "score",
                "in": "query",
                "required": false,
                "schema": bounded(resolved::<Score>(), &serde_json::json!({"minimum": 1.0})),
            },
        ])
    );
}

/// A decoded value that breaks its field's bound, or its type's, is refused as
/// `Schema`, naming the parameter by its wire name with the failure at the
/// parameter's own pointer; an absent optional parameter breaks nothing.
#[test]
fn a_query_value_that_breaks_a_bound_is_refused_naming_its_parameter() {
    use kynos::{error::rejection::QueryRejection, extract::params::query::DecodeQuery};

    for (query, parameter, detail) in [
        ("q=a", "q", "must be at least 2 characters long"),
        ("q=ab&limit=0", "limit", "must be at least 1"),
        ("q=ab&limit=1001", "limit", "must be at most 1000"),
        ("q=ab&score=0", "score", "must be at least 1"),
        ("q=ab&score=101", "score", "must be at most 100"),
    ] {
        match <Bounded as DecodeQuery>::decode(Some(query)) {
            Err(QueryRejection::Schema { name, failures, .. }) => {
                assert_eq!(name, parameter, "{query}");
                assert_eq!(
                    failures,
                    std::collections::BTreeMap::from([(String::new(), detail.to_owned())]),
                    "{query}"
                );
            }
            Err(other) => panic!("{query}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{query}: accepted as {:?}", decoded.limit),
        }
    }

    for (query, limit, score) in [
        ("q=ab", None, None),
        ("q=ab&limit=1&score=1", Some(1), Some(Score(1))),
        ("q=ab&limit=1000&score=100", Some(1000), Some(Score(100))),
    ] {
        match <Bounded as DecodeQuery>::decode(Some(query)) {
            Ok(decoded) => {
                assert_eq!(decoded.limit, limit, "{query}");
                assert_eq!(decoded.score, score, "{query}");
            }
            Err(rejection) => panic!("{query}: refused: {rejection}"),
        }
    }
}

#[derive(Schema, QueryParams)]
struct Ratio {
    #[schema(minimum = 0, maximum = 1)]
    ratio: f64,
}

/// `NaN` parses as an `f64` but lies within no bound the document states, so
/// it is refused as `Schema`, the first bound it fails named.
#[test]
fn a_nan_query_value_is_refused_under_its_numeric_bounds() {
    use kynos::{error::rejection::QueryRejection, extract::params::query::DecodeQuery};

    match <Ratio as DecodeQuery>::decode(Some("ratio=NaN")) {
        Err(QueryRejection::Schema { name, failures, .. }) => {
            assert_eq!(name, "ratio");
            assert_eq!(
                failures,
                std::collections::BTreeMap::from([(
                    String::new(),
                    "must be at least 0".to_owned()
                )])
            );
        }
        Err(other) => panic!("refused for another reason: {other}"),
        Ok(decoded) => panic!("accepted as {}", decoded.ratio),
    }
}

// --- A derived query list carries several values ----------------------------
//
// The recorded runtime exception again: a `Vec<T>` field is one parameter of
// several items, exploded over repeated pairs by default or delimited by commas
// in one pair under `#[param(explode = false)]`, and the derive's decoder,
// encoder and description must agree on which.

#[derive(Schema, ParamValue, serde::Serialize, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum Diet {
    Vegan,
    GlutenFree,
}

#[derive(QueryParams, Debug)]
struct Facets {
    /// Every pair named `diet`.
    diet: Vec<Diet>,
    #[param(explode = false)]
    #[schema(max_items = 3)]
    cuisine: Vec<String>,
    #[param(rename = "n", explode = true)]
    scores: Vec<Score>,
}

/// A list parameter is described as an array of its items, `required: false`
/// because a query string carries an empty list as no pair at all, with its
/// `style` and `explode` written out and its field's bounds on the array.
#[test]
fn a_query_list_is_described_as_an_array_with_its_style() {
    assert_eq!(
        query_parameters::<Facets>(),
        serde_json::json!([
            {
                "name": "diet",
                "in": "query",
                "description": "Every pair named `diet`.",
                "required": false,
                "schema": resolved::<Vec<Diet>>(),
                "style": "form",
                "explode": true,
            },
            {
                "name": "cuisine",
                "in": "query",
                "required": false,
                "schema": bounded(resolved::<Vec<String>>(), &serde_json::json!({"maxItems": 3})),
                "style": "form",
                "explode": false,
            },
            {
                "name": "n",
                "in": "query",
                "required": false,
                "schema": resolved::<Vec<Score>>(),
                "style": "form",
                "explode": true,
            },
        ])
    );
}

#[derive(QueryParams, Debug)]
struct Selected {
    #[schema(min_items = 1)]
    id: Vec<u64>,
}

/// A list whose field requires an item is `required: true`, since its absence
/// is its emptiness, and the decoder refuses that absence as too few items,
/// so the document and the decoder agree on what a request must carry.
#[test]
fn a_query_list_requiring_an_item_is_a_required_parameter() {
    use kynos::{error::rejection::QueryRejection, extract::params::query::DecodeQuery};

    assert_eq!(
        query_parameters::<Selected>(),
        serde_json::json!([{
            "name": "id",
            "in": "query",
            "required": true,
            "schema": bounded(resolved::<Vec<u64>>(), &serde_json::json!({"minItems": 1})),
            "style": "form",
            "explode": true,
        }])
    );
    for query in [None, Some(""), Some("other=1")] {
        match <Selected as DecodeQuery>::decode(query) {
            Err(QueryRejection::Schema { name, failures, .. }) => {
                assert_eq!(name, "id", "{query:?}");
                assert_eq!(
                    failures,
                    std::collections::BTreeMap::from([(
                        String::new(),
                        "must hold at least 1 items".to_owned()
                    )]),
                    "{query:?}"
                );
            }
            Err(other) => panic!("{query:?}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{query:?}: accepted as {decoded:?}"),
        }
    }
    match <Selected as DecodeQuery>::decode(Some("id=7")) {
        Ok(decoded) => assert_eq!(decoded.id, [7]),
        Err(rejection) => panic!("refused: {rejection}"),
    }
}

/// An exploded list reads every pair naming it, in wire order, and a delimited
/// one splits its one pair at each literal comma before decoding, so an
/// escaped `%2C` stays inside its item. No pair is the empty list; an empty
/// value is one empty item, as RFC 6570 reads it.
#[test]
fn a_query_list_decodes_each_item_in_wire_order() {
    use kynos::extract::params::query::DecodeQuery;

    for (query, diet, cuisine, scores) in [
        (None, vec![], vec![], vec![]),
        (Some(""), vec![], vec![], vec![]),
        (
            Some("diet=vegan&n=3&diet=gluten-free&n=1&diet=vegan"),
            vec![Diet::Vegan, Diet::GlutenFree, Diet::Vegan],
            vec![],
            vec![Score(3), Score(1)],
        ),
        (
            Some("cuisine=thai,korean"),
            vec![],
            vec!["thai", "korean"],
            vec![],
        ),
        (
            Some("cuisine=a%2Cb,c+d"),
            vec![],
            vec!["a,b", "c d"],
            vec![],
        ),
        (Some("cuisine="), vec![], vec![""], vec![]),
        (Some("cuisine=,"), vec![], vec!["", ""], vec![]),
    ] {
        match <Facets as DecodeQuery>::decode(query) {
            Ok(decoded) => {
                assert_eq!(decoded.diet, diet, "{query:?}");
                assert_eq!(decoded.cuisine, cuisine, "{query:?}");
                assert_eq!(decoded.scores, scores, "{query:?}");
            }
            Err(rejection) => panic!("{query:?}: refused: {rejection}"),
        }
    }
}

/// An item that is not text or does not parse is refused naming the parameter
/// and the item's index; a delimited list is one pair, so a second is refused
/// as a scalar's is. An item breaking its type's bound is refused at its
/// index's pointer, and the list breaking its field's bound at the parameter's.
#[test]
fn a_query_list_item_is_refused_at_its_index() {
    use kynos::{error::rejection::QueryRejection, extract::params::query::DecodeQuery};

    for (query, parameter, expected) in [
        (
            "diet=vegan&diet=paleo",
            "diet",
            "item 1: expected one of `vegan`, `gluten-free`",
        ),
        (
            "n=1&n=2&n=%FF",
            "n",
            "item 2: the percent-decoded value is not UTF-8",
        ),
        (
            "cuisine=a,%FF",
            "cuisine",
            "item 1: the percent-decoded value is not UTF-8",
        ),
        (
            "cuisine=a&cuisine=b",
            "cuisine",
            "the parameter is given more than once, and it carries one value",
        ),
    ] {
        match <Facets as DecodeQuery>::decode(Some(query)) {
            Err(QueryRejection::Invalid { name, detail }) => {
                assert_eq!(name, parameter, "{query}");
                assert_eq!(detail, expected, "{query}");
            }
            Err(other) => panic!("{query}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{query}: accepted as {decoded:?}"),
        }
    }

    let invalid = <Facets as DecodeQuery>::decode(Some("n=x"));
    assert!(
        matches!(
            &invalid,
            Err(QueryRejection::Invalid { name, detail })
                if name == "n" && detail.starts_with("item 0: ")
        ),
        "{invalid:?}"
    );

    for (query, parameter, pointer, detail) in [
        ("n=1&n=101", "n", "/1", "must be at most 100"),
        (
            "cuisine=a,b,c,d",
            "cuisine",
            "",
            "must hold at most 3 items",
        ),
    ] {
        match <Facets as DecodeQuery>::decode(Some(query)) {
            Err(QueryRejection::Schema { name, failures, .. }) => {
                assert_eq!(name, parameter, "{query}");
                assert_eq!(
                    failures,
                    std::collections::BTreeMap::from([(pointer.to_owned(), detail.to_owned())]),
                    "{query}"
                );
            }
            Err(other) => panic!("{query}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{query}: accepted as {decoded:?}"),
        }
    }
}

/// The encoder writes an exploded list as one pair per item and a delimited
/// one as one pair whose items are joined by a literal comma, each item
/// escaped so a comma inside one survives, and omits an empty list; what it
/// writes decodes back to the group it encoded.
#[test]
fn a_derived_query_list_encodes_and_round_trips() {
    use kynos::extract::params::query::{DecodeQuery, EncodeQuery};

    let group = Facets {
        diet: vec![Diet::GlutenFree, Diet::Vegan],
        cuisine: vec!["a,b".to_owned(), String::new(), "c d".to_owned()],
        scores: vec![],
    };
    let encoded = group.encode();

    assert_eq!(encoded, "diet=gluten-free&diet=vegan&cuisine=a%2Cb,,c%20d");
    let decoded = <Facets as DecodeQuery>::decode(Some(&encoded)).expect("what it encoded");
    assert_eq!(
        (decoded.diet, decoded.cuisine, decoded.scores),
        (group.diet, group.cuisine, group.scores)
    );
    let empty = Facets {
        diet: vec![],
        cuisine: vec![],
        scores: vec![],
    };
    assert_eq!(empty.encode(), "");
}

// --- A defaulted query parameter binds its default when absent -------------
//
// A recorded runtime exception for the reason the bounds one is: a field's
// `#[param(default = ...)]` is what the decoder binds when no pair names it,
// what the description states as the schema's `default`, and a default
// breaking the field's bounds is refused when the router is built.

/// The default `limit`, a constant the group names.
const DEFAULT_LIMIT: u32 = 50;

#[derive(Schema, ParamValue, serde::Serialize, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Order {
    Asc,
    Desc,
}

#[derive(QueryParams, Debug)]
struct Defaulted {
    /// A number literal, typed by the field.
    #[param(default = false)]
    deleted: bool,
    /// A `const` the group shares with its handlers, widened by `From`.
    #[param(default = DEFAULT_LIMIT)]
    #[schema(minimum = 1, maximum = 200)]
    limit: u64,
    /// A unit variant.
    #[param(default = Order::Desc)]
    order: Order,
    /// A string literal, through `String`'s `From<&str>`.
    #[param(default = "en")]
    lang: String,
    /// A negated literal.
    #[param(default = -1.5)]
    offset: f64,
}

/// An absent defaulted parameter binds its default, and one a pair names
/// binds what it carries, under the field's bounds as any other value is.
#[test]
fn an_absent_defaulted_query_parameter_binds_its_default() {
    use kynos::{error::rejection::QueryRejection, extract::params::query::DecodeQuery};

    for query in [None, Some(""), Some("other=1")] {
        let decoded = <Defaulted as DecodeQuery>::decode(query).expect("every parameter defaults");
        assert_eq!(
            (
                decoded.deleted,
                decoded.limit,
                decoded.order,
                decoded.lang.as_str(),
                decoded.offset,
            ),
            (false, 50, Order::Desc, "en", -1.5),
            "{query:?}"
        );
    }

    let decoded =
        <Defaulted as DecodeQuery>::decode(Some("deleted=true&limit=7&order=asc&lang=fr&offset=2"))
            .expect("every parameter given");
    assert_eq!(
        (
            decoded.deleted,
            decoded.limit,
            decoded.order,
            decoded.lang.as_str(),
            decoded.offset,
        ),
        (true, 7, Order::Asc, "fr", 2.0)
    );

    assert!(matches!(
        <Defaulted as DecodeQuery>::decode(Some("limit=201")),
        Err(QueryRejection::Schema { name, .. }) if name == "limit"
    ));
}

/// A defaulted parameter is `required: false`, since a client may leave it
/// out, and its schema states the default as the JSON its schema types: a
/// number, a boolean, or the text a named string type writes.
#[test]
fn a_defaulted_query_parameter_states_its_default() {
    let parameters = query_parameters::<Defaulted>();
    let stated: Vec<(&str, &serde_json::Value, &serde_json::Value)> = parameters
        .as_array()
        .expect("a parameter list")
        .iter()
        .map(|parameter| {
            (
                parameter["name"].as_str().expect("a name"),
                &parameter["required"],
                &parameter["schema"]["default"],
            )
        })
        .collect();
    assert_eq!(
        stated,
        [
            (
                "deleted",
                &serde_json::json!(false),
                &serde_json::json!(false)
            ),
            ("limit", &serde_json::json!(false), &serde_json::json!(50)),
            (
                "order",
                &serde_json::json!(false),
                &serde_json::json!("desc")
            ),
            ("lang", &serde_json::json!(false), &serde_json::json!("en")),
            (
                "offset",
                &serde_json::json!(false),
                &serde_json::json!(-1.5)
            ),
        ]
    );
}

/// A default `limit` above the field's own `maximum`.
const OVERSIZED_LIMIT: u32 = 500;

/// A default score above the type's own `maximum`.
const OVERSIZED_SCORE: Score = Score(101);

#[derive(QueryParams)]
struct MisdefaultedPage {
    #[param(default = OVERSIZED_LIMIT)]
    #[schema(maximum = 200)]
    limit: u32,
    #[param(default = OVERSIZED_SCORE)]
    #[schema(minimum = 1)]
    score: Score,
}

#[kynos::get("/misdefaulted")]
async fn by_misdefaulted_page(
    kynos::extract::params::query::Query(page): kynos::extract::params::query::Query<
        MisdefaultedPage,
    >,
) -> kynos::response::status::NoContent {
    let _ = page;
    kynos::response::status::NoContent
}

/// A default breaking its field's bounds, or its type's, is a violation
/// located at each operation taking the group, so the router refuses to build
/// rather than state a default the API refuses or bind a value no request
/// could carry.
#[test]
fn a_router_refuses_a_default_breaking_its_parameters_bounds() {
    use kynos::router::error::RouterError;

    let router = kynos::Router::<()>::new().mount(kynos::routes![by_misdefaulted_page]);
    let Err(kynos::Error::Invalid { violations }) = router.openapi() else {
        panic!("a router describing a broken default was built");
    };
    let refused: Vec<_> = violations
        .into_iter()
        .filter_map(|violation| match violation.error {
            RouterError::ParameterDefault {
                group,
                parameter,
                default,
                failures,
            } => Some((
                violation.location,
                group.rsplit("::").next().unwrap_or(group),
                parameter,
                default,
                failures,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        refused,
        [
            (
                "#/paths/~1misdefaulted/get".to_owned(),
                "MisdefaultedPage",
                "limit".to_owned(),
                "500".to_owned(),
                vec!["must be at most 200".to_owned()],
            ),
            (
                "#/paths/~1misdefaulted/get".to_owned(),
                "MisdefaultedPage",
                "score".to_owned(),
                "101".to_owned(),
                vec!["must be at most 100".to_owned()],
            ),
        ]
    );
}

// --- A flattened query group's parameters are its parent's -----------------
//
// A recorded runtime exception for the reason the bounds one is: a
// `#[param(flatten)]` field is decoded, described and encoded by its own
// group, from the same query string, and a name it shares with its parent is
// refused when the router is built.

#[derive(QueryParams, Debug, PartialEq)]
struct PageParams {
    cursor: Option<String>,
    #[param(default = 50)]
    #[schema(minimum = 1, maximum = 200)]
    limit: u32,
}

#[derive(QueryParams, Debug, PartialEq)]
struct ListEntries {
    #[param(flatten)]
    page: PageParams,
    #[param(default = false)]
    deleted: bool,
    status: Option<String>,
}

/// Two levels of flattening, beside a field named `query`, which the
/// decoder's own argument must not be shadowed by.
#[derive(QueryParams, Debug, PartialEq)]
struct SearchEntries {
    query: Option<String>,
    #[param(flatten)]
    entries: ListEntries,
}

/// A group generic over the group it flattens.
#[derive(QueryParams, Debug, PartialEq)]
struct Filtered<T> {
    #[param(flatten)]
    inner: T,
    tag: Vec<String>,
}

/// Each flattened field is decoded from the whole query string by its own
/// group, nested groups included, so its defaults, its bounds and its refusal
/// of a repeated pair hold as they do when it is the handler's own group.
#[test]
fn a_flattened_query_group_decodes_from_the_same_query() {
    use kynos::{error::rejection::QueryRejection, extract::params::query::DecodeQuery};

    let decoded = <SearchEntries as DecodeQuery>::decode(Some(
        "status=open&limit=7&query=rust&cursor=c1&deleted=true",
    ))
    .expect("every parameter given");
    assert_eq!(
        decoded,
        SearchEntries {
            query: Some("rust".to_owned()),
            entries: ListEntries {
                page: PageParams {
                    cursor: Some("c1".to_owned()),
                    limit: 7,
                },
                deleted: true,
                status: Some("open".to_owned()),
            },
        }
    );

    let absent = <SearchEntries as DecodeQuery>::decode(None).expect("nothing is required");
    assert_eq!(
        absent.entries,
        ListEntries {
            page: PageParams {
                cursor: None,
                limit: 50,
            },
            deleted: false,
            status: None,
        }
    );

    for (query, refused) in [("limit=1&limit=2", "limit"), ("limit=201", "limit")] {
        match <SearchEntries as DecodeQuery>::decode(Some(query)) {
            Err(QueryRejection::Invalid { name, .. } | QueryRejection::Schema { name, .. }) => {
                assert_eq!(name, refused, "{query}");
            }
            other => panic!("{query}: {other:?}"),
        }
    }

    let generic = <Filtered<PageParams> as DecodeQuery>::decode(Some("tag=a&limit=3&tag=b"))
        .expect("a generic parent");
    assert_eq!(
        (generic.inner.limit, generic.tag),
        (3, vec!["a".to_owned(), "b".to_owned()])
    );
}

/// A flattened group's parameters are described in its field's place, in
/// declaration order, each as its own group describes it.
#[test]
fn a_flattened_query_group_is_described_in_its_fields_place() {
    let names = |parameters: serde_json::Value| -> Vec<(String, bool)> {
        parameters
            .as_array()
            .expect("a parameter list")
            .iter()
            .map(|parameter| {
                (
                    parameter["name"].as_str().expect("a name").to_owned(),
                    parameter["required"].as_bool().expect("required"),
                )
            })
            .collect()
    };
    let expected = |names: &[&str]| -> Vec<(String, bool)> {
        names
            .iter()
            .map(|name| ((*name).to_owned(), false))
            .collect()
    };
    assert_eq!(
        names(query_parameters::<SearchEntries>()),
        expected(&["query", "cursor", "limit", "deleted", "status"])
    );
    assert_eq!(
        query_parameters::<ListEntries>()[1],
        query_parameters::<PageParams>()[1]
    );
    assert_eq!(
        names(query_parameters::<Filtered<PageParams>>()),
        expected(&["cursor", "limit", "tag"])
    );
}

/// The encoder writes a flattened group's pairs in its field's place, and
/// what it writes decodes back to the group it encoded.
#[test]
fn a_flattened_query_group_encodes_and_round_trips() {
    use kynos::extract::params::query::{DecodeQuery, EncodeQuery};

    let group = SearchEntries {
        query: Some("a b".to_owned()),
        entries: ListEntries {
            page: PageParams {
                cursor: None,
                limit: 9,
            },
            deleted: false,
            status: Some("open".to_owned()),
        },
    };
    let encoded = group.encode();

    assert_eq!(encoded, "query=a%20b&limit=9&deleted=false&status=open");
    assert_eq!(
        <SearchEntries as DecodeQuery>::decode(Some(&encoded)).expect("what it encoded"),
        group
    );
}

/// A group naming `limit` beside the `PageParams` it flattens.
#[derive(QueryParams)]
struct LimitTwice {
    #[param(flatten)]
    page: PageParams,
    limit: Option<u32>,
}

/// A group flattening `PageParams` beside a group that flattens it again.
#[derive(QueryParams)]
struct PagedTwice {
    #[param(flatten)]
    entries: ListEntries,
    #[param(flatten)]
    page: PageParams,
}

#[kynos::get("/limit-twice")]
async fn by_limit_twice(
    kynos::extract::params::query::Query(query): kynos::extract::params::query::Query<LimitTwice>,
) -> kynos::response::status::NoContent {
    let _ = query;
    kynos::response::status::NoContent
}

#[kynos::get("/paged-twice")]
async fn by_paged_twice(
    kynos::extract::params::query::Query(query): kynos::extract::params::query::Query<PagedTwice>,
) -> kynos::response::status::NoContent {
    let _ = query;
    kynos::response::status::NoContent
}

/// A name a flattened group shares with its parent, or with another group the
/// parent flattens, is a violation located at each operation taking the
/// parent: both fields would read the one pair, and the description carries
/// it once.
#[test]
fn a_router_refuses_a_name_a_flattened_group_repeats() {
    use kynos::router::error::RouterError;

    let router = kynos::Router::<()>::new().mount(kynos::routes![by_limit_twice, by_paged_twice]);
    let Err(kynos::Error::Invalid { violations }) = router.openapi() else {
        panic!("a router describing a repeated name was built");
    };
    let refused: Vec<_> = violations
        .into_iter()
        .filter_map(|violation| match violation.error {
            RouterError::DuplicateQueryParameter { group, parameter } => Some((
                violation.location,
                group.rsplit("::").next().unwrap_or(group),
                parameter,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        refused,
        [
            (
                "#/paths/~1limit-twice/get".to_owned(),
                "LimitTwice",
                "limit".to_owned()
            ),
            (
                "#/paths/~1paged-twice/get".to_owned(),
                "PagedTwice",
                "cursor".to_owned()
            ),
            (
                "#/paths/~1paged-twice/get".to_owned(),
                "PagedTwice",
                "limit".to_owned()
            ),
        ]
    );
}

// --- Path, header and cookie parameters keep their fields' bounds -----------
//
// The same recorded exception as the query parameter's: each other parameter
// derive writes a field's `#[schema(...)]` bounds into its description and
// refuses a decoded value that breaks one, or one its type declares.
// None derives `Schema`: each parameter derive reads the attribute itself,
// as the query group above does.

#[derive(PathParams)]
struct BoundedPath {
    #[schema(minimum = 1)]
    #[param(rename = "id")]
    user_id: u64,
    #[schema(minimum = 1)]
    score: Score,
}

#[derive(HeaderParams)]
struct BoundedHeaders {
    #[schema(max_length = 8)]
    #[header(rename = "X-Request-Id")]
    request_id: String,
    #[schema(minimum = 1)]
    #[header(rename = "X-Score")]
    score: Option<Score>,
}

#[cfg(feature = "cookie")]
#[derive(kynos::CookieParams)]
struct BoundedCookies {
    #[schema(min_length = 4)]
    session: String,
    #[schema(minimum = 1)]
    score: Option<Score>,
}

/// `parameters` as JSON.
fn described(parameters: &[kynos::openapi::Parameter]) -> serde_json::Value {
    serde_json::to_value(parameters).expect("parameters serialize")
}

/// One failure at the value's own pointer, as a parameter's check reports it.
fn at_the_value(detail: &str) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([(String::new(), detail.to_owned())])
}

/// A path parameter's schema is its type's under the field's bounds, beside
/// the `$ref` for a named type.
#[test]
fn a_path_parameter_carries_its_fields_bounds() {
    let mut registry = kynos::schema::registry::Registry::new();
    assert_eq!(
        described(&BoundedPath::parameters(&mut registry)),
        serde_json::json!([
            {
                "name": "id",
                "in": "path",
                "required": true,
                "schema": bounded(resolved::<u64>(), &serde_json::json!({"minimum": 1.0})),
            },
            {
                "name": "score",
                "in": "path",
                "required": true,
                "schema": bounded(resolved::<Score>(), &serde_json::json!({"minimum": 1.0})),
            },
        ])
    );
}

/// A captured value that breaks its field's bound, or its type's, is refused
/// as `Schema`, naming the parameter by its wire name.
#[test]
fn a_path_value_that_breaks_a_bound_is_refused_naming_its_parameter() {
    use kynos::{error::rejection::PathRejection, extract::params::path::DecodePath};

    for (values, parameter, detail) in [
        ([("id", "0"), ("score", "1")], "id", "must be at least 1"),
        ([("id", "1"), ("score", "0")], "score", "must be at least 1"),
        (
            [("id", "1"), ("score", "101")],
            "score",
            "must be at most 100",
        ),
    ] {
        match BoundedPath::decode(&values) {
            Err(PathRejection::Schema { name, failures, .. }) => {
                assert_eq!(name, parameter, "{values:?}");
                assert_eq!(failures, at_the_value(detail), "{values:?}");
            }
            Err(other) => panic!("{values:?}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{values:?}: accepted as {}", decoded.user_id),
        }
    }

    let decoded = BoundedPath::decode(&[("id", "1"), ("score", "100")])
        .expect("values within their bounds are read");
    assert_eq!((decoded.user_id, decoded.score), (1, Score(100)));
}

/// A header's schema carries its field's bounds, as a request parameter and as
/// a response header alike, and an `Option<T>` header is described by `T`'s
/// schema in both.
#[test]
fn a_header_carries_its_fields_bounds_in_either_direction() {
    let request_id = bounded(resolved::<String>(), &serde_json::json!({"maxLength": 8}));
    let score = bounded(resolved::<Score>(), &serde_json::json!({"minimum": 1.0}));

    let mut registry = kynos::schema::registry::Registry::new();
    assert_eq!(
        described(&BoundedHeaders::parameters(&mut registry)),
        serde_json::json!([
            {"name": "X-Request-Id", "in": "header", "required": true, "schema": request_id},
            {"name": "X-Score", "in": "header", "required": false, "schema": score},
        ])
    );
    assert_eq!(
        serde_json::to_value(BoundedHeaders::response_headers(&mut registry))
            .expect("headers serialize"),
        serde_json::json!({
            "X-Request-Id": {"required": true, "schema": request_id},
            "X-Score": {"required": false, "schema": score},
        })
    );
}

/// A header value that breaks its field's bound, or its type's, is refused as
/// `Schema`, naming the header; an absent optional header breaks nothing.
#[test]
fn a_header_value_that_breaks_a_bound_is_refused_naming_it() {
    use kynos::{error::rejection::HeaderRejection, extract::params::header::DecodeHeaders};

    for (fields, header, detail) in [
        (
            &[("x-request-id", b"r-123456789".as_slice())][..],
            "X-Request-Id",
            "must be at most 8 characters long",
        ),
        (
            &[("x-request-id", b"r-1"), ("x-score", b"0")],
            "X-Score",
            "must be at least 1",
        ),
        (
            &[("x-request-id", b"r-1"), ("x-score", b"101")],
            "X-Score",
            "must be at most 100",
        ),
    ] {
        match BoundedHeaders::decode(&header_map(fields)) {
            Err(HeaderRejection::Schema { name, failures, .. }) => {
                assert_eq!(name, header, "{fields:?}");
                assert_eq!(failures, at_the_value(detail), "{fields:?}");
            }
            Err(other) => panic!("{fields:?}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{fields:?}: accepted as {:?}", decoded.request_id),
        }
    }

    for (fields, score) in [
        (&[("x-request-id", b"r-1".as_slice())][..], None),
        (
            &[("x-request-id", b"r-1"), ("x-score", b"100")],
            Some(Score(100)),
        ),
    ] {
        let decoded = BoundedHeaders::decode(&header_map(fields))
            .expect("values within their bounds are read");
        assert_eq!(decoded.score, score, "{fields:?}");
    }
}

/// A cookie's schema carries its field's bounds, and a value that breaks one,
/// or its type's, is refused as `Schema`, naming the cookie.
#[cfg(feature = "cookie")]
#[test]
fn a_cookie_carries_its_fields_bounds_and_refuses_a_value_breaking_one() {
    use kynos::{
        error::rejection::CookieRejection,
        extract::params::cookie::CookieParams,
        http::{HeaderMap, HeaderValue, header::COOKIE},
    };

    let mut registry = kynos::schema::registry::Registry::new();
    let schemas: Vec<_> = described(&BoundedCookies::parameters(&mut registry))
        .as_array()
        .expect("parameters are a list")
        .iter()
        .map(|parameter| parameter["schema"].clone())
        .collect();
    assert_eq!(
        schemas,
        [
            bounded(resolved::<String>(), &serde_json::json!({"minLength": 4})),
            bounded(resolved::<Score>(), &serde_json::json!({"minimum": 1.0})),
        ]
    );

    let jar = |field: &'static str| {
        let mut headers = HeaderMap::new();
        headers.append(COOKIE, HeaderValue::from_static(field));
        headers
    };

    for (field, cookie, detail) in [
        (
            "session=s-1",
            "session",
            "must be at least 4 characters long",
        ),
        ("session=s-12; score=0", "score", "must be at least 1"),
        ("session=s-12; score=101", "score", "must be at most 100"),
    ] {
        match BoundedCookies::decode(&jar(field)) {
            Err(CookieRejection::Schema { name, failures, .. }) => {
                assert_eq!(name, cookie, "{field}");
                assert_eq!(failures, at_the_value(detail), "{field}");
            }
            Err(other) => panic!("{field}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{field}: accepted as {}", decoded.session),
        }
    }

    for (field, score) in [
        ("session=s-12", None),
        ("session=s-12; score=100", Some(Score(100))),
    ] {
        let decoded =
            BoundedCookies::decode(&jar(field)).expect("values within their bounds are read");
        assert_eq!(decoded.score, score, "{field}");
    }
}

// --- A parameter answers with the problem its field's type names ----------
//
// The same recorded exception: what the decoder a derive generates carries,
// and what the group reports for the description to declare.

/// The problem [`PageNumber`] names for a broken bound.
const PAGE_OUT_OF_RANGE: kynos::schema::constraints::ConstraintProblem =
    kynos::schema::constraints::ConstraintProblem::of_type(
        "https://errors.example.com/page-out-of-range",
    );

/// A parameter value naming its own problem.
#[derive(Schema, ParamValue, Debug, PartialEq)]
#[schema(constraint_problem = PAGE_OUT_OF_RANGE)]
struct PageNumber(#[schema(maximum = 100)] u32);

#[derive(QueryParams)]
struct NamedQuery {
    #[schema(minimum = 1)]
    page: Option<PageNumber>,
    #[schema(minimum = 1)]
    limit: Option<u32>,
}

#[derive(PathParams)]
struct NamedPath {
    page: PageNumber,
}

#[derive(HeaderParams)]
struct NamedHeaders {
    #[header(rename = "X-Page")]
    page: Option<PageNumber>,
}

#[cfg(feature = "cookie")]
#[derive(kynos::CookieParams)]
struct NamedCookies {
    page: Option<PageNumber>,
}

/// A value breaking its field's bound, or its type's, carries the problem its
/// field's type names, and a field whose type names none carries none; each
/// group reports the problems its fields name once per field.
#[test]
fn a_parameter_carries_the_problem_its_field_type_names() {
    use kynos::{
        error::rejection::{HeaderRejection, PathRejection, QueryRejection},
        extract::params::{
            header::{DecodeHeaders, HeaderParams},
            path::{DecodePath, PathParams},
            query::{DecodeQuery, QueryParams},
        },
        http::{HeaderMap, HeaderValue},
    };

    for (query, named) in [
        ("page=0", Some(PAGE_OUT_OF_RANGE)),
        ("page=101", Some(PAGE_OUT_OF_RANGE)),
        ("limit=0", None),
    ] {
        match NamedQuery::decode(Some(query)) {
            Err(QueryRejection::Schema { problem, .. }) => assert_eq!(problem, named, "{query}"),
            Err(other) => panic!("{query}: refused for another reason: {other}"),
            Ok(_) => panic!("{query}: accepted"),
        }
    }
    assert_eq!(NamedQuery::constraint_problems(), [PAGE_OUT_OF_RANGE]);

    assert!(matches!(
        NamedPath::decode(&[("page", "101")]),
        Err(PathRejection::Schema {
            problem: Some(PAGE_OUT_OF_RANGE),
            ..
        })
    ));
    assert_eq!(NamedPath::constraint_problems(), [PAGE_OUT_OF_RANGE]);

    let mut headers = HeaderMap::new();
    headers.insert("x-page", HeaderValue::from_static("101"));
    assert!(matches!(
        NamedHeaders::decode(&headers),
        Err(HeaderRejection::Schema {
            problem: Some(PAGE_OUT_OF_RANGE),
            ..
        })
    ));
    assert_eq!(NamedHeaders::constraint_problems(), [PAGE_OUT_OF_RANGE]);

    #[cfg(feature = "cookie")]
    {
        use kynos::{error::rejection::CookieRejection, extract::params::cookie::CookieParams};

        let mut jar = HeaderMap::new();
        jar.insert("cookie", HeaderValue::from_static("page=101"));
        assert!(matches!(
            NamedCookies::decode(&jar),
            Err(CookieRejection::Schema {
                problem: Some(PAGE_OUT_OF_RANGE),
                ..
            })
        ));
        assert_eq!(NamedCookies::constraint_problems(), [PAGE_OUT_OF_RANGE]);
    }

    // A group naming none reports none.
    assert_eq!(
        <Bounded as QueryParams>::constraint_problems(),
        [] as [kynos::schema::constraints::ConstraintProblem; 0]
    );
}

/// The problem the groups below name for every field they hold.
const GROUP_INVALID: kynos::schema::constraints::ConstraintProblem =
    kynos::schema::constraints::ConstraintProblem::of_type(
        "https://errors.example.com/group-invalid",
    )
    .unprocessable();

#[derive(QueryParams)]
#[schema(constraint_problem = GROUP_INVALID)]
struct GroupedQuery {
    #[schema(maximum = 10)]
    limit: Option<u32>,
    #[schema(minimum = 1)]
    page: Option<PageNumber>,
}

#[derive(PathParams)]
#[schema(constraint_problem = GROUP_INVALID)]
struct GroupedPath {
    #[schema(maximum = 10)]
    id: u32,
}

#[derive(HeaderParams)]
#[schema(constraint_problem = GROUP_INVALID)]
struct GroupedHeaders {
    #[schema(maximum = 10)]
    #[header(rename = "X-Limit")]
    limit: Option<u32>,
}

#[cfg(feature = "cookie")]
#[derive(kynos::CookieParams)]
#[schema(constraint_problem = GROUP_INVALID)]
struct GroupedCookies {
    #[schema(maximum = 10)]
    limit: Option<u32>,
}

/// A group naming a problem answers every field's broken bound with it, a
/// plain `u32`'s and one whose type names its own alike, at the status it
/// asks for; each group reports it once.
#[test]
fn a_parameter_group_answers_with_the_problem_it_names() {
    use kynos::{
        error::rejection::{HeaderRejection, PathRejection, QueryRejection},
        extract::params::{
            header::{DecodeHeaders, HeaderParams},
            path::{DecodePath, PathParams},
            query::{DecodeQuery, QueryParams},
        },
        http::{HeaderMap, HeaderValue, StatusCode},
    };

    for query in ["limit=11", "page=0", "page=101"] {
        match GroupedQuery::decode(Some(query)) {
            Err(rejection @ QueryRejection::Schema { problem, .. }) => {
                assert_eq!(problem, Some(GROUP_INVALID), "{query}");
                assert_eq!(rejection.status(), StatusCode::UNPROCESSABLE_ENTITY);
            }
            Err(other) => panic!("{query}: refused for another reason: {other}"),
            Ok(_) => panic!("{query}: accepted"),
        }
    }
    assert_eq!(GroupedQuery::constraint_problems(), [GROUP_INVALID]);

    assert!(matches!(
        GroupedPath::decode(&[("id", "11")]),
        Err(PathRejection::Schema {
            problem: Some(GROUP_INVALID),
            ..
        })
    ));
    assert_eq!(GroupedPath::constraint_problems(), [GROUP_INVALID]);

    let mut headers = HeaderMap::new();
    headers.insert("x-limit", HeaderValue::from_static("11"));
    assert!(matches!(
        GroupedHeaders::decode(&headers),
        Err(HeaderRejection::Schema {
            problem: Some(GROUP_INVALID),
            ..
        })
    ));
    assert_eq!(GroupedHeaders::constraint_problems(), [GROUP_INVALID]);

    #[cfg(feature = "cookie")]
    {
        use kynos::{error::rejection::CookieRejection, extract::params::cookie::CookieParams};

        let mut jar = HeaderMap::new();
        jar.insert("cookie", HeaderValue::from_static("limit=11"));
        assert!(matches!(
            GroupedCookies::decode(&jar),
            Err(CookieRejection::Schema {
                problem: Some(GROUP_INVALID),
                ..
            })
        ));
        assert_eq!(GroupedCookies::constraint_problems(), [GROUP_INVALID]);
    }
}

// --- The derived cookie decoder reads only a cookie that is text -----------
//
// The second runtime property checked here, for the reason the query one is:
// no other target exercises this refusal, and the macro crate cannot run an
// expansion.

/// The first cookie of a declared name decides: one whose value is not ASCII is
/// refused, naming the cookie by its wire name, rather than reported missing or
/// stood in for by a later cookie of that name. An unreadable cookie that is not
/// declared hides only itself, even on the field that carries the declared one.
#[cfg(feature = "cookie")]
#[test]
fn a_cookie_value_that_is_not_ascii_is_refused_naming_its_cookie() {
    use kynos::{
        error::rejection::CookieRejection,
        extract::params::cookie::CookieParams,
        http::{HeaderMap, HeaderValue, header::COOKIE},
    };

    let jar = |fields: &[&[u8]]| {
        let mut headers = HeaderMap::new();
        for field in fields {
            headers.append(
                COOKIE,
                HeaderValue::from_bytes(field).expect("a legal field value"),
            );
        }
        headers
    };

    for fields in [
        &[b"session_id=s-\xff".as_slice()][..],
        &[b"session_id=s-\xff; session_id=s-42"],
        &[b"session_id=s-\xff", b"session_id=s-42"],
    ] {
        let shown: Vec<_> = fields
            .iter()
            .map(|field| field.escape_ascii().to_string())
            .collect();
        match Session::decode(&jar(fields)) {
            Err(CookieRejection::Invalid { name, detail }) => {
                assert_eq!(name, "session_id", "{shown:?}");
                assert_eq!(detail, "the cookie value is not ASCII", "{shown:?}");
            }
            Err(other) => panic!("{shown:?}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{shown:?}: accepted as {:?}", decoded.session),
        }
    }

    let decoded = Session::decode(&jar(&[b"other=\xff; session_id=s-42"]))
        .expect("an unreadable undeclared cookie is ignored");
    assert_eq!(decoded.session, "s-42");
}

/// A derived cookie is read as it was sent, percent-encoding and all, and
/// states no style unless asked: `style: cookie` is what says so, and it is
/// 3.2-only, so stating it unasked would raise the description of every
/// program whose graph enables `openapi32`.
#[cfg(feature = "cookie")]
#[test]
fn a_derived_cookie_is_read_raw_and_states_no_style_unasked() {
    use kynos::{
        extract::params::cookie::CookieParams,
        http::{HeaderMap, HeaderValue, header::COOKIE},
    };

    let mut headers = HeaderMap::new();
    headers.append(
        COOKIE,
        HeaderValue::from_static("session_id=Hello%2C%20world%21"),
    );
    let decoded = Session::decode(&headers).expect("a declared cookie is read");
    assert_eq!(decoded.session, "Hello%2C%20world%21");

    let mut registry = kynos::schema::registry::Registry::new();
    let described =
        serde_json::to_value(Session::parameters(&mut registry)).expect("parameters serialize");
    assert_eq!(
        described,
        serde_json::json!([{
            "name": "session_id",
            "in": "cookie",
            "required": true,
            "schema": emitted::<String>(),
        }])
    );
}

/// `#[cookie(style = "cookie")]` states the style that applies and removes no
/// encoding, on its own field alone. The `form` style an unstated one defaults
/// to would tell a client to percent-encode a value the handler then receives
/// still encoded.
#[cfg(all(feature = "cookie", feature = "openapi32"))]
#[test]
fn a_cookie_asking_for_its_style_states_it_alone() {
    use kynos::extract::params::cookie::CookieParams;

    #[derive(kynos::CookieParams)]
    #[allow(dead_code)]
    struct Visit {
        #[cookie(rename = "greeting", style = "cookie")]
        greeting: String,
        #[cookie(rename = "theme")]
        theme: String,
    }

    let mut registry = kynos::schema::registry::Registry::new();
    let described =
        serde_json::to_value(Visit::parameters(&mut registry)).expect("parameters serialize");
    assert_eq!(
        described,
        serde_json::json!([
            {
                "name": "greeting",
                "in": "cookie",
                "required": true,
                "schema": emitted::<String>(),
                "style": "cookie",
                "explode": true,
            },
            {
                "name": "theme",
                "in": "cookie",
                "required": true,
                "schema": emitted::<String>(),
            },
        ])
    );
}

// --- The derived header decoder reads only a header that is text -----------
//
// The third runtime property checked here, for the reason the query one is: no
// other target exercises these refusals, and the macro crate cannot run an
// expansion.

/// One required header and one optional, so each read is checked where its
/// absence means something different.
#[derive(HeaderParams)]
struct Traced {
    #[header(rename = "X-Request-Id")]
    request_id: String,
    #[header(rename = "X-Trace-Parent")]
    parent: Option<String>,
}

/// The headers `fields` names, each value taken as raw octets.
fn header_map(fields: &[(&str, &[u8])]) -> kynos::http::HeaderMap {
    use kynos::http::{HeaderMap, HeaderName, HeaderValue};

    let mut headers = HeaderMap::new();
    for (name, value) in fields {
        headers.append(
            HeaderName::from_bytes(name.as_bytes()).expect("a legal field name"),
            HeaderValue::from_bytes(value).expect("a legal field value"),
        );
    }
    headers
}

/// A required header nothing carried is refused under the name the group
/// declared, not the field's Rust name.
#[test]
fn the_derived_header_decoder_refuses_a_missing_required_header_naming_it() {
    use kynos::{error::rejection::HeaderRejection, extract::params::header::DecodeHeaders};

    for fields in [&[][..], &[("x-trace-parent", b"p-1".as_slice())]] {
        match Traced::decode(&header_map(fields)) {
            Err(HeaderRejection::Invalid { name, detail }) => {
                assert_eq!(name, "X-Request-Id", "{fields:?}");
                assert_eq!(detail, "the header is required", "{fields:?}");
            }
            Err(other) => panic!("{fields:?}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{fields:?}: accepted as {:?}", decoded.request_id),
        }
    }
}

/// A declared header whose value is not printable ASCII is refused, naming it,
/// whether the field is required or optional: an optional header that is
/// present and unreadable is not the absent one `None` means.
#[test]
fn the_derived_header_decoder_refuses_a_non_ascii_value_naming_it() {
    use kynos::{error::rejection::HeaderRejection, extract::params::header::DecodeHeaders};

    for (fields, header) in [
        (
            &[("x-request-id", b"r-\xff".as_slice())][..],
            "X-Request-Id",
        ),
        (
            &[("x-request-id", b"r-1"), ("x-trace-parent", b"p-\xe9")],
            "X-Trace-Parent",
        ),
    ] {
        match Traced::decode(&header_map(fields)) {
            Err(HeaderRejection::Invalid { name, detail }) => {
                assert_eq!(name, header, "{fields:?}");
                assert_eq!(detail, "the value is not printable ASCII", "{fields:?}");
            }
            Err(other) => panic!("{fields:?}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{fields:?}: accepted as {:?}", decoded.parent),
        }
    }
}

/// An optional header nothing carried is `None`, and the group still decodes.
#[test]
fn the_derived_header_decoder_reads_an_absent_optional_header_as_none() {
    use kynos::extract::params::header::DecodeHeaders;

    let decoded = Traced::decode(&header_map(&[("x-request-id", b"r-1")]))
        .expect("an absent optional header is not a refusal");
    assert_eq!(decoded.request_id, "r-1");
    assert_eq!(decoded.parent, None);

    let decoded = Traced::decode(&header_map(&[
        ("x-request-id", b"r-1"),
        ("x-trace-parent", b"p-1"),
    ]))
    .expect("both headers are readable");
    assert_eq!(decoded.parent.as_deref(), Some("p-1"));
}

// --- A fixed header value is sent, compared and described as one -----------
//
// The same recorded exception: a `()` field under `#[header(value = "...")]`,
// or a `value` naming a `&str` constant, is written as that value, read only
// where it is that value, and described with that value as its schema's
// `const`.

/// The constant `Hardened`'s optional header names, reached by a path.
mod policy {
    pub(crate) const NO_STORE: &str = "no-store, max-age=0";
}

/// A required fixed header written as a literal, an optional one named by a
/// constant whose value has inner whitespace and delimiters, and a field
/// carrying its own value beside them.
#[derive(Debug, HeaderParams)]
struct Hardened {
    /// The response is not to be read as any type but its `Content-Type`.
    #[header(rename = "X-Content-Type-Options", value = "nosniff")]
    nosniff: (),
    #[header(rename = "Cache-Control", value = policy::NO_STORE)]
    no_store: Option<()>,
    #[header(rename = "X-Request-Id")]
    request_id: String,
}

/// A present fixed header is read only where it is the declared value, octet
/// for octet; a required one nothing carried is refused, an optional one is
/// `None`.
#[test]
fn the_derived_header_decoder_compares_a_fixed_value() {
    use kynos::{error::rejection::HeaderRejection, extract::params::header::DecodeHeaders};

    let decoded = Hardened::decode(&header_map(&[
        ("x-content-type-options", b"nosniff"),
        ("x-request-id", b"r-1"),
    ]))
    .expect("the fixed value is the declared one");
    assert_eq!(decoded.no_store, None);

    let decoded = Hardened::decode(&header_map(&[
        ("x-content-type-options", b"nosniff"),
        ("cache-control", b"no-store, max-age=0"),
        ("x-request-id", b"r-1"),
    ]))
    .expect("both fixed values are the declared ones");
    assert_eq!(decoded.no_store, Some(()));

    for (fields, header, detail) in [
        (
            &[("x-request-id", b"r-1".as_slice())][..],
            "X-Content-Type-Options",
            "the header is required",
        ),
        (
            &[
                ("x-content-type-options", b"NoSniff"),
                ("x-request-id", b"r-1"),
            ],
            "X-Content-Type-Options",
            "the value must be `nosniff`",
        ),
        (
            &[
                ("x-content-type-options", b"nosniff"),
                ("cache-control", b"no-store"),
                ("x-request-id", b"r-1"),
            ],
            "Cache-Control",
            "the value must be `no-store, max-age=0`",
        ),
    ] {
        match Hardened::decode(&header_map(fields)) {
            Err(HeaderRejection::Invalid { name, detail: said }) => {
                assert_eq!(name, header, "{fields:?}");
                assert_eq!(said, detail, "{fields:?}");
            }
            Err(other) => panic!("{fields:?}: refused for another reason: {other}"),
            Ok(decoded) => panic!("{fields:?}: accepted as {decoded:?}"),
        }
    }
}

/// A fixed header is written as its value, and an absent optional one not at
/// all.
#[test]
fn the_derived_header_encoder_writes_a_fixed_value() {
    use kynos::extract::params::header::EncodeHeaders;

    let written = |hardened: &Hardened| {
        hardened
            .encode()
            .expect("every value is a field value")
            .into_iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    value.to_str().expect("text").to_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());

    assert_eq!(
        written(&Hardened {
            nosniff: (),
            no_store: Some(()),
            request_id: "r-1".to_owned(),
        }),
        [
            pair("x-content-type-options", "nosniff"),
            pair("cache-control", "no-store, max-age=0"),
            pair("x-request-id", "r-1"),
        ]
    );
    assert_eq!(
        written(&Hardened {
            nosniff: (),
            no_store: None,
            request_id: "r-1".to_owned(),
        }),
        [
            pair("x-content-type-options", "nosniff"),
            pair("x-request-id", "r-1"),
        ]
    );
}

/// A rendered value that is no field value is refused rather than dropped, so
/// a response never goes out without a header its description declares:
/// `WithHeaders` answers 500, as a body that failed to serialize does.
#[test]
fn a_derived_header_that_is_no_field_value_is_refused() {
    let response = kynos::response::headers::WithHeaders::new(
        (),
        Hardened {
            nosniff: (),
            no_store: None,
            request_id: "a\nb".to_owned(),
        },
    )
    .into_response();

    assert_eq!(response.status(), 500);
    assert_eq!(response.headers().get("x-request-id"), None);
    assert_eq!(response.headers().get("x-content-type-options"), None);
}

/// A fixed header's schema is a string whose `const` is its value, in either
/// direction, required as its field is and described by its doc comment.
#[test]
fn a_fixed_header_is_described_by_its_const() {
    let nosniff = serde_json::json!({"type": "string", "const": "nosniff"});
    let no_store = serde_json::json!({"type": "string", "const": "no-store, max-age=0"});
    let description = "The response is not to be read as any type but its `Content-Type`.";

    let mut registry = kynos::schema::registry::Registry::new();
    let request_id = resolved::<String>();
    assert_eq!(
        described(&Hardened::parameters(&mut registry)),
        serde_json::json!([
            {
                "name": "X-Content-Type-Options",
                "in": "header",
                "description": description,
                "required": true,
                "schema": nosniff,
            },
            {"name": "Cache-Control", "in": "header", "required": false, "schema": no_store},
            {"name": "X-Request-Id", "in": "header", "required": true, "schema": request_id},
        ])
    );
    assert_eq!(
        serde_json::to_value(Hardened::response_headers(&mut registry)).expect("headers serialize"),
        serde_json::json!({
            "X-Content-Type-Options": {
                "description": description,
                "required": true,
                "schema": nosniff,
            },
            "Cache-Control": {"required": false, "schema": no_store},
            "X-Request-Id": {"required": true, "schema": request_id},
        })
    );
}

// --- A variant serde reads under an alias is described under each name ------
//
// serde reads a variant under its own name or under any `alias` it carries,
// wherever that name travels: as a bare string, as an externally tagged key and
// as a tag value. So each shape names every one of them. None carries a doc
// comment, which would add prose to the shapes compared.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum AliasedLevel {
    #[serde(alias = "Low", alias = "low")]
    Low,
    High,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum AliasedDirective {
    #[serde(alias = "go")]
    Move {
        x: u64,
    },
    #[serde(alias = "stop")]
    Halt,
    Say(String),
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind")]
enum AliasedShape {
    #[serde(alias = "circle")]
    Circle { radius: f64 },
    #[serde(alias = "dot")]
    Point,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "t", content = "c")]
enum AliasedEvent {
    #[serde(alias = "made")]
    Created(u64),
    Gone,
}

/// The compact `enum` of an all-unit enum lists every name serde reads, the
/// alias literally rather than through `rename_all`, and one repeating the
/// variant's own name once.
///
/// Listing `low` and `high` alone refused the `"Low"` serde reads.
#[test]
fn a_unit_variants_alias_joins_the_compact_enumeration() {
    assert_eq!(
        emitted::<AliasedLevel>(),
        serde_json::json!({"type": "string", "enum": ["low", "Low", "high"]})
    );

    for document in [r#""low""#, r#""Low""#, r#""high""#] {
        assert!(
            serde_json::from_str::<AliasedLevel>(document).is_ok(),
            "{document}"
        );
    }
    assert!(
        serde_json::from_str::<AliasedLevel>(r#""High""#).is_err(),
        "serde must refuse the name the enumeration leaves out"
    );
}

// serde's derive matches the shared name twice, and the second arm is the
// unreachable pattern this module allows: serde reads it as `On` alone.
#[allow(unreachable_patterns)]
mod overlapping {
    use kynos::Schema;

    #[derive(Schema, serde::Serialize, serde::Deserialize)]
    pub(super) enum OverlappingLevel {
        On,
        #[serde(alias = "On", alias = "Idle")]
        Off,
    }

    #[derive(Schema, serde::Serialize, serde::Deserialize)]
    #[serde(tag = "kind")]
    pub(super) enum OverlappingSignal {
        Start,
        #[serde(alias = "Start", alias = "halt")]
        Stop,
    }

    #[derive(Schema, serde::Serialize, serde::Deserialize)]
    pub(super) enum OverlappingCommand {
        Push(u64),
        #[serde(alias = "Push", alias = "tug")]
        Pull(u64),
    }
}

use overlapping::{OverlappingCommand, OverlappingLevel, OverlappingSignal};

/// A variant's alias naming another variant is listed once in the compact
/// `enum`, which already holds it: `enum` items should be unique.
///
/// serde reads the shared name as the first variant, so the document still
/// validates exactly when serde reads it.
#[test]
fn an_alias_another_variant_already_names_is_listed_once() {
    assert_eq!(
        emitted::<OverlappingLevel>(),
        serde_json::json!({"type": "string", "enum": ["On", "Off", "Idle"]})
    );

    assert!(matches!(
        serde_json::from_str::<OverlappingLevel>(r#""On""#),
        Ok(OverlappingLevel::On)
    ));
    assert!(matches!(
        serde_json::from_str::<OverlappingLevel>(r#""Idle""#),
        Ok(OverlappingLevel::Off)
    ));
}

/// A tag value an earlier variant already claims is named in that variant's
/// branch alone, since serde reads it as the first variant claiming it.
///
/// Naming `Start` in both branches made `{"kind":"Start"}` match two, which
/// `oneOf` refuses, though serde reads it as `Start`.
#[test]
fn a_tag_value_an_earlier_variant_claims_is_named_in_its_branch_alone() {
    assert_eq!(
        emitted::<OverlappingSignal>(),
        serde_json::json!({
            "oneOf": [
                {
                    "type": "object",
                    "properties": {"kind": {"type": "string", "const": "Start"}},
                    "required": ["kind"],
                },
                {
                    "type": "object",
                    "properties": {"kind": {"type": "string", "enum": ["Stop", "halt"]}},
                    "required": ["kind"],
                },
            ],
            "discriminator": {"propertyName": "kind"},
        })
    );

    assert!(matches!(
        serde_json::from_str::<OverlappingSignal>(r#"{"kind":"Start"}"#),
        Ok(OverlappingSignal::Start)
    ));
    assert!(matches!(
        serde_json::from_str::<OverlappingSignal>(r#"{"kind":"halt"}"#),
        Ok(OverlappingSignal::Stop)
    ));
}

/// A variant key an earlier variant already claims keys that variant's branch
/// alone, for the same reason.
///
/// Keying `Pull`'s branch by `Push` too made `{"Push":1}` match two branches.
#[test]
fn a_variant_key_an_earlier_variant_claims_keys_its_branch_alone() {
    let payload = emitted::<u64>();
    assert_eq!(
        emitted::<OverlappingCommand>(),
        serde_json::json!({"oneOf": [
            {
                "type": "object",
                "properties": {"Push": payload},
                "required": ["Push"],
                "additionalProperties": false,
            },
            {
                "type": "object",
                "properties": {"Pull": payload, "tug": payload},
                "allOf": [{"oneOf": [{"required": ["Pull"]}, {"required": ["tug"]}]}],
                "unevaluatedProperties": false,
            },
        ]})
    );

    assert!(matches!(
        serde_json::from_str::<OverlappingCommand>(r#"{"Push":1}"#),
        Ok(OverlappingCommand::Push(1))
    ));
    assert!(matches!(
        serde_json::from_str::<OverlappingCommand>(r#"{"tug":1}"#),
        Ok(OverlappingCommand::Pull(1))
    ));
}

/// An externally tagged unit branch is an `enum` of its names, and an object
/// branch a property under each name, present under exactly one of them and
/// closed to every other key.
///
/// Naming `Move` and `Halt` alone refused the `{"go":{"x":1}}` and `"stop"`
/// serde reads.
#[test]
fn an_externally_tagged_variant_is_keyed_by_any_of_its_names() {
    let payload = serde_json::json!({
        "type": "object",
        "properties": {"x": emitted::<u64>()},
        "required": ["x"],
    });
    assert_eq!(
        emitted::<AliasedDirective>(),
        serde_json::json!({"oneOf": [
            {
                "type": "object",
                "properties": {"Move": payload, "go": payload},
                "allOf": [{"oneOf": [{"required": ["Move"]}, {"required": ["go"]}]}],
                "unevaluatedProperties": false,
            },
            {"type": "string", "enum": ["Halt", "stop"]},
            {
                "type": "object",
                "properties": {"Say": emitted::<String>()},
                "required": ["Say"],
                "additionalProperties": false,
            },
        ]})
    );

    for document in [
        r#"{"Move":{"x":1}}"#,
        r#"{"go":{"x":1}}"#,
        r#""Halt""#,
        r#""stop""#,
    ] {
        assert!(
            serde_json::from_str::<AliasedDirective>(document).is_ok(),
            "{document}"
        );
    }
    for document in [
        r#"{"Move":{"x":1},"go":{"x":1}}"#,
        r#"{"go":{"x":1},"z":3}"#,
    ] {
        assert!(
            serde_json::from_str::<AliasedDirective>(document).is_err(),
            "serde must refuse what the `oneOf` or `unevaluatedProperties` refuses: {document}"
        );
    }
}

/// An internally tagged branch's tag is an `enum` of its names, and the
/// `discriminator` names the property alone: its branches are inline, which
/// no mapping can point at, so each tag value, alias or not, is told apart by
/// the `enum` in its branch.
///
/// A `const` of `Circle` refused the `{"kind":"circle","radius":1.0}` serde
/// reads.
#[test]
fn an_internally_tagged_variant_is_tagged_by_any_of_its_names() {
    assert_eq!(
        emitted::<AliasedShape>(),
        serde_json::json!({
            "oneOf": [
                {
                    "type": "object",
                    "properties": {
                        "kind": {"type": "string", "enum": ["Circle", "circle"]},
                        "radius": emitted::<f64>(),
                    },
                    "required": ["kind", "radius"],
                },
                {
                    "type": "object",
                    "properties": {"kind": {"type": "string", "enum": ["Point", "dot"]}},
                    "required": ["kind"],
                },
            ],
            "discriminator": {"propertyName": "kind"},
        })
    );

    for document in [
        r#"{"kind":"Circle","radius":1.0}"#,
        r#"{"kind":"circle","radius":1.0}"#,
        r#"{"kind":"dot"}"#,
    ] {
        assert!(
            serde_json::from_str::<AliasedShape>(document).is_ok(),
            "{document}"
        );
    }
    assert!(
        serde_json::from_str::<AliasedShape>(r#"{"kind":"point"}"#).is_err(),
        "serde must refuse the tag value no branch names"
    );
}

/// An adjacently tagged branch's tag is an `enum` of its names, beside the
/// content as before.
#[test]
fn an_adjacently_tagged_variant_is_tagged_by_any_of_its_names() {
    assert_eq!(
        emitted::<AliasedEvent>(),
        serde_json::json!({
            "oneOf": [
                {
                    "type": "object",
                    "properties": {
                        "t": {"type": "string", "enum": ["Created", "made"]},
                        "c": emitted::<u64>(),
                    },
                    "required": ["t", "c"],
                },
                {
                    "type": "object",
                    "properties": {"t": {"type": "string", "const": "Gone"}},
                    "required": ["t"],
                },
            ],
            "discriminator": {"propertyName": "t"},
        })
    );

    for document in [
        r#"{"t":"Created","c":1}"#,
        r#"{"t":"made","c":1}"#,
        r#"{"t":"Gone"}"#,
    ] {
        assert!(
            serde_json::from_str::<AliasedEvent>(document).is_ok(),
            "{document}"
        );
    }
    for document in [r#"{"t":"created","c":1}"#, r#"{"t":"made"}"#] {
        assert!(
            serde_json::from_str::<AliasedEvent>(document).is_err(),
            "serde must refuse what the tag's `enum` or the `required` content refuses: {document}"
        );
    }
}

// --- A transparent struct is the one field serde writes ---------------------
//
// serde writes a `#[serde(transparent)]` struct as its one field's value, so the
// description is that field's schema rather than an object of the fields the
// declaration names. These pin the emitted shape; `docs/schema.md` states the
// rule.

// No doc comment, which would add prose the map's own schema does not carry.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct Labels {
    inner: std::collections::BTreeMap<String, String>,
}

/// A name a person reads.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct DisplayName {
    /// The name as it was typed, which the struct's own prose replaces.
    #[schema(min_length = 1, max_length = 10)]
    value: String,
}

// No doc comment, for the reason `Labels` gives.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct Handle(u64, #[serde(skip)] u64);

/// A transparent struct is described by the value serde writes.
///
/// `Labels` writes `{"k":"v"}`, which an object requiring `inner` refuses. It
/// keeps its own component name, as a newtype does, so a reference to it names
/// the type that was declared.
#[test]
fn a_transparent_struct_is_described_by_its_one_field() {
    assert_eq!(
        emitted::<Labels>(),
        emitted::<std::collections::BTreeMap<String, String>>()
    );
    assert_eq!(
        <Labels as SchemaTrait>::name().map(|name| name.as_str().to_owned()),
        Some("Labels".to_owned())
    );

    let written = serde_json::to_value(Labels {
        inner: [("k".to_owned(), "v".to_owned())].into(),
    })
    .expect("a map serializes");
    assert_eq!(written, serde_json::json!({"k": "v"}));
    assert!(
        serde_json::from_value::<Labels>(written).is_ok(),
        "the value the schema describes must read back"
    );
}

/// A transparent field's constraints reach the schema, under the struct's prose.
#[test]
fn a_transparent_field_keeps_what_it_said_about_its_value() {
    assert_eq!(
        emitted::<DisplayName>(),
        serde_json::json!({
            "type": "string",
            "minLength": 1,
            "maxLength": 10,
            "description": "A name a person reads."
        })
    );

    let written = serde_json::to_value(DisplayName {
        value: "Ada".to_owned(),
    })
    .expect("a string serializes");
    assert_eq!(written, serde_json::json!("Ada"));
    assert!(
        serde_json::from_value::<DisplayName>(written).is_ok(),
        "the value the schema describes must read back"
    );
}

/// A transparent tuple struct is its one described member, not an array of all.
#[test]
fn a_transparent_tuple_struct_is_described_by_its_one_described_member() {
    assert_eq!(emitted::<Handle>(), emitted::<u64>());
    assert_eq!(
        serde_json::to_value(Handle(1, 2)).expect("an integer serializes"),
        serde_json::json!(1)
    );
    assert!(
        serde_json::from_value::<Handle>(serde_json::json!(1)).is_ok(),
        "the value the schema describes must read back"
    );
}

// No doc comment, so the field's prose is the only prose there is.
#[derive(Schema, serde::Serialize)]
#[serde(transparent)]
struct Nickname {
    /// What a person goes by.
    #[deprecated(since = "1.0.0")]
    value: String,
}

/// With no prose of its own, a transparent struct publishes its field's prose
/// and its field's deprecation.
#[test]
fn a_transparent_field_publishes_its_prose_and_deprecation() {
    assert_eq!(
        emitted::<Nickname>(),
        serde_json::json!({
            "type": "string",
            "description": "What a person goes by.",
            "deprecated": true
        })
    );
}

// No doc comment, for the reason `Labels` gives.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct Code(#[schema(min_length = 1)] String);

/// A transparent tuple struct carries its member's constraints, as its
/// named-field twin does.
#[test]
fn a_transparent_tuple_member_keeps_its_constraints() {
    assert_eq!(
        emitted::<Code>(),
        serde_json::json!({"type": "string", "minLength": 1})
    );
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct Wrapped<T> {
    value: T,
}

/// An instantiation whose arguments all have component names is registered
/// under the name they mangle to and referred to by it, one per
/// instantiation; one whose argument has none is inlined.
#[test]
fn a_generic_instantiation_is_named_from_its_arguments() {
    fn name_of<T: SchemaTrait>() -> Option<String> {
        T::name().map(|name| name.to_string())
    }

    assert_eq!(name_of::<Page<User>>().as_deref(), Some("Page_User"));
    assert_eq!(
        name_of::<Page<Page<User>>>().as_deref(),
        Some("Page_Page_User")
    );
    assert_eq!(name_of::<Page<u32>>(), None);
    assert_eq!(name_of::<Page<Vec<User>>>(), None);

    let mut registry = kynos::schema::registry::Registry::new();
    let users = registry.resolve::<Page<User>>();
    let shapes = registry.resolve::<Page<Shape>>();
    let counts = registry.resolve::<Page<u32>>();
    assert_eq!(users, kynos::openapi::Schema::component("Page_User"));
    assert_eq!(shapes, kynos::openapi::Schema::component("Page_Shape"));
    assert!(
        counts
            .as_object()
            .is_some_and(|page| page.properties.contains_key("items")),
        "`Page<u32>` is inlined"
    );

    let components = registry.into_components();
    let mut names: Vec<&str> = components.schemas.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["Page_Shape", "Page_User", "Shape", "User"]);
}

// No doc comments, which would become the components' descriptions.
#[derive(Schema)]
struct Chunk<T, const N: usize> {
    items: [T; N],
}

#[derive(Schema)]
struct Fixed<const N: usize> {
    bytes: [u8; N],
}

/// A const argument names itself by its value, so instantiations differing
/// only in it, whose arrays differ in length, are two components rather than
/// one name claimed by two schemas.
#[test]
fn a_const_argument_names_its_instantiation_by_its_value() {
    fn name_of<T: SchemaTrait>() -> Option<String> {
        T::name().map(|name| name.to_string())
    }

    assert_eq!(name_of::<Chunk<User, 2>>().as_deref(), Some("Chunk_User_2"));
    assert_eq!(name_of::<Chunk<u8, 2>>(), None);
    assert_eq!(name_of::<Fixed<16>>().as_deref(), Some("Fixed_16"));

    let mut registry = kynos::schema::registry::Registry::new();
    registry.resolve::<Chunk<User, 2>>();
    registry.resolve::<Chunk<User, 3>>();
    registry.resolve::<Fixed<16>>();
    registry.resolve::<Fixed<32>>();
    let components = registry.into_components();
    let bounds = |name: &str| {
        let items = &serde_json::to_value(&components.schemas[name])
            .expect("a component serializes")["properties"]
            .as_object()
            .expect("an object component")
            .values()
            .next()
            .expect("one property")
            .clone();
        (items["minItems"].clone(), items["maxItems"].clone())
    };
    assert_eq!(bounds("Chunk_User_2"), (2.into(), 2.into()));
    assert_eq!(bounds("Chunk_User_3"), (3.into(), 3.into()));
    assert_eq!(bounds("Fixed_16"), (16.into(), 16.into()));
    assert_eq!(bounds("Fixed_32"), (32.into(), 32.into()));
}

// Named instantiations reaching each other, refused by nothing.
#[derive(Schema)]
struct Ping<T> {
    value: T,
    pong: Option<Box<Pong<T>>>,
}

#[derive(Schema)]
struct Pong<T> {
    ping: Option<Box<Ping<T>>>,
}

/// Generic types reaching each other through named instantiations are
/// `$ref`s to each other's components, so the description ends.
#[test]
fn named_instantiations_reaching_each_other_refer_to_each_other() {
    let mut registry = kynos::schema::registry::Registry::new();
    assert_eq!(
        registry.resolve::<Ping<User>>(),
        kynos::openapi::Schema::component("Ping_User")
    );
    let components = registry.into_components();
    let mut names: Vec<&str> = components.schemas.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["Ping_User", "Pong_User", "User"]);
}

/// A generic transparent struct whose argument has no component name claims
/// none either.
#[test]
fn a_generic_transparent_struct_claims_no_component_name() {
    assert!(
        <Wrapped<u64> as SchemaTrait>::name().is_none(),
        "a generic transparent struct claimed a component name"
    );
}

// No doc comment, for the reason `Labels` gives. serde writes this through both
// fields, so it refuses `Serialize` here, and reads it through `value` alone.
#[derive(Schema, serde::Deserialize)]
#[serde(transparent)]
struct Reading {
    value: u64,
    #[serde(default)]
    extra: String,
}

/// A transparent struct serde derives in one direction only is described by
/// the one field that direction picks.
#[test]
fn a_transparent_struct_read_through_one_field_is_described_by_it() {
    assert_eq!(emitted::<Reading>(), emitted::<u64>());

    let read = serde_json::from_value::<Reading>(serde_json::json!(5))
        .expect("the value the schema describes must read");
    assert_eq!(read.value, 5);
}

// serde writes this through member 0 alone and reads it through no single
// member, so it derives only `Serialize`, and never calls the function member 1
// names.
#[derive(Schema, serde::Serialize)]
#[serde(transparent)]
struct Ticket(
    u64,
    #[serde(skip_serializing, deserialize_with = "unread")] u64,
    #[serde(skip_serializing)] u64,
);

/// An override on a member a one-direction transparent struct is never read
/// through leaves it described by the member it is written through.
#[test]
fn a_transparent_struct_written_through_one_field_ignores_an_unread_override() {
    assert_eq!(emitted::<Ticket>(), emitted::<u64>());
    assert_eq!(
        serde_json::to_value(Ticket(5, 6, 7)).expect("a transparent struct serializes"),
        serde_json::json!(5)
    );
}

// --- A tagged struct names the tag serde writes -----------------------------
//
// serde writes a named struct's `#[serde(tag = "...")]` before its fields, as
// its serde name, and ignores the key when it reads the struct back. These pin
// the emitted shape against what serde writes and reads; `docs/schema.md`
// states the rule. None carries a doc comment, which would add prose to the
// shapes compared.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type")]
struct Stamp {
    a: u8,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename = "stamp.v1", rename_all = "camelCase")]
struct RenamedStamp {
    at_ms: u64,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename(serialize = "w", deserialize = "r"))]
struct SplitStamp {
    a: u8,
}

#[allow(non_camel_case_types)]
#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind")]
struct r#match {
    a: u8,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(transparent, tag = "t")]
struct WrappedStamp {
    inner: u64,
}

/// A tagged struct's tag is a required property whose `const` is the name
/// serde writes.
///
/// serde always writes the tag, so it is required, and never reads it, so a
/// document without it reads back too: the schema is deliberately narrower
/// than what serde reads, and every document serde writes still validates.
#[test]
fn a_tagged_struct_names_its_tag_as_a_required_const() {
    assert_eq!(
        emitted::<Stamp>(),
        serde_json::json!({
            "type": "object",
            "properties": {
                "type": {"type": "string", "const": "Stamp"},
                "a": emitted::<u8>(),
            },
            "required": ["type", "a"],
        })
    );

    let written = serde_json::to_value(Stamp { a: 2 }).expect("a tagged struct serializes");
    assert_eq!(written, serde_json::json!({"type": "Stamp", "a": 2}));
    assert!(
        serde_json::from_value::<Stamp>(written).is_ok(),
        "the document serde writes must read back"
    );
    assert!(
        serde_json::from_value::<Stamp>(serde_json::json!({"a": 2})).is_ok(),
        "serde reads the struct without its tag, which the schema refuses by design"
    );
}

/// The tag's value is the struct's serde name: its container `rename`, the
/// serialize side where the rename is split, and never `rename_all`, which
/// reaches only the fields; with no rename, its identifier as serde spells
/// it, without a raw identifier's `r#`.
#[test]
fn a_tagged_structs_tag_is_the_name_serde_writes() {
    assert_eq!(
        emitted::<RenamedStamp>(),
        serde_json::json!({
            "type": "object",
            "properties": {
                "kind": {"type": "string", "const": "stamp.v1"},
                "atMs": emitted::<u64>(),
            },
            "required": ["kind", "atMs"],
        })
    );
    assert_eq!(
        serde_json::to_value(RenamedStamp { at_ms: 1 }).expect("a tagged struct serializes"),
        serde_json::json!({"kind": "stamp.v1", "atMs": 1})
    );

    let written = serde_json::to_value(SplitStamp { a: 2 }).expect("a tagged struct serializes");
    assert_eq!(
        emitted::<SplitStamp>()["properties"]["kind"],
        serde_json::json!({"type": "string", "const": written["kind"]})
    );
    assert_eq!(written["kind"], serde_json::json!("w"));

    let written = serde_json::to_value(r#match { a: 2 }).expect("a tagged struct serializes");
    assert_eq!(
        emitted::<r#match>()["properties"]["kind"],
        serde_json::json!({"type": "string", "const": written["kind"]})
    );
    assert_eq!(written["kind"], serde_json::json!("match"));
}

/// serde writes a transparent struct as its one field's value and no tag, so
/// the tag is in no schema.
#[test]
fn a_transparent_structs_tag_is_in_no_schema() {
    assert_eq!(emitted::<WrappedStamp>(), emitted::<u64>());
    assert_eq!(
        serde_json::to_value(WrappedStamp { inner: 5 }).expect("a transparent struct serializes"),
        serde_json::json!(5)
    );
}

// --- A tuple is the positions serde writes and reads ------------------------
//
// serde leaves a member it skips both ways out of the array in both directions,
// and writes a newtype variant whose member it skips as a unit variant. These
// pin the emitted shape against what serde writes and reads; `docs/schema.md`
// states the rule. None carries a doc comment, for the reason `Labels` gives.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Late(#[serde(skip)] u64, String);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Pair(u64, String);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Tally(u64, #[serde(default, skip_serializing_if = "is_zero")] u64);

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes the field by reference
fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Blank(#[serde(skip)] u64, #[serde(skip)] String);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Count(#[serde(skip_serializing)] u64);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum External {
    Shown(u64),
    Hidden(#[serde(skip)] u64),
}

// An `Option` member, because serde reads an adjacently tagged variant's missing
// content only as an absent `Option`; any other member type is refused.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "t", content = "c")]
enum Adjacent {
    Shown(u64),
    Hidden(#[serde(skip)] Option<u64>),
}

#[derive(Default, Schema, serde::Serialize, serde::Deserialize)]
struct Payload {
    x: u64,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "t")]
enum Internal {
    Shown(Payload),
    Hidden(#[serde(skip)] Payload),
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Units {
    A,
    B(#[serde(skip)] u64),
}

/// A tag-only object: what a tagged unit variant is on the wire.
fn tag_only(tag: &str, name: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {tag: {"type": "string", "const": name}},
        "required": [tag],
    })
}

/// A member skipped both ways is no position, so the later ones keep theirs.
///
/// `Late` writes `["s"]`, which an array whose first position is an integer
/// refuses.
#[test]
fn a_tuple_is_the_members_serde_writes_and_reads() {
    assert_eq!(
        emitted::<Late>(),
        serde_json::json!({
            "type": "array",
            "prefixItems": [emitted::<String>()],
            "items": false,
            "minItems": 1,
        })
    );

    let written = serde_json::to_value(Late(7, "s".to_owned())).expect("a tuple serializes");
    assert_eq!(written, serde_json::json!(["s"]));
    assert!(
        serde_json::from_value::<Late>(written).is_ok(),
        "the array the schema describes must read back"
    );
}

/// `minItems` refuses the shorter array serde refuses, which `prefixItems`
/// alone admits.
#[test]
fn a_tuple_admits_no_fewer_members_than_serde_reads() {
    assert_eq!(
        emitted::<Pair>(),
        serde_json::json!({
            "type": "array",
            "prefixItems": [emitted::<u64>(), emitted::<String>()],
            "items": false,
            "minItems": 2,
        })
    );
    assert!(
        serde_json::from_str::<Pair>("[1]").is_err(),
        "serde must refuse the array `minItems` refuses"
    );
    assert!(serde_json::from_str::<Pair>(r#"[1,"s"]"#).is_ok());
}

/// A last member serde may leave out, and fills from `Default` when the array
/// ends before it, lowers the bound by one.
#[test]
fn a_trailing_member_serde_may_leave_out_lowers_min_items() {
    assert_eq!(
        emitted::<Tally>(),
        serde_json::json!({
            "type": "array",
            "prefixItems": [emitted::<u64>(), emitted::<u64>()],
            "items": false,
            "minItems": 1,
        })
    );

    let written = serde_json::to_value(Tally(1, 0)).expect("a tuple serializes");
    assert_eq!(written, serde_json::json!([1]));
    assert!(
        serde_json::from_value::<Tally>(written).is_ok(),
        "the shorter array serde writes must read back"
    );
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Filled(u64, #[serde(default)] u64, #[serde(default)] u64);

// serde refuses a default before a required member on a tuple struct, but not
// on a tuple variant.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Gauge {
    Read(#[serde(default)] u64, u64, #[serde(default)] u64),
}

/// serde fills each member carrying `#[serde(default)]` when the array ends
/// before it, so the bound counts up to the last member with no default: a
/// default before that one fills nothing, since the array cannot end there.
#[test]
fn a_trailing_run_of_defaulted_members_lowers_min_items_to_the_last_required_one() {
    assert_eq!(
        emitted::<Filled>(),
        serde_json::json!({
            "type": "array",
            "prefixItems": [emitted::<u64>(), emitted::<u64>(), emitted::<u64>()],
            "items": false,
            "minItems": 1,
        })
    );
    assert!(
        serde_json::from_str::<Filled>("[1]").is_ok(),
        "serde fills the trailing defaulted members"
    );
    assert!(serde_json::from_str::<Filled>("[]").is_err());

    assert_eq!(
        emitted::<Gauge>()["oneOf"][0]["properties"]["Read"],
        serde_json::json!({
            "type": "array",
            "prefixItems": [emitted::<u64>(), emitted::<u64>(), emitted::<u64>()],
            "items": false,
            "minItems": 2,
        })
    );
    assert!(
        serde_json::from_str::<Gauge>(r#"{"Read":[1,2]}"#).is_ok(),
        "serde fills the trailing defaulted member"
    );
    assert!(
        serde_json::from_str::<Gauge>(r#"{"Read":[1]}"#).is_err(),
        "a default before a required member fills nothing"
    );
}

/// With every member skipped, the tuple is the empty array, and there is no
/// `prefixItems`, which may not be empty.
#[test]
fn a_tuple_whose_every_member_is_skipped_is_the_empty_array() {
    assert_eq!(
        emitted::<Blank>(),
        serde_json::json!({"type": "array", "items": false})
    );

    let written =
        serde_json::to_value(Blank(7, "s".to_owned())).expect("an empty tuple serializes");
    assert_eq!(written, serde_json::json!([]));
    assert!(serde_json::from_value::<Blank>(written).is_ok());
}

/// serde ignores skip attributes on a newtype struct, so its member stands.
#[test]
fn a_newtype_struct_is_its_member_whatever_serde_skips() {
    assert_eq!(emitted::<Count>(), emitted::<u64>());

    let written = serde_json::to_value(Count(5)).expect("a newtype serializes");
    assert_eq!(written, serde_json::json!(5));
    assert!(serde_json::from_value::<Count>(written).is_ok());
}

/// A newtype variant whose member serde skips is the unit variant serde writes,
/// under every tagging.
#[test]
fn a_newtype_variant_whose_member_is_skipped_is_a_unit_variant() {
    let hidden = serde_json::json!({"type": "string", "const": "Hidden"});
    assert_eq!(emitted::<External>()["oneOf"][1], hidden);
    let written = serde_json::to_value(External::Hidden(7)).expect("a variant serializes");
    assert_eq!(written, serde_json::json!("Hidden"));
    assert!(serde_json::from_value::<External>(written).is_ok());

    assert_eq!(
        emitted::<Adjacent>()["oneOf"][1],
        tag_only("t", "Hidden"),
        "the branch carries no content property"
    );
    let written = serde_json::to_value(Adjacent::Hidden(Some(7))).expect("a variant serializes");
    assert_eq!(written, serde_json::json!({"t": "Hidden"}));
    assert!(
        serde_json::from_value::<Adjacent>(written).is_ok(),
        "the tag-only branch must read back"
    );

    assert_eq!(
        emitted::<Internal>()["oneOf"][1],
        tag_only("t", "Hidden"),
        "the branch composes no payload"
    );
    let written =
        serde_json::to_value(Internal::Hidden(Payload::default())).expect("a variant serializes");
    assert_eq!(written, serde_json::json!({"t": "Hidden"}));
    assert!(serde_json::from_value::<Internal>(written).is_ok());
}

/// A skipped newtype variant is a name like any unit variant, so an enum of
/// names keeps the compact shape.
#[test]
fn an_enum_of_names_counts_a_skipped_newtype_variant_as_a_name() {
    assert_eq!(
        emitted::<Units>(),
        serde_json::json!({"type": "string", "enum": ["A", "B"]})
    );
    assert_eq!(
        serde_json::to_value(Units::B(7)).expect("a variant serializes"),
        serde_json::json!("B")
    );
}

#[derive(Default, Schema, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Settled(u64, #[serde(skip_serializing_if = "is_zero")] u64);

/// A container `#[serde(default)]` fills every trailing element serde finds
/// missing, so a tuple under it admits any shorter array, down to the empty one.
#[test]
fn a_tuple_under_a_container_default_carries_no_min_items() {
    assert_eq!(
        emitted::<Settled>(),
        serde_json::json!({
            "type": "array",
            "prefixItems": [emitted::<u64>(), emitted::<u64>()],
            "items": false,
        })
    );

    let written = serde_json::to_value(Settled(1, 0)).expect("a tuple serializes");
    assert_eq!(written, serde_json::json!([1]));
    assert!(serde_json::from_value::<Settled>(written).is_ok());
    assert!(
        serde_json::from_str::<Settled>("[]").is_ok(),
        "serde fills the empty array from the container's default"
    );
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct Pick(u64, #[serde(default, skip_serializing)] u64);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Meter {
    Tally(u64, #[serde(default, skip_serializing_if = "is_zero")] u64),
}

/// A transparent tuple is its picked member, whatever its other member skips
/// one way: the one-way skip refusal is not reached, and nothing else is
/// described.
#[test]
fn a_transparent_tuple_ignores_a_one_way_skip_on_its_unpicked_member() {
    assert_eq!(emitted::<Pick>(), emitted::<u64>());

    let written = serde_json::to_value(Pick(1, 2)).expect("a transparent tuple serializes");
    assert_eq!(written, serde_json::json!(1));
    assert!(serde_json::from_value::<Pick>(written).is_ok());
}

/// A tuple variant's trailing member serde may leave out lowers its bound, as a
/// tuple struct's does.
#[test]
fn a_tuple_variant_lowers_min_items_for_a_trailing_member_serde_may_leave_out() {
    assert_eq!(
        emitted::<Meter>()["oneOf"][0]["properties"]["Tally"],
        serde_json::json!({
            "type": "array",
            "prefixItems": [emitted::<u64>(), emitted::<u64>()],
            "items": false,
            "minItems": 1,
        })
    );

    let written = serde_json::to_value(Meter::Tally(1, 0)).expect("a variant serializes");
    assert_eq!(written, serde_json::json!({"Tally": [1]}));
    assert!(
        serde_json::from_value::<Meter>(written).is_ok(),
        "the shorter array serde writes must read back"
    );
}

// `Duration` has no schema and `String` is not `Flatten`, so both were compile
// errors while the derive still described the member serde skips.
#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Elapsed(u64, #[serde(skip)] std::time::Duration);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "t")]
enum Remark {
    Shown(Payload),
    Hidden(#[serde(skip)] String),
}

/// A member serde never writes or reads asks nothing of its type.
#[test]
fn a_skipped_member_needs_no_schema_of_its_own() {
    implements_schema::<Elapsed>();
    implements_schema::<Remark>();
}

// --- An unnamed member keeps what it declares -------------------------------
//
// A newtype, tuple or variant member is described under its own constraints,
// prose and `#[deprecated]`, as a named field is. These pin the emitted shape;
// `docs/schema.md` states the rule. None but `Motto` carries a doc comment, for
// the reason `Labels` gives.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Slug(#[schema(min_length = 1, max_length = 10)] String);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Label(String);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Alias(#[schema(max_length = 8)] Label);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct Grid(
    #[serde(skip)]
    #[schema(minimum = 5)]
    u64,
    #[schema(minimum = 1)] u64,
    #[schema(max_length = 2)] String,
);

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Measure {
    Range(#[schema(minimum = 1)] u64, u64),
    Title(#[schema(min_length = 1)] String),
}

#[derive(Schema, serde::Serialize)]
struct Motto(
    /// What the team says.
    #[deprecated(since = "1.0.0")]
    String,
);

/// A newtype's constraints reach its schema, beside the `$ref` when its member
/// names a component.
#[test]
fn a_newtype_member_keeps_its_constraints() {
    assert_eq!(
        emitted::<Slug>(),
        serde_json::json!({
            "type": "string",
            "minLength": 1,
            "maxLength": 10,
        })
    );
    let written = serde_json::to_value(Slug("ada".to_owned())).expect("a newtype serializes");
    assert_eq!(written, serde_json::json!("ada"));
    assert!(serde_json::from_value::<Slug>(written).is_ok());

    assert_eq!(
        emitted::<Alias>(),
        serde_json::json!({"$ref": "#/components/schemas/Label", "maxLength": 8})
    );
}

/// Each position carries its own member's constraints, and a member serde skips
/// both ways carries none anywhere.
#[test]
fn a_tuple_member_keeps_its_constraints_at_its_position() {
    assert_eq!(
        emitted::<Grid>(),
        serde_json::json!({
            "type": "array",
            "prefixItems": [
                {"type": "integer", "format": "uint64", "minimum": 1.0},
                {"type": "string", "maxLength": 2},
            ],
            "items": false,
            "minItems": 2,
        })
    );

    let written = serde_json::to_value(Grid(9, 1, "ab".to_owned())).expect("a tuple serializes");
    assert_eq!(written, serde_json::json!([1, "ab"]));
    assert!(serde_json::from_value::<Grid>(written).is_ok());
}

/// A tuple variant's members and a newtype variant's payload keep their
/// constraints inside the branch.
#[test]
fn a_variant_member_keeps_its_constraints() {
    assert_eq!(
        emitted::<Measure>(),
        serde_json::json!({"oneOf": [
            {
                "type": "object",
                "properties": {"Range": {
                    "type": "array",
                    "prefixItems": [
                        {"type": "integer", "format": "uint64", "minimum": 1.0},
                        emitted::<u64>(),
                    ],
                    "items": false,
                    "minItems": 2,
                }},
                "required": ["Range"],
                "additionalProperties": false,
            },
            {
                "type": "object",
                "properties": {"Title": {"type": "string", "minLength": 1}},
                "required": ["Title"],
                "additionalProperties": false,
            },
        ]})
    );
}

/// A newtype publishes its member's prose and deprecation, as a named field's
/// property does.
#[test]
fn a_newtype_member_publishes_its_prose_and_deprecation() {
    assert_eq!(
        emitted::<Motto>(),
        serde_json::json!({
            "type": "string",
            "description": "What the team says.",
            "deprecated": true
        })
    );
}

/// A stable problem code.
#[derive(Schema, serde::Serialize)]
struct ProblemCode(&'static str);

/// A newtype over a static string is a string, described by its own doc
/// comment.
#[test]
fn a_static_str_newtype_is_a_described_string() {
    assert_eq!(
        emitted::<ProblemCode>(),
        serde_json::json!({"type": "string", "description": "A stable problem code."})
    );
}

// No doc comment, for the reason `Labels` gives.
#[derive(Schema, serde::Serialize)]
struct Borrowed<'a> {
    name: &'a str,
    label: std::borrow::Cow<'a, str>,
    owner: &'a User,
}

/// A borrow and a `Cow` are what they hold, under its own component name.
#[test]
fn a_borrowed_member_is_described_as_what_it_borrows() {
    let properties = emitted::<Borrowed<'_>>()["properties"].clone();
    assert_eq!(
        properties,
        serde_json::json!({
            "name": {"type": "string"},
            "label": {"type": "string"},
            "owner": {"$ref": "#/components/schemas/User"},
        })
    );
}

// --- A field described as another type --------------------------------------
//
// `#[schema(as = T)]` describes a field as `T`, under the field's own bounds,
// for a type whose own serde writes `T`'s form. These pin the emitted shape;
// `constraints.rs` holds the check to the description.

/// Two bytes serde writes as four hex digits.
struct Hash([u8; 2]);

impl From<&Hash> for String {
    fn from(hash: &Hash) -> Self {
        format!("{:02x}{:02x}", hash.0[0], hash.0[1])
    }
}

impl serde::Serialize for Hash {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&String::from(self))
    }
}

#[derive(Schema, serde::Serialize)]
struct HashHex(#[schema(as = String, min_length = 4, max_length = 4)] Hash);

/// Lines serde writes as an array of strings.
struct Lines(String);

impl From<&Lines> for Vec<String> {
    fn from(lines: &Lines) -> Self {
        lines.0.lines().map(str::to_owned).collect()
    }
}

/// Whoever serde writes as the `Label` they hold.
struct Owner(Label);

impl From<&Owner> for Label {
    fn from(owner: &Owner) -> Self {
        Label(owner.0.0.clone())
    }
}

#[derive(Schema)]
struct Submission {
    #[schema(as = Vec<String>, min_items = 1)]
    lines: Lines,
    #[schema(as = Label)]
    owner: Owner,
    digest: HashHex,
}

/// A newtype over a field described as another type is that type under the
/// field's bounds, which is the value serde writes.
#[test]
fn a_newtype_member_is_described_as_the_type_it_names() {
    assert_eq!(
        emitted::<HashHex>(),
        serde_json::json!({
            "type": "string",
            "minLength": 4,
            "maxLength": 4,
        })
    );
    assert_eq!(
        serde_json::to_value(HashHex(Hash([0xab, 0x01]))).expect("a newtype serializes"),
        serde_json::json!("ab01")
    );
}

/// A named field is the type it names, a named one by `$ref`, with the bounds
/// written after the type still read; whether it is required is its own
/// type's, which is what serde reads.
#[test]
fn a_named_field_is_described_as_the_type_it_names() {
    assert_eq!(
        emitted::<Submission>(),
        serde_json::json!({
            "type": "object",
            "properties": {
                "lines": {"type": "array", "items": {"type": "string"}, "minItems": 1},
                "owner": {"$ref": "#/components/schemas/Label"},
                "digest": {"$ref": "#/components/schemas/HashHex"},
            },
            "required": ["lines", "owner", "digest"],
        })
    );
}

// --- A variant serde skips in one direction ---------------------------------
//
// serde reads a `skip_serializing` variant and never writes it, so it is
// described as the name or branch serde reads; a variant serde skips both ways
// is described nowhere. These pin the emitted shape against what serde reads;
// `docs/schema.md` states the rule. None carries a doc comment, for the reason
// `Labels` gives.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Intake {
    Web,
    #[serde(skip_serializing)]
    Fax,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(tag = "t")]
enum Command {
    Start {
        at: u64,
    },
    #[serde(skip_serializing)]
    Legacy {
        at: u64,
    },
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Retiring {
    Web,
    #[deprecated(since = "1.0.0")]
    #[serde(skip_serializing)]
    Fax,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Withdrawn {
    Web,
    #[serde(skip_serializing)]
    #[serde(skip_deserializing)]
    Fax,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Hidden {
    Web,
    #[deprecated(since = "1.0.0")]
    #[serde(skip)]
    Fax,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum Batch {
    Now(u64),
    #[serde(skip_serializing)]
    Queued(u64, #[serde(skip_serializing_if = "is_zero")] u64),
}

/// A variant serde reads and never writes is the name or branch serde reads.
#[test]
fn a_variant_serde_reads_but_never_writes_is_described() {
    assert_eq!(
        emitted::<Intake>(),
        serde_json::json!({"type": "string", "enum": ["Web", "Fax"]})
    );
    assert!(
        serde_json::to_value(Intake::Fax).is_err(),
        "serde must refuse to write the variant"
    );
    assert!(serde_json::from_str::<Intake>(r#""Fax""#).is_ok());

    let branch = |name: &str| {
        serde_json::json!({
            "type": "object",
            "properties": {
                "t": {"type": "string", "const": name},
                "at": emitted::<u64>(),
            },
            "required": ["t", "at"],
        })
    };
    assert_eq!(
        emitted::<Command>(),
        serde_json::json!({
            "oneOf": [branch("Start"), branch("Legacy")],
            "discriminator": {"propertyName": "t"},
        })
    );
    assert!(serde_json::from_str::<Command>(r#"{"t":"Legacy","at":1}"#).is_ok());
}

/// A tuple variant serde never writes admits no fewer members than serde reads:
/// a trailing `skip_serializing_if` with no `#[serde(default)]` lowers nothing,
/// since serde refuses the shorter array.
#[test]
fn a_tuple_variant_serde_never_writes_admits_no_fewer_members_than_it_reads() {
    assert_eq!(
        emitted::<Batch>(),
        serde_json::json!({"oneOf": [
            {
                "type": "object",
                "properties": {"Now": emitted::<u64>()},
                "required": ["Now"],
                "additionalProperties": false,
            },
            {
                "type": "object",
                "properties": {"Queued": {
                    "type": "array",
                    "prefixItems": [emitted::<u64>(), emitted::<u64>()],
                    "items": false,
                    "minItems": 2,
                }},
                "required": ["Queued"],
                "additionalProperties": false,
            },
        ]})
    );
    assert!(serde_json::from_str::<Batch>(r#"{"Queued":[1]}"#).is_err());
    assert!(serde_json::from_str::<Batch>(r#"{"Queued":[1,0]}"#).is_ok());
}

/// A deprecated variant serde only reads keeps its branch and its deprecation.
#[test]
fn a_deprecated_variant_serde_only_reads_is_marked() {
    assert_eq!(
        emitted::<Retiring>(),
        serde_json::json!({"oneOf": [
            {"type": "string", "const": "Web"},
            {"type": "string", "const": "Fax", "deprecated": true},
        ]})
    );
}

/// A variant serde skips both ways, however it is spelt, is in no schema, and
/// neither is its deprecation.
#[test]
fn a_variant_serde_skips_both_ways_is_described_nowhere() {
    let names = serde_json::json!({"type": "string", "enum": ["Web"]});
    assert_eq!(emitted::<Withdrawn>(), names);
    assert_eq!(emitted::<Hidden>(), names);
}

#[derive(Debug, PartialEq, Schema, serde::Deserialize)]
#[serde(field_identifier)]
enum Key {
    Id,
    #[serde(skip)]
    Legacy,
    #[serde(skip_serializing)]
    #[serde(skip_deserializing)]
    Retired,
    #[serde(skip_deserializing)]
    Draft,
}

#[derive(Debug, PartialEq, Schema, serde::Deserialize)]
#[serde(variant_identifier)]
enum Medium {
    Web,
    #[serde(skip)]
    Fax,
}

/// An identifier enum's variant is described whatever it skips: serde's
/// identifier visitor reads every declared variant, so a skip leaves out no
/// name serde accepts, and a lone `skip_deserializing` is not refused.
#[test]
fn an_identifier_enums_skipped_variant_is_described() {
    assert_eq!(
        emitted::<Key>(),
        serde_json::json!({"type": "string", "enum": ["Id", "Legacy", "Retired", "Draft"]})
    );
    assert_eq!(
        serde_json::from_str::<Key>(r#""Draft""#).ok(),
        Some(Key::Draft)
    );
    assert_eq!(
        serde_json::from_str::<Key>(r#""Legacy""#).ok(),
        Some(Key::Legacy)
    );
    assert_eq!(
        serde_json::from_str::<Key>(r#""Retired""#).ok(),
        Some(Key::Retired)
    );

    assert_eq!(
        emitted::<Medium>(),
        serde_json::json!({"type": "string", "enum": ["Web", "Fax"]})
    );
    assert_eq!(
        serde_json::from_str::<Medium>(r#""Fax""#).ok(),
        Some(Medium::Fax)
    );
}

// serde's derive matches the shared name twice, and the second arm is the
// unreachable pattern this module allows: serde reads it as `A` alone.
#[allow(unreachable_patterns)]
mod shadowed {
    use kynos::Schema;

    #[derive(Debug, PartialEq, Schema, serde::Deserialize)]
    #[serde(field_identifier)]
    pub(super) enum Shadowed {
        A,
        #[serde(skip, rename = "A")]
        B,
    }
}

/// An identifier enum's variant under a name an earlier one claims is
/// accepted: serde never writes the enum and reads the name as the earlier
/// variant, which is all the description states.
#[test]
fn an_identifier_enums_shadowed_variant_is_described_once() {
    use shadowed::Shadowed;

    assert_eq!(
        emitted::<Shadowed>(),
        serde_json::json!({"type": "string", "enum": ["A"]})
    );
    assert_eq!(
        serde_json::from_str::<Shadowed>(r#""A""#).ok(),
        Some(Shadowed::A)
    );
}

#[derive(Debug, PartialEq, Schema, ParamValue, serde::Deserialize)]
#[serde(
    field_identifier,
    rename_all(serialize = "UPPERCASE", deserialize = "kebab-case")
)]
enum ReadKey {
    #[serde(rename(serialize = "written", deserialize = "read"))]
    Renamed,
    CreatedAt,
}

/// An identifier enum's split `rename` and container `rename_all` name each
/// variant by the deserialize side, the one serde reads, since serde never
/// writes the enum; a derived `ParamValue` writes and reads that name too.
#[test]
fn an_identifier_enums_split_rename_is_described_under_the_side_serde_reads() {
    assert_eq!(
        emitted::<ReadKey>(),
        serde_json::json!({"type": "string", "enum": ["read", "created-at"]})
    );
    assert_eq!(
        serde_json::from_str::<ReadKey>(r#""read""#).ok(),
        Some(ReadKey::Renamed)
    );
    assert_eq!(
        serde_json::from_str::<ReadKey>(r#""created-at""#).ok(),
        Some(ReadKey::CreatedAt)
    );
    assert!(serde_json::from_str::<ReadKey>(r#""written""#).is_err());
    assert!(serde_json::from_str::<ReadKey>(r#""CREATEDAT""#).is_err());

    assert_eq!(ReadKey::Renamed.to_string(), "read");
    assert_eq!(
        "created-at".parse::<ReadKey>().ok(),
        Some(ReadKey::CreatedAt)
    );
}

// --- What a derived error response declares ---------------------------------
//
// A problem body carries the type URI the declaration named, so the response
// describing it says which URI, rather than referring to the shared `Problem`
// component and admitting every problem the service can produce. These pin the
// emitted shape; `docs/errors.md` states the rule.

/// Two failures answering with one status, one naming its own type and one
/// taking the prefix the enum declares. A status several variants share has to
/// publish every type reachable through it.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum LookupError {
    #[error("no user with that id")]
    #[problem(
        status = 404,
        type = "https://errors.example.com/user-unknown",
        title = "User unknown"
    )]
    UserUnknown,

    #[error("no tenant with that slug")]
    #[problem(status = 404, title = "Tenant unknown")]
    TenantUnknown,
}

/// The prefix `LookupError` writes out, held where several types can share it.
const PROBLEM_BASE: &str = "https://errors.example.com/";

/// `LookupError` with its `base` naming [`PROBLEM_BASE`], and generic, so the
/// `const` items joining the prefix are declared inside a generic `impl`.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = PROBLEM_BASE)]
enum SharedLookupError<T: std::fmt::Debug> {
    #[error("no user with that id")]
    #[problem(
        status = 404,
        type = "https://errors.example.com/user-unknown",
        title = "User unknown"
    )]
    UserUnknown(std::marker::PhantomData<T>),

    #[error("no tenant with that slug")]
    #[problem(status = 404, title = "Tenant unknown")]
    TenantUnknown,
}

/// `LookupError`'s `TenantUnknown` under a `base` a `macro_rules!` forwards,
/// which arrives as an `$base:expr` fragment wrapped in an invisible group.
macro_rules! forwarded_base {
    ($name:ident, $base:expr) => {
        #[derive(Debug, thiserror::Error, ApiError)]
        #[problem(base = $base)]
        enum $name {
            #[error("no tenant with that slug")]
            #[problem(status = 404, title = "Tenant unknown")]
            TenantUnknown,
        }
    };
}

forwarded_base!(ForwardedLiteralError, "https://errors.example.com/");
forwarded_base!(ForwardedConstError, PROBLEM_BASE);
forwarded_base!(ForwardedDefaultError, default);

// The prefix `base = default` and `problem_type!` read, at the crate root.
kynos::problem_base!(PROBLEM_BASE);

/// `LookupError` under the crate's `problem_base!`, and generic, as
/// `SharedLookupError` is.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = default)]
enum DefaultLookupError<T: std::fmt::Debug> {
    #[error("no user with that id")]
    #[problem(
        status = 404,
        type = "https://errors.example.com/user-unknown",
        title = "User unknown"
    )]
    UserUnknown(std::marker::PhantomData<T>),

    #[error("no tenant with that slug")]
    #[problem(status = 404, title = "Tenant unknown")]
    TenantUnknown,
}

/// `LookupError` with its `UserUnknown` renamed, publishing the same type URI
/// by naming its `slug` under the `const` prefix rather than restating it.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = PROBLEM_BASE)]
enum SluggedLookupError {
    #[error("no user with that id")]
    #[problem(status = 404, slug = "user-unknown", title = "User unknown")]
    Missing,

    #[error("no tenant with that slug")]
    #[problem(status = 404, title = "Tenant unknown")]
    TenantUnknown,
}

/// A struct naming its `slug` under a literal prefix.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("no user with that id")]
#[problem(
    base = "https://errors.example.com/",
    slug = "user-unknown",
    status = 404
)]
struct SluggedStruct;

/// A variant naming its `slug` under the crate's `problem_base!`.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = default)]
enum SluggedDefaultError {
    #[error("no user with that id")]
    #[problem(status = 409, slug = "user-unknown")]
    Conflict,
}

/// Two failures answering with one status, neither naming a type and the enum
/// declaring no `base`, so both publish `about:blank`. The schema is one
/// branch — a `oneOf` repeating a `const` is satisfied by two at once — but
/// the status still has two things to say about itself.
#[derive(Debug, thiserror::Error, ApiError)]
enum ReadError {
    #[error("no file at that path")]
    #[problem(status = 404, title = "File not found")]
    FileNotFound,

    #[error("the source file is missing")]
    #[problem(status = 404, title = "Source file missing")]
    SourceFileMissing,
}

/// Neither `type` nor `base`, so `Problem::new` writes `about:blank` and the
/// description has exactly that to say.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("the store is unavailable")]
#[problem(status = 503)]
struct StoreUnavailable;

/// A struct under a `const` base, whose type URI is joined in `const` items.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("the quota is spent")]
#[problem(base = PROBLEM_BASE, status = 429)]
struct QuotaExceeded;

/// `QuotaExceeded` under the crate's `problem_base!`, and generic, so its
/// `ProblemType` holds only where the parameter is `'static`.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("the quota is spent")]
#[problem(base = default, status = 429)]
struct DefaultQuotaExceeded<T: std::fmt::Debug>(std::marker::PhantomData<T>);

/// Whether `uri` is the type URI `problem` carries.
fn carries(uri: Option<&str>, problem: &kynos::Problem) -> bool {
    uri == Some(&*problem.type_uri)
}

/// A struct naming a type URI is the `ProblemType` of the URI its problem
/// carries, written out, joined from a `const` or from the crate's default
/// alike, and read in a `const`; an interceptor's refusal under it carries
/// the same URI.
#[test]
fn a_struct_naming_a_type_uri_is_that_problem_type() {
    use kynos::error::problem::{IntoProblem, ProblemType, refusal_problem};

    const QUOTA: Option<&str> = QuotaExceeded::TYPE_URI;
    assert_eq!(QUOTA, Some("https://errors.example.com/quota-exceeded"));
    assert!(carries(QUOTA, &QuotaExceeded.into_problem()));
    assert!(carries(
        DefaultQuotaExceeded::<u8>::TYPE_URI,
        &DefaultQuotaExceeded::<u8>(std::marker::PhantomData).into_problem()
    ));
    assert!(carries(
        SluggedStruct::TYPE_URI,
        &SluggedStruct.into_problem()
    ));
    assert!(carries(
        ValidationFailed::TYPE_URI,
        &ValidationFailed {
            field: "name".to_owned()
        }
        .into_problem()
    ));

    let refusal = refusal_problem::<QuotaExceeded>(kynos::http::StatusCode::TOO_MANY_REQUESTS);
    assert!(carries(QUOTA, &refusal));
}

/// An enum names each value's type URI: its variant's, `about:blank` for one
/// naming none, the wider variant's for a subset and a `variant_of` variant,
/// and none for a variant answering as the error it holds. Read in a `const`.
#[test]
fn an_enum_names_the_type_uri_each_value_carries() {
    use kynos::error::problem::IntoProblem;

    const USER: Option<&str> = LookupError::UserUnknown.type_uri();
    const SHARED: Option<&str> = SharedLookupError::<u8>::TenantUnknown.type_uri();
    assert_eq!(USER, Some("https://errors.example.com/user-unknown"));
    assert!(carries(USER, &LookupError::UserUnknown.into_problem()));

    let tenant = LookupError::TenantUnknown.type_uri();
    assert_eq!(tenant, Some("https://errors.example.com/tenant-unknown"));
    assert!(carries(tenant, &LookupError::TenantUnknown.into_problem()));
    assert_eq!(SHARED, tenant);
    assert_eq!(DefaultLookupError::<u8>::TenantUnknown.type_uri(), tenant);
    assert_eq!(SluggedLookupError::Missing.type_uri(), USER);

    assert_eq!(ReadError::FileNotFound.type_uri(), Some("about:blank"));
    assert!(carries(
        ReadError::FileNotFound.type_uri(),
        &ReadError::FileNotFound.into_problem()
    ));
    assert_eq!(PauseError::AlreadyPaused.type_uri(), Some("about:blank"));

    assert_eq!(
        PauseError::Lookup(LookupError::UserUnknown).type_uri(),
        None
    );
    assert_eq!(
        HeadRejection::Lookup(LookupError::UserUnknown).type_uri(),
        None
    );

    let wider = ChunkRejection::NotFound { id: 7 }.type_uri();
    assert_eq!(wider, Some("https://errors.example.com/not-found"));
    assert_eq!(HeadRejection::NotFound { id: 7 }.type_uri(), wider);
    assert_eq!(MissingChunk::NotFound { id: 7 }.type_uri(), wider);
    assert!(carries(
        wider,
        &MissingChunk::NotFound { id: 7 }.into_problem()
    ));
    assert_eq!(ChunkOrQuota::Missing { id: 7 }.type_uri(), wider);
    assert!(carries(
        wider,
        &ChunkOrQuota::Missing { id: 7 }.into_problem()
    ));
    assert_eq!(
        ChunkOrQuota::Gone(std::marker::PhantomData).type_uri(),
        Some("about:blank")
    );
}

/// The responses `T` declares, as JSON.
fn emitted_responses<T: Responses>() -> serde_json::Value {
    let mut registry = kynos::schema::registry::Registry::new();
    serde_json::to_value(T::responses(&mut registry)).expect("a set of responses serializes")
}

/// The problem schema one status declares, as JSON.
fn declared_problem(responses: &serde_json::Value, status: &str) -> serde_json::Value {
    responses[status]["content"]["application/problem+json"]["schema"].clone()
}

/// A status one variant answers with is the shared component *and* the type
/// that variant publishes, rather than the component alone.
#[test]
fn a_derived_error_response_narrows_to_the_type_it_publishes() {
    let responses = emitted_responses::<StoreError>();
    let schema = declared_problem(&responses, "409");
    let branches = schema["allOf"]
        .as_array()
        .unwrap_or_else(|| panic!("a narrowed problem response is an `allOf`: {schema}"));

    assert_eq!(branches.len(), 2, "{schema}");
    assert_eq!(
        branches[0]["$ref"],
        serde_json::json!("#/components/schemas/Problem")
    );
    assert_eq!(
        branches[1]["properties"]["type"],
        serde_json::json!({
            "type": "string",
            "const": "https://errors.example.com/email-taken",
        }),
        "{schema}"
    );
}

/// A status several variants share is a `oneOf` over the types they publish,
/// each branch naming itself.
#[test]
fn a_shared_status_publishes_every_type_that_reaches_it() {
    let responses = emitted_responses::<LookupError>();
    let schema = declared_problem(&responses, "404");
    let branches = schema["oneOf"]
        .as_array()
        .unwrap_or_else(|| panic!("a shared status is a `oneOf`: {schema}"));

    let published: Vec<&serde_json::Value> = branches
        .iter()
        .map(|branch| &branch["allOf"][1]["properties"]["type"]["const"])
        .collect();
    let titles: Vec<&serde_json::Value> = branches.iter().map(|branch| &branch["title"]).collect();

    assert_eq!(
        published,
        vec![
            &serde_json::json!("https://errors.example.com/user-unknown"),
            &serde_json::json!("https://errors.example.com/tenant-unknown"),
        ],
        "{schema}"
    );
    assert_eq!(
        titles,
        vec![
            &serde_json::json!("User unknown"),
            &serde_json::json!("Tenant unknown"),
        ],
        "{schema}"
    );
}

/// The description of a shared status names every variant answering with it,
/// not whichever one was declared first.
#[test]
fn a_shared_status_description_names_every_variant() {
    let responses = emitted_responses::<LookupError>();

    assert_eq!(
        responses["404"]["description"],
        serde_json::json!("User unknown; Tenant unknown"),
        "{responses}"
    );
}

/// A failure that names no type still narrows: `about:blank` is what the
/// serializer writes, so it is what the description can state.
#[test]
fn an_error_naming_no_type_narrows_to_about_blank() {
    let responses = emitted_responses::<StoreUnavailable>();
    let schema = declared_problem(&responses, "503");

    assert_eq!(
        schema["allOf"][1]["properties"]["type"]["const"],
        serde_json::json!("about:blank"),
        "{schema}"
    );
}

/// Untyped variants collapse to one schema branch, because they publish one
/// URI. The description is not a schema and does not collapse with it: every
/// variant answering with the status is named there.
#[test]
fn untyped_variants_sharing_a_status_are_each_named() {
    let responses = emitted_responses::<ReadError>();
    let schema = declared_problem(&responses, "404");

    assert_eq!(schema.get("oneOf"), None, "{schema}");
    assert_eq!(
        schema["allOf"][1]["properties"]["type"]["const"],
        serde_json::json!("about:blank"),
        "{schema}"
    );
    assert_eq!(
        responses["404"]["description"],
        serde_json::json!("File not found; Source file missing"),
        "{responses}"
    );
}

/// One failure per source of a status's description.
#[derive(Debug, thiserror::Error, ApiError)]
enum DescribedError {
    /// From the doc comment.
    #[error("titled")]
    #[problem(status = 400, title = "From the title")]
    Titled,

    /// From the doc comment.
    #[error("documented")]
    #[problem(status = 409)]
    Documented,

    #[error("bare")]
    #[problem(status = 410)]
    Bare,
}

/// A status's description is its failure's `title`, else its doc comment,
/// else the status's reason phrase.
#[test]
fn an_error_description_falls_back_from_title_to_doc_to_reason_phrase() {
    let responses = emitted_responses::<DescribedError>();

    for (status, description) in [
        ("400", "From the title"),
        ("409", "From the doc comment."),
        ("410", "Gone"),
    ] {
        assert_eq!(
            responses[status]["description"],
            serde_json::json!(description),
            "{status}: {responses}"
        );
    }
}

// --- A derived reply and a derived problem answer as they declare ----------
//
// The runtime half of `Reply` and `ApiError`: the response each variant writes.
// Recorded exceptions to a derive being a type-level surface, for the reason
// the query decoder's is: a status arm or a problem member the expansion
// drops is invisible to every description and compile-time check, and the
// macro crate cannot run an expansion.

/// What a response says: its status, its fields and its whole body, collected.
struct Answered {
    status: kynos::http::StatusCode,
    headers: kynos::http::HeaderMap,
    body: bytes::Bytes,
}

async fn answered(response: kynos::http::Response) -> Answered {
    use http_body_util::BodyExt;

    let (parts, body) = response.into_parts();
    Answered {
        status: parts.status,
        headers: parts.headers,
        body: body.collect().await.expect("a readable body").to_bytes(),
    }
}

/// A bodied variant writes its declared status and its payload as the JSON the
/// description promised.
#[tokio::test]
async fn a_reply_variant_answers_with_its_declared_status_and_json_body() {
    let reply = CreateReply::Created(User {
        id: 7,
        name: "Ada".to_owned(),
    });
    let Answered {
        status,
        headers,
        body,
    } = answered(reply.into_response()).await;

    assert_eq!(status, 201);
    assert_eq!(
        headers[kynos::http::header::CONTENT_TYPE],
        "application/json"
    );
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(body, serde_json::json!({ "id": 7, "name": "Ada" }));
}

/// A unit variant writes its declared status and no content: no body and no
/// `Content-Type` describing one.
#[tokio::test]
async fn a_unit_reply_variant_sends_its_status_and_no_content() {
    let Answered {
        status,
        headers,
        body,
    } = answered(CreateReply::Conflict.into_response()).await;

    assert_eq!(status, 409);
    assert_eq!(headers.get(kynos::http::header::CONTENT_TYPE), None);
    assert!(body.is_empty(), "{body:?}");
}

/// One variant per rung of the description's fallback: an explicit
/// `description` over a doc comment, a doc comment, the status's reason phrase,
/// and a fixed sentence of its class for a status that has none.
#[derive(Reply)]
enum DescribedReply {
    /// Shadowed by the attribute.
    #[reply(status = 200, description = "from the attribute")]
    Attribute,
    /// From the doc comment.
    #[reply(status = 202)]
    Doc,
    #[reply(status = 204)]
    Reason,
    #[reply(status = 299)]
    Unnamed,
    #[reply(status = 399)]
    UnnamedRedirection,
    #[reply(status = 499)]
    UnnamedClientError,
    #[reply(status = 599)]
    UnnamedServerError,
}

/// A reply's description is its `description`, else its doc comment, else its
/// status's reason phrase, else a fixed sentence of its status's class: a
/// status with no reason phrase never claims a success it did not have.
#[test]
fn a_reply_description_falls_back_from_attribute_to_doc_to_reason_phrase() {
    let responses = emitted_responses::<DescribedReply>();

    for (status, description) in [
        ("200", "from the attribute"),
        ("202", "From the doc comment."),
        ("204", "No Content"),
        ("299", "the request succeeded"),
        ("399", "further action is needed to complete the request"),
        ("499", "the request failed"),
        ("599", "the request failed"),
    ] {
        assert_eq!(
            responses[status]["description"],
            serde_json::json!(description),
            "{status}: {responses}"
        );
    }
}

/// A `response` variant: the held type's status-fixing and headers, under the
/// variant's status.
#[cfg(feature = "json")]
mod held_response {
    use kynos::{
        HeaderParams, Reply,
        extract::body::json::Json,
        http::header,
        response::{
            IntoResponse,
            headers::WithHeaders,
            status::{Created, Location},
        },
    };

    use super::{
        Answered, SessionError, StoreError, User, answered, declared_problem, emitted_responses,
    };

    #[derive(HeaderParams)]
    struct Revision {
        #[header(rename = "ETag")]
        etag: String,
    }

    /// A create-or-replace `PUT`, the 201 with its `Location` and the 200
    /// without one. `StoreError` passes a 404 and a 409 through the 201, and
    /// the enum answers 404 itself.
    #[derive(Reply)]
    enum PutReply {
        #[reply(status = 201, response)]
        Created(Created<Result<Json<User>, StoreError>>),
        #[reply(status = 200, response, description = "replaced")]
        Replaced(WithHeaders<Json<User>, Revision>),
        #[reply(status = 202, response)]
        Queued(Json<User>),
        #[reply(status = 404)]
        Missing,
    }

    fn ada() -> User {
        User {
            id: 7,
            name: "Ada".to_owned(),
        }
    }

    /// Each held response answers the variant's status with the fields its
    /// type writes: `Created` its `Location`, `WithHeaders` its group, and a
    /// bare `Json`'s 200 moved to the declared 202.
    #[tokio::test]
    async fn a_held_response_answers_its_variant_status_with_its_own_headers() {
        let created = answered(
            PutReply::Created(Created::at(
                Location::from_static("/users/7"),
                Ok(Json(ada())),
            ))
            .into_response(),
        )
        .await;
        assert_eq!(created.status, 201);
        assert_eq!(created.headers[header::LOCATION], "/users/7");
        assert_eq!(created.headers[header::CONTENT_TYPE], "application/json");
        let body: serde_json::Value = serde_json::from_slice(&created.body).expect("JSON");
        assert_eq!(body, serde_json::json!({ "id": 7, "name": "Ada" }));

        let replaced = answered(
            PutReply::Replaced(WithHeaders::new(
                Json(ada()),
                Revision {
                    etag: "\"r2\"".to_owned(),
                },
            ))
            .into_response(),
        )
        .await;
        assert_eq!(replaced.status, 200);
        assert_eq!(replaced.headers["etag"], "\"r2\"");
        assert_eq!(replaced.headers.get(header::LOCATION), None);

        let queued = answered(PutReply::Queued(Json(ada())).into_response()).await;
        assert_eq!(queued.status, 202);
        assert_eq!(queued.headers[header::CONTENT_TYPE], "application/json");
    }

    /// A failure the held type answers with is sent as it is, neither moved to
    /// the variant's status nor given a `Location`.
    #[tokio::test]
    async fn a_failure_a_held_response_answers_with_is_sent_unchanged() {
        let Answered {
            status, headers, ..
        } = answered(
            PutReply::Created(Created::at(
                Location::from_static("/users/7"),
                Err(StoreError::Conflict),
            ))
            .into_response(),
        )
        .await;

        assert_eq!(status, 409);
        assert_eq!(headers.get(header::LOCATION), None);
        assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    }

    /// Each held variant is described by its type's entry under the variant's
    /// status, headers included, and a failure it passes through under that
    /// failure's own status.
    #[test]
    fn a_held_response_is_described_by_its_type_under_the_variant_status() {
        let responses = emitted_responses::<PutReply>();

        let created = &responses["201"];
        assert_eq!(created["description"], "the resource was created");
        assert_eq!(created["headers"]["Location"]["required"], true);
        assert!(
            created["content"]["application/json"]["schema"].is_object(),
            "{created}"
        );

        let replaced = &responses["200"];
        assert_eq!(replaced["description"], "replaced");
        assert!(replaced["headers"]["ETag"].is_object(), "{replaced}");
        assert!(replaced["headers"].get("Location").is_none(), "{replaced}");

        let queued = &responses["202"];
        assert_eq!(queued["description"], "Accepted");
        assert!(
            queued["content"]["application/json"]["schema"].is_object(),
            "{queued}"
        );

        assert!(
            responses["409"]["content"]["application/problem+json"].is_object(),
            "{responses}"
        );

        let mut statuses: Vec<&str> = responses
            .as_object()
            .expect("a map of statuses")
            .keys()
            .map(String::as_str)
            .collect();
        statuses.sort_unstable();
        assert_eq!(statuses, ["200", "201", "202", "404", "409"]);
    }

    /// `StoreError`'s 404, which the held `Created` sends as problem+json, is
    /// a response the 404 entry describes beside `Missing`'s empty one: the
    /// entry keeps `Missing`'s description and gains the problem's.
    #[tokio::test]
    async fn a_held_failure_at_a_status_a_variant_declares_joins_its_entry() {
        let sent = answered(
            PutReply::Created(Created::at(
                Location::from_static("/users/7"),
                Err(StoreError::NotFound {
                    id: 7,
                    trace: String::new(),
                }),
            ))
            .into_response(),
        )
        .await;
        assert_eq!(sent.status, 404);
        assert_eq!(
            sent.headers[header::CONTENT_TYPE],
            "application/problem+json"
        );

        let responses = emitted_responses::<PutReply>();
        let store = emitted_responses::<StoreError>();
        assert_eq!(
            declared_problem(&responses, "404"),
            declared_problem(&store, "404"),
            "{responses}"
        );
        let description = responses["404"]["description"]
            .as_str()
            .unwrap_or_else(|| panic!("a described 404: {responses}"));
        let held = store["404"]["description"]
            .as_str()
            .expect("a described problem");
        assert_eq!(description, format!("Not Found; {held}"));
    }

    /// Two held types whose failures both pass a 409 through, which no
    /// variant answers itself.
    #[derive(Reply)]
    enum SignUpReply {
        #[reply(status = 201, response)]
        Stored(Result<Json<User>, StoreError>),
        #[reply(status = 200, response)]
        Resumed(Result<Json<User>, SessionError>),
    }

    /// A status two held types' failures meet on is one response whose
    /// problem schema names both types' failures there, the first variant's
    /// first, rather than either type's alone.
    #[test]
    fn held_failures_meeting_on_one_status_merge_their_problems() {
        let responses = emitted_responses::<SignUpReply>();
        let schema = declared_problem(&responses, "409");
        let branches = schema["oneOf"]
            .as_array()
            .unwrap_or_else(|| panic!("a shared status is a `oneOf`: {schema}"));

        assert_eq!(
            branches.as_slice(),
            [
                declared_problem(&emitted_responses::<StoreError>(), "409"),
                declared_problem(&emitted_responses::<SessionError>(), "409"),
            ],
            "{schema}"
        );
    }
}

/// A problem publishes the members its variant marked `extension` beside the
/// registered ones, and nothing else the variant holds: `trace` stays a Rust
/// field.
#[tokio::test]
async fn a_derived_problem_carries_its_extension_members_and_no_other_field() {
    let error = StoreError::NotFound {
        id: 42,
        trace: "internal".to_owned(),
    };
    let Answered {
        status,
        headers,
        body,
    } = answered(error.into_response()).await;

    assert_eq!(status, 404);
    assert_eq!(
        headers[kynos::http::header::CONTENT_TYPE],
        "application/problem+json"
    );
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(
        body,
        serde_json::json!({
            "type": "https://errors.example.com/not-found",
            "title": "User not found",
            "status": 404,
            "detail": "no user with id 42",
            "id": 42,
        })
    );
}

/// One entry of [`SubmitError`]'s `errors`, a named type so the description
/// registers it as a component.
#[derive(Debug, Schema, serde::Serialize)]
struct FieldError {
    pointer: String,
    detail: String,
}

/// A failure publishing a member it always sends and one it sends only when
/// it has it.
#[derive(Debug, thiserror::Error, ApiError)]
enum SubmitError {
    #[error("the submission is invalid")]
    #[problem(
        status = 422,
        type = "https://errors.example.com/invalid",
        title = "Invalid"
    )]
    Invalid {
        #[problem(extension)]
        errors: Vec<FieldError>,
        #[problem(extension)]
        hint: Option<String>,
    },
}

/// Each extension member is declared on its failure's branch under the name
/// it is sent as, by its type's schema, a named type registered as a component:
/// required where the member is always sent, and an `Option` described by the
/// type it holds and left optional, since `None` is not sent.
#[test]
fn a_derived_problem_declares_its_extension_members() {
    let mut registry = kynos::schema::registry::Registry::new();
    let responses = serde_json::to_value(SubmitError::responses(&mut registry))
        .expect("a set of responses serializes");
    let narrowed = &declared_problem(&responses, "422")["allOf"][1];

    assert_eq!(
        narrowed["properties"]["errors"],
        serde_json::json!({
            "type": "array",
            "items": { "$ref": "#/components/schemas/FieldError" },
        }),
        "{narrowed}"
    );
    assert_eq!(
        narrowed["properties"]["hint"],
        serde_json::json!({ "type": "string" }),
        "{narrowed}"
    );
    assert_eq!(
        narrowed["required"],
        serde_json::json!(["errors"]),
        "{narrowed}"
    );
    assert!(
        registry
            .into_components()
            .schemas
            .contains_key("FieldError"),
        "the member's type is registered"
    );

    let declared = declared_problem(&emitted_responses::<StoreError>(), "404");
    assert_eq!(
        declared["allOf"][1]["properties"]["id"],
        serde_json::json!({ "type": "integer", "format": "uint64", "minimum": 0.0 }),
        "{declared}"
    );
}

/// An `Option` member is sent when it holds a value and left out when it does
/// not, so the body is what the description's optional member promised.
#[test]
fn an_optional_extension_member_is_sent_only_when_present() {
    use kynos::error::problem::IntoProblem;

    let absent = SubmitError::Invalid {
        errors: vec![FieldError {
            pointer: "/name".to_owned(),
            detail: "expected a string".to_owned(),
        }],
        hint: None,
    }
    .into_problem();
    assert_eq!(
        absent.extensions.keys().collect::<Vec<_>>(),
        ["errors"],
        "{absent:?}"
    );

    let present = SubmitError::Invalid {
        errors: Vec::new(),
        hint: Some("check the name".to_owned()),
    }
    .into_problem();
    assert_eq!(
        present.extensions["hint"],
        serde_json::json!("check the name")
    );
}

/// A member type serde names differently from its Rust fields.
#[derive(Debug, Schema, serde::Serialize)]
struct Quota {
    #[serde(rename = "maxBytes")]
    max_bytes: u64,
}

/// A failure publishing a renamed member type, alone and inside an `Option`.
#[derive(Debug, thiserror::Error, ApiError)]
enum QuotaError {
    #[error("over quota")]
    #[problem(status = 507)]
    OverQuota {
        #[problem(extension)]
        limit: Quota,
        #[problem(extension)]
        previous: Option<Quota>,
    },
}

/// An extension member is sent through its `Serialize`, so a
/// `#[serde(rename)]` moves the wire and the component its `Schema` registers
/// together, for an `Option` member as for a required one.
#[test]
fn an_extension_member_is_sent_under_the_names_its_schema_declares() {
    use kynos::error::problem::IntoProblem;

    let problem = QuotaError::OverQuota {
        limit: Quota { max_bytes: 10 },
        previous: Some(Quota { max_bytes: 5 }),
    }
    .into_problem();
    assert_eq!(
        problem.extensions["limit"],
        serde_json::json!({ "maxBytes": 10 })
    );
    assert_eq!(
        problem.extensions["previous"],
        serde_json::json!({ "maxBytes": 5 })
    );

    let mut registry = kynos::schema::registry::Registry::new();
    QuotaError::responses(&mut registry);
    let components =
        serde_json::to_value(registry.into_components().schemas).expect("the components serialize");
    assert_eq!(
        components["Quota"]["properties"]
            .as_object()
            .expect("an object schema")
            .keys()
            .collect::<Vec<_>>(),
        ["maxBytes"],
        "{components}"
    );
}

/// A failure publishing a field whose name is a keyword.
#[derive(Debug, thiserror::Error, ApiError)]
enum LinkError {
    #[error("dangling link")]
    #[problem(status = 404)]
    Dangling {
        #[problem(extension)]
        r#ref: u64,
    },
}

/// A raw-identifier field is sent and declared under its unprefixed name, as
/// serde and the `Schema` derive spell it.
#[test]
fn a_raw_identifier_extension_member_is_sent_and_declared_unprefixed() {
    use kynos::error::problem::IntoProblem;

    let problem = LinkError::Dangling { r#ref: 7 }.into_problem();
    assert_eq!(
        problem.extensions.keys().collect::<Vec<_>>(),
        ["ref"],
        "{problem:?}"
    );

    let declared = &declared_problem(&emitted_responses::<LinkError>(), "404")["allOf"][1];
    assert_eq!(
        declared["properties"]
            .as_object()
            .expect("an object schema")
            .keys()
            .collect::<Vec<_>>(),
        ["ref", "type"],
        "{declared}"
    );
    assert_eq!(
        declared["required"],
        serde_json::json!(["ref"]),
        "{declared}"
    );
}

/// A member type whose `Serialize` refuses, as one with a non-string map key
/// does.
#[derive(Debug, Schema)]
struct Refusing(u8);

impl serde::Serialize for Refusing {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("refused"))
    }
}

/// A failure whose member cannot be sent, declared beside one whose can.
#[derive(Debug, thiserror::Error, ApiError)]
enum RefusingError {
    #[error("rejected")]
    #[problem(status = 422)]
    Rejected {
        #[problem(extension)]
        sent: u8,
        #[problem(extension)]
        refusing: Refusing,
    },
}

/// A member that refuses to serialize answers 500 in place of the problem it
/// would have broken, rather than a 422 missing a member it declares required,
/// as a `Json` body that cannot be serialized answers 500.
#[tokio::test]
async fn an_unserializable_extension_member_answers_500() {
    let Answered { status, body, .. } = answered(
        RefusingError::Rejected {
            sent: 1,
            refusing: Refusing(2),
        }
        .into_response(),
    )
    .await;

    assert_eq!(status, 500);
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(
        body,
        serde_json::json!({
            "type": "about:blank",
            "title": "Internal Server Error",
            "status": 500,
            "detail": "a problem extension member could not be serialized",
        })
    );
}

/// How long a busy store asks a client to wait, a `const` a constant member
/// names by path.
const RETRY_AFTER_SECONDS: u32 = 30;

/// Failures each sending a member whose value the failure determines, beside
/// one sent from a field.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum UploadError {
    #[error("no such upload session")]
    #[problem(
        status = 404,
        type = "https://errors.example.com/upload",
        extension(code = "error.upload.session_not_found")
    )]
    SessionNotFound,

    #[error("the upload session expired")]
    #[problem(
        status = 404,
        type = "https://errors.example.com/upload",
        extension(code = "error.upload.session_expired", retryable = false)
    )]
    SessionExpired,

    #[error("the store is busy")]
    #[problem(
        status = 503,
        extension(code = "error.upload.busy", retry_after = RETRY_AFTER_SECONDS)
    )]
    Busy {
        #[problem(extension)]
        queued: u32,
    },
}

/// A struct sends its constant as an enum's variant does.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("the upload is too large")]
#[problem(status = 413, extension(limit = -1))]
struct UploadTooLarge;

/// A constant member is on the wire as its literal or its `const` serializes,
/// beside a field's, with no construction site passing it.
#[tokio::test]
async fn a_constant_extension_member_is_sent_by_its_failure() {
    let Answered { status, body, .. } =
        answered(UploadError::Busy { queued: 4 }.into_response()).await;
    assert_eq!(status, 503);
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(
        body,
        serde_json::json!({
            "type": "https://errors.example.com/busy",
            "title": "Service Unavailable",
            "status": 503,
            "detail": "the store is busy",
            "code": "error.upload.busy",
            "retry_after": 30,
            "queued": 4,
        })
    );

    let Answered { body, .. } = answered(UploadError::SessionExpired.into_response()).await;
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(body["code"], "error.upload.session_expired", "{body}");
    assert_eq!(body["retryable"], false, "{body}");

    let Answered { body, .. } = answered(UploadTooLarge.into_response()).await;
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(body["limit"], -1, "{body}");
}

/// A constant member is declared as the `const` it is, required, on its
/// failure's branch: a generated client learns the exact value. Failures
/// sharing one URI union their values into an `enum`, and a member only some
/// of them send stays optional.
#[test]
fn a_constant_extension_member_is_declared_as_its_value() {
    let responses = emitted_responses::<UploadError>();

    let busy = &declared_problem(&responses, "503")["allOf"][1];
    assert_eq!(
        busy["properties"]["code"],
        serde_json::json!({ "type": "string", "const": "error.upload.busy" }),
        "{busy}"
    );
    assert_eq!(
        busy["properties"]["retry_after"],
        serde_json::json!({ "type": "integer", "const": 30 }),
        "{busy}"
    );
    assert_eq!(
        busy["required"],
        serde_json::json!(["code", "retry_after", "queued"]),
        "{busy}"
    );

    let shared = declared_problem(&responses, "404");
    assert_eq!(shared.get("oneOf"), None, "{shared}");
    let narrowed = &shared["allOf"][1];
    assert_eq!(
        narrowed["properties"]["code"],
        serde_json::json!({
            "type": "string",
            "enum": ["error.upload.session_not_found", "error.upload.session_expired"],
        }),
        "{shared}"
    );
    assert_eq!(
        narrowed["properties"]["retryable"],
        serde_json::json!({ "type": "boolean", "const": false }),
        "{shared}"
    );
    assert_eq!(
        narrowed["required"],
        serde_json::json!(["code"]),
        "{shared}"
    );

    let limit = &declared_problem(&emitted_responses::<UploadTooLarge>(), "413")["allOf"][1];
    assert_eq!(
        limit["properties"]["limit"],
        serde_json::json!({ "type": "integer", "const": -1 }),
        "{limit}"
    );
}

/// A constant whose `Serialize` refuses.
const REFUSING: Refusing = Refusing(3);

/// A failure whose constant member cannot be sent.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("rejected")]
#[problem(status = 422, extension(refusing = REFUSING))]
struct RefusingConstant;

/// A constant that refuses to serialize answers 500 on the wire, as a field
/// that refuses does. It refuses every time, so the description is refused
/// where it is built rather than declaring a member the failure never sends.
#[tokio::test]
async fn an_unserializable_constant_member_answers_500_and_is_never_declared() {
    let Answered { status, body, .. } = answered(RefusingConstant.into_response()).await;
    assert_eq!(status, 500);
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(
        body["detail"], "a problem extension member could not be serialized",
        "{body}"
    );

    let described = std::panic::catch_unwind(emitted_responses::<RefusingConstant>);
    assert!(described.is_err(), "a refusing constant is not declared");
}

/// A constant holding no value.
const ABSENT: Option<&str> = None;

/// A failure whose constant member serializes to `null`.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("rejected")]
#[problem(status = 422, extension(absent = ABSENT))]
struct AbsentConstant;

/// A constant serializing to `null` is refused as one that refuses to
/// serialize is: a member is never sent as `null`, and a `const` holding
/// `None` would send nothing else on every occurrence.
#[tokio::test]
async fn a_null_constant_member_answers_500_and_is_never_declared() {
    let Answered { status, body, .. } = answered(AbsentConstant.into_response()).await;
    assert_eq!(status, 500);
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(body.get("absent"), None, "{body}");

    let described = std::panic::catch_unwind(emitted_responses::<AbsentConstant>);
    let message = described.expect_err("a null constant is not declared");
    let message = message
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| message.downcast_ref::<&str>().copied())
        .expect("a panic message");
    assert!(message.contains("null"), "{message}");
}

/// Two failures publishing one URI, only one of which sends `errors`.
#[derive(Debug, thiserror::Error, ApiError)]
enum ReviewError {
    #[error("the review is invalid")]
    #[problem(status = 422, type = "https://errors.example.com/invalid")]
    Invalid {
        #[problem(extension)]
        errors: Vec<FieldError>,
    },

    #[error("the review is empty")]
    #[problem(status = 422, type = "https://errors.example.com/invalid")]
    Empty,
}

/// Two failures publishing one URI are one branch, which declares the member
/// either sends but requires it only where both do: the failure omitting it
/// must still match.
#[test]
fn one_branch_two_failures_publish_requires_only_what_both_send() {
    let declared = declared_problem(&emitted_responses::<ReviewError>(), "422");
    let narrowed = &declared["allOf"][1];

    assert_eq!(
        narrowed["properties"]["errors"]["items"]["$ref"],
        serde_json::json!("#/components/schemas/FieldError"),
        "{declared}"
    );
    assert_eq!(narrowed.get("required"), None, "{declared}");
}

/// A variant naming no `type` publishes its kebab-cased name under the type's
/// `base`; one naming its own `type` publishes that instead.
#[test]
fn a_variant_without_a_type_sends_its_slug_under_base() {
    use kynos::error::problem::IntoProblem;

    let untyped = StoreError::NotFound {
        id: 1,
        trace: String::new(),
    }
    .into_problem();
    assert_eq!(untyped.type_uri, "https://errors.example.com/not-found");

    let typed = StoreError::Conflict.into_problem();
    assert_eq!(typed.type_uri, "https://errors.example.com/email-taken");

    let shared = LookupError::TenantUnknown.into_problem();
    assert_eq!(shared.type_uri, "https://errors.example.com/tenant-unknown");
}

/// A `base` naming a `const` publishes what the same prefix written out does,
/// on the wire and in the description, and still borrows a `&'static str`
/// joined at compile time rather than allocating per response.
#[test]
fn a_base_naming_a_const_publishes_what_the_literal_does() {
    use kynos::error::problem::IntoProblem;
    use std::borrow::Cow;

    let joined = SharedLookupError::<u8>::TenantUnknown.into_problem();
    assert_eq!(joined.type_uri, "https://errors.example.com/tenant-unknown");
    assert!(matches!(joined.type_uri, Cow::Borrowed(_)));

    let typed = SharedLookupError::<u8>::UserUnknown(std::marker::PhantomData).into_problem();
    assert_eq!(typed.type_uri, "https://errors.example.com/user-unknown");

    assert_eq!(
        emitted_responses::<SharedLookupError<u8>>(),
        emitted_responses::<LookupError>()
    );
}

/// `base = default` publishes what the crate's `problem_base!` written out as
/// the `base` does, on the wire and in the description, still borrowed; and
/// `problem_type!` names the URI a variant of that slug publishes.
#[test]
fn a_default_base_publishes_what_the_crate_problem_base_does() {
    use kynos::error::problem::IntoProblem;
    use std::borrow::Cow;

    let joined = DefaultLookupError::<u8>::TenantUnknown.into_problem();
    assert_eq!(joined.type_uri, "https://errors.example.com/tenant-unknown");
    assert!(matches!(joined.type_uri, Cow::Borrowed(_)));
    assert_eq!(joined.type_uri, kynos::problem_type!("tenant-unknown"));

    let typed = DefaultLookupError::<u8>::UserUnknown(std::marker::PhantomData).into_problem();
    assert_eq!(typed.type_uri, "https://errors.example.com/user-unknown");

    assert_eq!(
        emitted_responses::<DefaultLookupError<u8>>(),
        emitted_responses::<LookupError>()
    );
}

/// A `slug` replaces the kebab-cased name under whichever `base` applies — a
/// literal, a `const` or the crate's default — so a failure shares another's
/// type URI without restating the prefix: on the wire, still borrowed, and in
/// the description, which is the one a literal `type` of that URI writes.
#[test]
fn a_slug_names_the_type_uri_under_base() {
    use kynos::error::problem::IntoProblem;
    use std::borrow::Cow;

    let joined = SluggedLookupError::Missing.into_problem();
    assert_eq!(joined.type_uri, "https://errors.example.com/user-unknown");
    assert!(matches!(joined.type_uri, Cow::Borrowed(_)));

    assert_eq!(
        SluggedStruct.into_problem().type_uri,
        "https://errors.example.com/user-unknown"
    );

    let defaulted = SluggedDefaultError::Conflict.into_problem();
    assert_eq!(defaulted.type_uri, kynos::problem_type!("user-unknown"));
    assert!(matches!(defaulted.type_uri, Cow::Borrowed(_)));

    assert_eq!(
        emitted_responses::<SluggedLookupError>(),
        emitted_responses::<LookupError>()
    );
}

/// A `base` forwarded through a `macro_rules!` fragment, literal, path or
/// `default`, is read as the one written directly.
#[test]
fn a_base_forwarded_through_a_macro_is_read_as_written() {
    use kynos::error::problem::IntoProblem;

    for problem in [
        ForwardedLiteralError::TenantUnknown.into_problem(),
        ForwardedConstError::TenantUnknown.into_problem(),
        ForwardedDefaultError::TenantUnknown.into_problem(),
    ] {
        assert_eq!(
            problem.type_uri,
            "https://errors.example.com/tenant-unknown"
        );
    }
}

/// A problem's `detail` is the error's `Display` sentence for that occurrence,
/// fields interpolated.
#[test]
fn a_derived_problems_detail_is_its_display_sentence() {
    use kynos::error::problem::IntoProblem;

    for (error, detail) in [
        (
            StoreError::NotFound {
                id: 7,
                trace: String::new(),
            },
            "no user with id 7",
        ),
        (StoreError::Conflict, "that email is already registered"),
    ] {
        assert_eq!(error.into_problem().detail.as_deref(), Some(detail));
    }

    assert_eq!(
        StoreUnavailable.into_problem().detail.as_deref(),
        Some("the store is unavailable")
    );
}

// --- A transparent variant answers as the error it holds ---------------------

/// A failure several operations share, declared once.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("`{field}` is not a valid value")]
#[problem(
    base = "https://errors.example.com/",
    status = 422,
    title = "Validation failed"
)]
struct ValidationFailed {
    #[problem(extension)]
    field: String,
}

/// Two shared groups beside failures of its own, one of which shares 404 with
/// `LookupError`, so a status is met from both sides. One group sits in a
/// tuple variant and one in a named field, which `#[error(transparent)]`
/// alone makes transparent.
#[derive(Debug, thiserror::Error, ApiError)]
enum PauseError {
    #[error(transparent)]
    #[problem(transparent)]
    Lookup(#[from] LookupError),

    #[error("the torrent is already paused")]
    #[problem(status = 409)]
    AlreadyPaused,

    #[error(transparent)]
    Invalid {
        #[from]
        source: ValidationFailed,
    },

    #[error("no profile with that name")]
    #[problem(
        status = 404,
        type = "https://errors.example.com/profile-unknown",
        title = "Profile unknown"
    )]
    ProfileUnknown,
}

/// Generic, so the `const` items joining the statuses are declared inside a
/// generic `impl`; and nothing but shared groups, so no status is its own. The
/// parameter is a `const` one because only that kind may go unused, and a
/// field naming any parameter is refused.
#[derive(Debug, thiserror::Error, ApiError)]
enum SharedOnly<const N: usize> {
    #[error(transparent)]
    #[problem(transparent)]
    Lookup(LookupError),

    #[error(transparent)]
    #[problem(transparent)]
    Invalid(ValidationFailed),
}

/// The statuses are the union of the held errors' and the enum's own, in
/// declaration order without repeats, and the `const`, `statuses()` and the
/// described responses agree on them.
#[test]
fn a_transparent_variant_contributes_its_statuses() {
    use kynos::{error::problem::IntoProblem, response::ShortCircuit};

    fn agree<T: IntoProblem + ShortCircuit>(expected: &[u16]) {
        assert_eq!(T::STATUSES, expected);
        let codes: Vec<u16> = T::statuses()
            .iter()
            .map(kynos::http::StatusCode::as_u16)
            .collect();
        assert_eq!(codes, expected);

        let responses = emitted_responses::<T>();
        let mut described: Vec<u16> = responses
            .as_object()
            .expect("responses serialize as an object")
            .keys()
            .map(|key| key.parse().expect("every key is a status"))
            .collect();
        described.sort_unstable();
        let mut declared = expected.to_vec();
        declared.sort_unstable();
        assert_eq!(described, declared, "{responses}");
    }

    agree::<PauseError>(&[404, 409, 422]);
    agree::<SharedOnly<0>>(&[404, 422]);
}

/// An enum declaring no status of its own describes exactly what the errors it
/// holds describe.
#[test]
fn a_transparent_only_enum_describes_what_it_holds() {
    let responses = emitted_responses::<SharedOnly<0>>();

    assert_eq!(
        responses["404"],
        emitted_responses::<LookupError>()["404"],
        "{responses}"
    );
    assert_eq!(
        responses["422"],
        emitted_responses::<ValidationFailed>()["422"],
        "{responses}"
    );
}

/// A message that is its field's, under a failure of its own: the status
/// beside `#[error(transparent)]` opts the variant out of transparency.
#[derive(Debug, thiserror::Error, ApiError)]
enum OptedOut {
    #[error(transparent)]
    #[problem(status = 503, title = "Store unavailable")]
    Store(#[from] std::io::Error),
}

/// `#[error(transparent)]` alone answers as the held error, exactly as the
/// explicit `#[problem(transparent)]` beside it does; with a status it answers
/// with that status, `detail` still the field's `Display`.
#[test]
fn error_transparent_answers_as_the_held_error_unless_a_status_opts_out() {
    use kynos::{error::problem::IntoProblem, response::ShortCircuit};

    let implied = serde_json::to_value(
        PauseError::from(ValidationFailed {
            field: "name".to_owned(),
        })
        .into_problem(),
    )
    .expect("a problem serializes");
    let held = serde_json::to_value(
        ValidationFailed {
            field: "name".to_owned(),
        }
        .into_problem(),
    )
    .expect("a problem serializes");
    assert_eq!(implied, held);

    assert_eq!(OptedOut::STATUSES, [503]);
    let opted =
        serde_json::to_value(OptedOut::from(std::io::Error::other("disk gone")).into_problem())
            .expect("a problem serializes");
    assert_eq!(
        opted,
        serde_json::json!({
            "type": "about:blank",
            "title": "Store unavailable",
            "status": 503,
            "detail": "disk gone",
        })
    );
}

/// Transparent whole, and no `thiserror`: each variant answers, and the enum
/// displays, as the error it holds. Generic, so its `Display` is implemented
/// inside a generic `impl`; one variant holds its error in a named field.
#[derive(Debug, ApiError)]
#[problem(transparent)]
enum SharedWhole<const N: usize> {
    Lookup(LookupError),
    Invalid { source: ValidationFailed },
}

/// Held errors alone, no enum `Display`: no failure of its own reads one for
/// `detail`, so the derive asks for none.
#[derive(Debug, ApiError)]
enum SharedUndisplayed {
    #[problem(transparent)]
    Lookup(LookupError),
}

/// A transparent enum's `Display`, problem and statuses are each its held
/// error's, and an enum of held errors alone compiles with no `Display`.
#[test]
fn a_transparent_enum_answers_and_displays_as_the_error_it_holds() {
    use kynos::{error::problem::IntoProblem, response::ShortCircuit};

    let invalid = || ValidationFailed {
        field: "name".to_owned(),
    };
    let whole = SharedWhole::<0>::Invalid { source: invalid() };
    assert_eq!(whole.to_string(), invalid().to_string());
    assert_eq!(
        SharedWhole::<0>::Lookup(LookupError::TenantUnknown).to_string(),
        "no tenant with that slug"
    );
    assert_eq!(
        serde_json::to_value(whole.into_problem()).expect("a problem serializes"),
        serde_json::to_value(invalid().into_problem()).expect("a problem serializes"),
    );
    assert_eq!(SharedWhole::<0>::STATUSES, SharedOnly::<0>::STATUSES);
    assert_eq!(SharedUndisplayed::STATUSES, LookupError::STATUSES);
}

/// A held error with a source of its own.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("the journal could not be written")]
#[problem(status = 503)]
struct JournalUnwritable(#[source] std::io::Error);

/// Transparent whole over a held error with a source and one without.
#[derive(Debug, ApiError)]
#[problem(transparent)]
enum SharedSourced {
    Journal(JournalUnwritable),
    Lookup(LookupError),
}

/// A transparent enum is an `Error` whose source is the held error's own,
/// not the held error, as `thiserror`'s `#[error(transparent)]` reads: the
/// enum is that error, so a chain walked from it never names it twice.
#[test]
fn a_transparent_enum_is_an_error_whose_source_is_the_held_error_s() {
    use std::error::Error;

    let sourced: Box<dyn Error> = Box::new(SharedSourced::Journal(JournalUnwritable(
        std::io::Error::other("disk gone"),
    )));
    assert_eq!(sourced.to_string(), "the journal could not be written");
    assert_eq!(
        sourced
            .source()
            .expect("the held error's source")
            .to_string(),
        "disk gone"
    );
    assert!(
        SharedSourced::Lookup(LookupError::TenantUnknown)
            .source()
            .is_none()
    );
}

/// `from` on a variant `#[error(transparent)]` makes transparent, beside a
/// failure of its own.
#[derive(Debug, thiserror::Error, ApiError)]
enum ConvertedPause {
    #[error(transparent)]
    #[problem(from)]
    Lookup(LookupError),

    #[error("the torrent is already paused")]
    #[problem(status = 409)]
    AlreadyPaused,
}

/// `from` on a transparent enum, every variant built from what it holds,
/// one through a named field, inside a generic `impl`.
#[derive(Debug, ApiError)]
#[problem(transparent, from)]
enum SharedFrom<const N: usize> {
    Lookup(LookupError),
    Invalid { source: ValidationFailed },
}

/// `from` on one transparent variant and not the other, without `thiserror`.
#[derive(Debug, ApiError)]
enum PartlyFrom {
    #[problem(transparent, from)]
    Lookup(LookupError),

    #[problem(transparent)]
    Invalid(ValidationFailed),
}

/// `?` carries a held error into each variant `from` builds, without
/// `thiserror`'s `#[from]`.
#[test]
fn from_builds_a_transparent_variant_from_the_error_it_holds() {
    fn lookup<E: From<LookupError>>() -> Result<(), E> {
        Err(LookupError::TenantUnknown)?;
        Ok(())
    }

    assert!(matches!(
        lookup::<ConvertedPause>(),
        Err(ConvertedPause::Lookup(LookupError::TenantUnknown))
    ));
    assert!(matches!(
        lookup::<SharedFrom<0>>(),
        Err(SharedFrom::Lookup(LookupError::TenantUnknown))
    ));
    assert!(matches!(
        lookup::<PartlyFrom>(),
        Err(PartlyFrom::Lookup(LookupError::TenantUnknown))
    ));
    assert!(matches!(
        SharedFrom::<0>::from(ValidationFailed {
            field: "name".to_owned(),
        }),
        SharedFrom::Invalid { source } if source.field == "name"
    ));
    assert!(matches!(
        PartlyFrom::Invalid(ValidationFailed {
            field: "name".to_owned()
        }),
        PartlyFrom::Invalid(_)
    ));
}

/// The failures every operation shares, a 500 and a 503, the one a store
/// failure answers with chosen by what failed.
#[derive(Debug, thiserror::Error, ApiError)]
enum ServerError {
    #[error("the server failed")]
    #[problem(status = 500, title = "Internal server error")]
    Internal,

    #[error("the store is unreachable")]
    #[problem(status = 503, title = "Service unavailable")]
    Unavailable,
}

/// What a store call fails with, converting into [`ServerError`] alone.
struct StoreFailure {
    outage: bool,
}

impl From<StoreFailure> for ServerError {
    fn from(failure: StoreFailure) -> Self {
        if failure.outage {
            Self::Unavailable
        } else {
            Self::Internal
        }
    }
}

/// `include` beside a `#[from]` sibling and a 500 of its own, which the
/// included 500 is unioned with.
#[derive(Debug, thiserror::Error, ApiError)]
enum RegisterError {
    #[error(transparent)]
    Lookup(#[from] LookupError),

    #[error("the name is taken")]
    #[problem(status = 409)]
    Conflict,

    #[error("the password could not be hashed")]
    #[problem(status = 500, title = "Hashing failed")]
    Hashing,

    #[error(transparent)]
    #[problem(include)]
    Server(ServerError),
}

/// `include` in a transparent enum, inside a generic `impl`.
#[derive(Debug, ApiError)]
#[problem(transparent)]
enum IncludedWhole<const N: usize> {
    Lookup(LookupError),
    #[problem(include)]
    Server {
        source: ServerError,
    },
}

/// `?` carries the shared enum, and every error converting into it, into the
/// variant `include` marks, which stays matchable; its statuses join the
/// enum's, a status met twice unioned, and its problem is the held one's.
#[test]
fn include_builds_a_variant_from_every_error_converting_into_the_shared_enum() {
    use kynos::{error::problem::IntoProblem, response::ShortCircuit};

    fn store<E: From<StoreFailure>>(outage: bool) -> Result<(), E> {
        Err(StoreFailure { outage })?;
        Ok(())
    }
    fn shared<E: From<ServerError>>() -> Result<(), E> {
        Err(ServerError::Internal)?;
        Ok(())
    }

    assert!(matches!(
        store::<RegisterError>(true),
        Err(RegisterError::Server(ServerError::Unavailable))
    ));
    assert!(matches!(
        store::<RegisterError>(false),
        Err(RegisterError::Server(ServerError::Internal))
    ));
    assert!(matches!(
        shared::<RegisterError>(),
        Err(RegisterError::Server(ServerError::Internal))
    ));
    assert!(matches!(
        RegisterError::from(LookupError::UserUnknown),
        RegisterError::Lookup(LookupError::UserUnknown)
    ));
    assert!(matches!(
        store::<IncludedWhole<0>>(true),
        Err(IncludedWhole::Server {
            source: ServerError::Unavailable
        })
    ));

    assert_eq!(RegisterError::STATUSES, [404, 409, 500, 503]);
    assert_eq!(IncludedWhole::<0>::STATUSES, [404, 500, 503]);
    let described = emitted_responses::<RegisterError>();
    let described = described
        .as_object()
        .expect("responses serialize as an object");
    assert!(
        ["404", "409", "500", "503"]
            .iter()
            .all(|status| described.contains_key(*status)),
        "{described:?}"
    );

    assert_eq!(
        RegisterError::from(StoreFailure { outage: true }).into_problem(),
        ServerError::Unavailable.into_problem()
    );
    assert_eq!(
        IncludedWhole::<0>::from(ServerError::Internal).to_string(),
        "the server failed"
    );
}

/// A shared enum that includes another.
#[derive(Debug, thiserror::Error, ApiError)]
enum EdgeError {
    #[error("the gateway timed out")]
    #[problem(status = 504)]
    TimedOut,

    #[error(transparent)]
    #[problem(include)]
    Server(ServerError),
}

/// `include` of a shared enum that includes another, beside a `#[from]` and a
/// `variant_of`.
#[derive(Debug, thiserror::Error, ApiError)]
enum IncludesNested {
    #[error(transparent)]
    Lookup(#[from] LookupError),

    #[error("the chunk was written concurrently")]
    #[problem(variant_of = ChunkRejection::Conflict)]
    Conflict,

    #[error(transparent)]
    #[problem(include)]
    Gateway(EdgeError),
}

/// A subset of the shared enum `IncludesNested` includes.
#[derive(Debug, ApiError)]
#[problem(subset_of = EdgeError)]
enum SharedSubset {
    TimedOut,
}

/// A subset keeping the variant `include` marks.
#[derive(Debug, ApiError)]
#[problem(subset_of = IncludesNested)]
enum IncludedSubset {
    Gateway(EdgeError),
}

/// Beside `include`, another enum's variant taken from the marked variant.
#[derive(Debug, thiserror::Error, ApiError)]
enum TakesIncluded {
    #[error("the gateway's answer is stale")]
    #[problem(status = 410)]
    Stale,

    #[error("the gateway failed")]
    #[problem(variant_of = IncludesNested::Gateway)]
    Gateway(EdgeError),
}

/// `include` of a foreign type, beside a local type's `From`.
#[derive(Debug, thiserror::Error, ApiError)]
enum IncludesForeign {
    #[error(transparent)]
    Lookup(#[from] LookupError),

    #[error(transparent)]
    #[problem(include)]
    Auth(kynos::error::rejection::AuthRejection),
}

/// `include` of a shared enum whose own holds a foreign type, beside a local
/// type's `From`.
#[derive(Debug, thiserror::Error, ApiError)]
enum IncludesNestedForeign {
    #[error("the store failed")]
    #[problem(status = 500)]
    Store,

    #[error(transparent)]
    #[problem(include)]
    Shared(IncludesForeign),
}

impl From<StoreFailure> for IncludesNestedForeign {
    fn from(_: StoreFailure) -> Self {
        Self::Store
    }
}

/// `include` of the crate's own shared enum, beside a foreign type's `From`.
#[derive(Debug, thiserror::Error, ApiError)]
enum IncludesBesideForeign {
    #[error("the upload broke off")]
    #[problem(status = 400)]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    #[problem(include)]
    Server(ServerError),
}

/// `?` carries an error through each `include` nested in a shared enum, a
/// subset of that enum among them, whether the innermost holds a type of the
/// crate's own or a foreign one; every status on the way is declared once.
#[test]
fn include_composes_with_a_nested_include_a_foreign_type_a_subset_and_a_variant_of() {
    use kynos::{
        error::{problem::IntoProblem, rejection::AuthRejection},
        response::ShortCircuit,
    };

    fn carry<S, E: From<S>>(source: S) -> Result<(), E> {
        Err(source)?;
        Ok(())
    }

    assert!(matches!(
        carry(StoreFailure { outage: true }),
        Err(IncludesNested::Gateway(EdgeError::Server(
            ServerError::Unavailable
        )))
    ));
    assert!(matches!(
        carry(SharedSubset::TimedOut),
        Err(IncludesNested::Gateway(EdgeError::TimedOut))
    ));
    assert!(matches!(
        carry(IncludedSubset::Gateway(EdgeError::TimedOut)),
        Err(IncludesNested::Gateway(EdgeError::TimedOut))
    ));
    assert!(matches!(
        carry(LookupError::UserUnknown),
        Err(IncludesNested::Lookup(LookupError::UserUnknown))
    ));
    assert!(matches!(
        IncludesNested::try_from(ChunkRejection::Conflict),
        Ok(IncludesNested::Conflict)
    ));
    assert!(matches!(
        TakesIncluded::try_from(IncludesNested::from(EdgeError::TimedOut)),
        Ok(TakesIncluded::Gateway(EdgeError::TimedOut))
    ));

    assert_eq!(IncludesNested::STATUSES, [404, 409, 504, 500, 503]);
    assert_eq!(IncludedSubset::STATUSES, EdgeError::STATUSES);
    assert_eq!(TakesIncluded::STATUSES, [410, 504, 500, 503]);
    assert_eq!(
        IncludedSubset::Gateway(EdgeError::TimedOut).into_problem(),
        EdgeError::TimedOut.into_problem()
    );

    assert!(matches!(
        carry(AuthRejection::forbidden()),
        Err(IncludesForeign::Auth(AuthRejection::Forbidden { .. }))
    ));
    assert!(matches!(
        carry(AuthRejection::forbidden()),
        Err(IncludesNestedForeign::Shared(IncludesForeign::Auth(
            AuthRejection::Forbidden { .. }
        )))
    ));
    assert!(matches!(
        carry(StoreFailure { outage: true }),
        Err(IncludesNestedForeign::Store)
    ));
    assert!(matches!(
        carry(StoreFailure { outage: true }),
        Err(IncludesBesideForeign::Server(ServerError::Unavailable))
    ));
    assert!(matches!(
        carry(std::io::Error::other("reset")),
        Err(IncludesBesideForeign::Io(_))
    ));
}

/// The wider enum `subset_of` cases narrow: an extension member, a status two
/// variants share, a header group on one of two variants sharing a status,
/// and a transparent variant whose 404 joins one of its own.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum ChunkRejection {
    #[error("no chunk {id}")]
    #[problem(status = 404, title = "Chunk unknown")]
    NotFound {
        #[problem(extension)]
        id: u64,
    },

    #[error("the chunk was written concurrently")]
    #[problem(status = 409, title = "Chunk conflict")]
    Conflict,

    #[error("the range overlaps chunk {0}")]
    #[problem(status = 409, title = "Range conflict")]
    RangeConflict(u64),

    #[error("chunks are unavailable")]
    #[problem(status = 503)]
    Unavailable(#[problem(headers)] RetryAfter),

    #[error("the chunk store is draining")]
    #[problem(status = 503, title = "Draining")]
    Draining,

    #[error(transparent)]
    #[problem(transparent)]
    Lookup(LookupError),
}

/// What a `HEAD` answers: every status but 409. No `Display`, since the
/// problem's `detail` is the wider enum's.
#[derive(Debug, ApiError)]
#[problem(subset_of = ChunkRejection)]
enum HeadRejection {
    NotFound { id: u64 },
    Unavailable(RetryAfter),
    Lookup(LookupError),
}

/// One of the two variants sharing 409.
#[derive(Debug, ApiError)]
#[problem(subset_of = ChunkRejection)]
enum ConflictSubset {
    Conflict,
}

/// A generic wider enum outside the module its subset is declared in.
mod generic_wide {
    use kynos::ApiError;

    #[derive(Debug, thiserror::Error, ApiError)]
    pub(crate) enum Wide<T: std::fmt::Debug> {
        #[error("the chunk is gone")]
        #[problem(status = 410)]
        Gone(std::marker::PhantomData<T>),

        #[error("the chunk is locked")]
        #[problem(status = 423)]
        Locked,
    }
}

/// A subset of a generic wider enum named through a module path, which the
/// conversion names its variants through in turbofish form.
#[derive(Debug, ApiError)]
#[problem(subset_of = generic_wide::Wide<u32>)]
enum GoneSubset {
    Gone(std::marker::PhantomData<u32>),
}

/// A subset naming its wider enum as a parenthesized type, not a path, which
/// the conversion names its variants through as `Self`. The parentheses reach
/// the generated `impl` headers, hence the module-wide `allow`.
#[allow(unused_parens)]
mod parenthesized {
    use kynos::ApiError;

    use super::ChunkRejection;

    #[derive(Debug, ApiError)]
    #[problem(subset_of = (ChunkRejection))]
    pub(crate) enum ParenthesizedSubset {
        Conflict,
    }
}

use parenthesized::ParenthesizedSubset;

/// The one of the two variants sharing 503 that sends no header group.
#[derive(Debug, ApiError)]
#[problem(subset_of = ChunkRejection)]
enum DrainingSubset {
    Draining,
}

/// A subset of a subset.
#[derive(Debug, ApiError)]
#[problem(subset_of = HeadRejection)]
enum MissingChunk {
    NotFound { id: u64 },
}

/// Every variant, in another order.
#[derive(Debug, ApiError)]
#[problem(subset_of = ChunkRejection)]
enum EveryChunkRejection {
    Lookup(LookupError),
    Draining,
    Unavailable(RetryAfter),
    RangeConflict(u64),
    Conflict,
    NotFound { id: u64 },
}

/// `ChunkRejection`'s `Conflict` and `NotFound` declared without the rest, as
/// the references a subset holding one of them is described against.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum ChunkAlone {
    #[error("the chunk was written concurrently")]
    #[problem(status = 409, title = "Chunk conflict")]
    Conflict,
}

#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum NotFoundAlone {
    #[error("no chunk {id}")]
    #[problem(status = 404, title = "Chunk unknown")]
    NotFound {
        #[problem(extension)]
        id: u64,
    },
}

/// A subset answers as the wider enum's variant it converts into: status,
/// type, title, `detail` from the wider `Display`, extension members, header
/// group, and a transparent variant's held error.
#[tokio::test]
async fn a_subset_answers_as_the_wider_variant() {
    use kynos::error::problem::IntoProblem;

    async fn same(subset: HeadRejection, wide: ChunkRejection) {
        let subset = answered(subset.into_response()).await;
        let wide = answered(wide.into_response()).await;
        assert_eq!(subset.status, wide.status);
        assert_eq!(subset.headers, wide.headers);
        assert_eq!(subset.body, wide.body);
    }

    same(
        HeadRejection::NotFound { id: 7 },
        ChunkRejection::NotFound { id: 7 },
    )
    .await;
    same(
        HeadRejection::Unavailable(RetryAfter { retry_after: 9 }),
        ChunkRejection::Unavailable(RetryAfter { retry_after: 9 }),
    )
    .await;
    same(
        HeadRejection::Lookup(LookupError::UserUnknown),
        ChunkRejection::Lookup(LookupError::UserUnknown),
    )
    .await;

    let problem = serde_json::to_value(HeadRejection::NotFound { id: 7 }.into_problem())
        .expect("a problem serializes");
    assert_eq!(
        problem,
        serde_json::json!({
            "type": "https://errors.example.com/not-found",
            "title": "Chunk unknown",
            "status": 404,
            "detail": "no chunk 7",
            "id": 7,
        })
    );
    assert_eq!(
        retry_after(&HeadRejection::Unavailable(RetryAfter { retry_after: 9 }).into_response()),
        (503, Some("9".to_owned()))
    );
}

/// A subset declares the statuses its variants answer with and no other, in
/// its declaration order without repeats, and describes each as the wider
/// enum does where it holds every variant answering with it, as it holds the
/// 404's.
#[test]
fn a_subset_declares_only_what_its_variants_answer_with() {
    use kynos::{error::problem::IntoProblem, response::ShortCircuit};

    assert_eq!(HeadRejection::STATUSES, &[404, 503]);
    let codes: Vec<u16> = HeadRejection::statuses()
        .iter()
        .map(kynos::http::StatusCode::as_u16)
        .collect();
    assert_eq!(codes, [404, 503]);

    let subset = emitted_responses::<HeadRejection>();
    let wide = emitted_responses::<ChunkRejection>();
    let described: Vec<&String> = subset
        .as_object()
        .expect("responses serialize as an object")
        .keys()
        .collect();
    assert_eq!(described, ["404", "503"], "{subset}");
    assert_eq!(subset["404"], wide["404"], "{subset}");
}

/// A header group only some of a status's wider variants send is declared by
/// the ones a subset keeps: required where every kept variant sends it, and
/// not declared where none does.
#[test]
fn a_subset_declares_a_shared_status_header_by_the_variants_it_holds() {
    let wide = emitted_responses::<ChunkRejection>();
    assert_eq!(
        wide["503"]["headers"],
        retry_after_declared(false),
        "{wide}"
    );

    let sending = emitted_responses::<HeadRejection>();
    assert_eq!(
        sending["503"]["headers"],
        retry_after_declared(true),
        "{sending}"
    );

    let silent = emitted_responses::<DrainingSubset>();
    assert!(silent["503"].is_object(), "{silent}");
    assert_eq!(silent["503"].get("headers"), None, "{silent}");
}

/// A status two wider variants share, or one a held error joins, is described
/// by the variants a subset holds, as those variants declared alone are; a
/// subset of a subset included.
#[test]
fn a_subset_describes_a_shared_status_by_the_variants_it_holds() {
    use kynos::response::ShortCircuit;

    let wide = emitted_responses::<ChunkRejection>();

    let conflict = emitted_responses::<ConflictSubset>();
    assert_eq!(conflict, emitted_responses::<ChunkAlone>());
    assert_ne!(conflict["409"], wide["409"]);

    let missing = emitted_responses::<MissingChunk>();
    assert_eq!(MissingChunk::STATUSES, &[404]);
    assert_eq!(missing, emitted_responses::<NotFoundAlone>());
    assert_ne!(missing["404"], wide["404"]);
}

/// A subset holding every variant is described as the wider enum is, whatever
/// order it lists them in.
#[test]
fn a_subset_of_every_variant_is_the_wider_enum() {
    use kynos::response::ShortCircuit;

    assert_eq!(
        emitted_responses::<EveryChunkRejection>(),
        emitted_responses::<ChunkRejection>()
    );
    let mut every = EveryChunkRejection::STATUSES.to_vec();
    every.sort_unstable();
    let mut wide = ChunkRejection::STATUSES.to_vec();
    wide.sort_unstable();
    assert_eq!(every, wide);
}

/// The conversion moves each variant's fields into the wider variant of its
/// name, and a subset of a subset converts into the subset.
#[test]
fn a_subset_converts_into_the_wider_enum() {
    assert!(matches!(
        ChunkRejection::from(HeadRejection::NotFound { id: 3 }),
        ChunkRejection::NotFound { id: 3 }
    ));
    assert!(matches!(
        ChunkRejection::from(EveryChunkRejection::RangeConflict(4)),
        ChunkRejection::RangeConflict(4)
    ));
    assert!(matches!(
        ChunkRejection::from(ConflictSubset::Conflict),
        ChunkRejection::Conflict
    ));
    assert!(matches!(
        HeadRejection::from(MissingChunk::NotFound { id: 5 }),
        HeadRejection::NotFound { id: 5 }
    ));
}

/// A wider enum named by a generic path in another module, or by a type that
/// is not a path, converts and is described as one named by a plain path.
#[test]
fn a_subset_names_a_generic_or_parenthesized_wider_enum() {
    use kynos::response::ShortCircuit;

    assert!(matches!(
        generic_wide::Wide::<u32>::from(GoneSubset::Gone(std::marker::PhantomData)),
        generic_wide::Wide::Gone(_)
    ));
    assert_eq!(GoneSubset::STATUSES, &[410]);
    let gone = emitted_responses::<GoneSubset>();
    let described: Vec<&String> = gone
        .as_object()
        .expect("responses serialize as an object")
        .keys()
        .collect();
    assert_eq!(described, ["410"], "{gone}");
    assert_eq!(
        gone["410"],
        emitted_responses::<generic_wide::Wide<u32>>()["410"]
    );

    assert!(matches!(
        ChunkRejection::from(ParenthesizedSubset::Conflict),
        ChunkRejection::Conflict
    ));
    assert_eq!(ParenthesizedSubset::STATUSES, &[409]);
    assert_eq!(
        emitted_responses::<ParenthesizedSubset>(),
        emitted_responses::<ConflictSubset>()
    );
}

/// A second wider enum sharing two of `ChunkRejection`'s variants, each with
/// the same statuses, and failing a way of its own.
#[derive(Debug, thiserror::Error, ApiError)]
enum PutChunkRejection {
    #[error("no chunk {id}")]
    #[problem(status = 404, title = "Chunk unknown")]
    NotFound {
        #[problem(extension)]
        id: u64,
    },

    #[error("chunks are unavailable")]
    #[problem(status = 503)]
    Unavailable(#[problem(headers)] RetryAfter),

    #[error("the chunk is too large")]
    #[problem(status = 413)]
    TooLarge,
}

/// A helper's failure shared by two operations' enums: a subset of both.
#[derive(Debug, ApiError)]
#[problem(subset_of = (ChunkRejection, PutChunkRejection))]
enum SharedChunkLookup {
    NotFound { id: u64 },
    Unavailable(RetryAfter),
}

/// A subset of several enums converts into each, and answers, declares and
/// is described as the first it names.
#[test]
fn a_subset_of_several_enums_converts_into_each_and_answers_as_the_first() {
    use kynos::{error::problem::IntoProblem, response::ShortCircuit};

    assert!(matches!(
        ChunkRejection::from(SharedChunkLookup::NotFound { id: 3 }),
        ChunkRejection::NotFound { id: 3 }
    ));
    assert!(matches!(
        PutChunkRejection::from(SharedChunkLookup::NotFound { id: 3 }),
        PutChunkRejection::NotFound { id: 3 }
    ));
    assert!(matches!(
        PutChunkRejection::from(SharedChunkLookup::Unavailable(RetryAfter {
            retry_after: 9
        })),
        PutChunkRejection::Unavailable(RetryAfter { retry_after: 9 })
    ));

    assert_eq!(SharedChunkLookup::STATUSES, &[404, 503]);
    assert_eq!(
        serde_json::to_value(SharedChunkLookup::NotFound { id: 3 }.into_problem())
            .expect("a problem serializes"),
        serde_json::to_value(ChunkRejection::NotFound { id: 3 }.into_problem())
            .expect("a problem serializes"),
    );
    assert_eq!(
        emitted_responses::<SharedChunkLookup>()["404"],
        emitted_responses::<NotFoundAlone>()["404"]
    );
}

/// Two of `ChunkRejection`'s variants, one under a name of its own, one of
/// a generic wider enum's named by a turbofish path, and a failure of its own.
#[derive(Debug, thiserror::Error, ApiError)]
enum ChunkOrQuota {
    #[error("the chunk is missing")]
    #[problem(variant_of = ChunkRejection::NotFound)]
    Missing { id: u64 },

    #[error("the store is busy")]
    #[problem(variant_of = ChunkRejection::Unavailable)]
    Busy(RetryAfter),

    #[error("the chunk is gone")]
    #[problem(variant_of = generic_wide::Wide::<u32>::Gone)]
    Gone(std::marker::PhantomData<u32>),

    #[error("the store is over quota")]
    #[problem(status = 507)]
    OverQuota,
}

/// A `variant_of` variant answers as the wider variant it builds from its
/// fields — status, type, title, the wider `Display` as `detail`, extension
/// members and header group — beside the enum's own failure, and is described
/// as the wider enum describes that variant alone.
#[tokio::test]
async fn a_variant_of_variant_answers_and_is_described_as_the_wider_variant() {
    use kynos::response::ShortCircuit;

    async fn same(narrow: ChunkOrQuota, wide: ChunkRejection) {
        let narrow = answered(narrow.into_response()).await;
        let wide = answered(wide.into_response()).await;
        assert_eq!(narrow.status, wide.status);
        assert_eq!(narrow.headers, wide.headers);
        assert_eq!(narrow.body, wide.body);
    }

    same(
        ChunkOrQuota::Missing { id: 7 },
        ChunkRejection::NotFound { id: 7 },
    )
    .await;
    same(
        ChunkOrQuota::Busy(RetryAfter { retry_after: 9 }),
        ChunkRejection::Unavailable(RetryAfter { retry_after: 9 }),
    )
    .await;

    assert_eq!(ChunkOrQuota::STATUSES, &[404, 503, 410, 507]);
    let responses = emitted_responses::<ChunkOrQuota>();
    assert_eq!(
        responses["404"],
        emitted_responses::<MissingChunk>()["404"],
        "{responses}"
    );
    assert_eq!(
        responses["410"],
        emitted_responses::<GoneSubset>()["410"],
        "{responses}"
    );
    // `Draining` shares 503 with `Unavailable` and is not taken, so 503 is
    // described as `Unavailable` declares it alone, as a subset holding only
    // it would describe it.
    assert_eq!(
        responses["503"],
        emitted_responses::<UnavailableSubset>()["503"],
        "{responses}"
    );
}

/// Only `ChunkRejection`'s `Unavailable`, the reference the 503 above is
/// described against.
#[derive(Debug, ApiError)]
#[problem(subset_of = ChunkRejection)]
enum UnavailableSubset {
    Unavailable(RetryAfter),
}

/// Each wider enum a variant is taken from converts back: a wider value of a
/// taken variant into it, fields moved by name or position, and any other
/// wider value handed back unchanged as the error.
#[test]
fn a_variant_of_variant_converts_back_from_the_wider_enum() {
    assert!(matches!(
        ChunkOrQuota::try_from(ChunkRejection::NotFound { id: 3 }),
        Ok(ChunkOrQuota::Missing { id: 3 })
    ));
    assert!(matches!(
        ChunkOrQuota::try_from(ChunkRejection::Unavailable(RetryAfter { retry_after: 4 })),
        Ok(ChunkOrQuota::Busy(RetryAfter { retry_after: 4 }))
    ));
    assert!(matches!(
        ChunkOrQuota::try_from(ChunkRejection::RangeConflict(5)),
        Err(ChunkRejection::RangeConflict(5))
    ));
    assert!(matches!(
        ChunkOrQuota::try_from(generic_wide::Wide::<u32>::Gone(std::marker::PhantomData)),
        Ok(ChunkOrQuota::Gone(_))
    ));
    assert!(matches!(
        ChunkOrQuota::try_from(generic_wide::Wide::<u32>::Locked),
        Err(generic_wide::Wide::Locked)
    ));
}

/// An interceptor's answer that is one of Kynos' refusals or the
/// application's own failure. The refusals implement no `Display`, so each
/// variant names its own message.
#[derive(Debug, thiserror::Error, ApiError)]
enum UploadRefused {
    #[error("the upload is too large")]
    #[problem(transparent)]
    TooLarge(kynos::middleware::limits::body_size::BodySizeExceeded),

    #[error("the uploader is rate limited")]
    #[problem(transparent)]
    Throttled(kynos::middleware::rate_limit::refusal::RateLimited),

    #[error("the upload did not finish within {0:?}")]
    #[problem(status = 408, title = "Upload timed out")]
    TooSlow(std::time::Duration),
}

/// A transparent variant holds a refusal Kynos ships: it claims and describes
/// the refusal's status, answers with the refusal's problem, and still sends
/// the headers only the refusal's `into_response` writes.
#[tokio::test]
async fn a_transparent_variant_holds_a_refusal_kynos_ships() {
    use std::time::Duration;

    use kynos::{
        error::problem::IntoProblem,
        middleware::{limits::body_size::BodySizeExceeded, rate_limit::refusal::RateLimited},
        response::ShortCircuit,
    };

    assert_eq!(UploadRefused::STATUSES, &[413, 429, 408]);

    let responses = emitted_responses::<UploadRefused>();
    assert_eq!(
        responses["413"],
        emitted_responses::<BodySizeExceeded>()["413"],
        "{responses}"
    );
    assert_eq!(
        responses["429"],
        emitted_responses::<RateLimited>()["429"],
        "{responses}"
    );

    let throttled = || UploadRefused::Throttled(RateLimited::new(Duration::from_secs(7), 10));
    let Answered {
        status,
        headers,
        body,
    } = answered(throttled().into_response()).await;

    assert_eq!(status, 429);
    assert_eq!(headers["retry-after"], "7");
    assert_eq!(headers["x-ratelimit-limit"], "10");
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(
        body,
        serde_json::to_value(throttled().into_problem()).expect("a problem serializes")
    );
    assert_eq!(body["detail"], "the client has exceeded its request rate");

    let too_large = UploadRefused::TooLarge(BodySizeExceeded::new(64)).into_problem();
    assert_eq!(
        serde_json::to_value(too_large).expect("a problem serializes")["detail"],
        "the request body exceeds 64 bytes"
    );
}

/// A transparent variant's problem is the held error's, `detail` and extension
/// members included, and `#[from]` reaches it.
#[test]
fn a_transparent_variant_answers_as_the_error_it_holds() {
    use kynos::error::problem::IntoProblem;

    let invalid = || ValidationFailed {
        field: "name".to_owned(),
    };

    assert_eq!(
        PauseError::from(LookupError::TenantUnknown).into_problem(),
        LookupError::TenantUnknown.into_problem()
    );
    assert_eq!(
        PauseError::from(invalid()).into_problem(),
        invalid().into_problem()
    );
    assert_eq!(
        SharedOnly::<0>::Invalid(invalid()).into_problem(),
        invalid().into_problem()
    );
    assert_eq!(
        SharedOnly::<0>::Lookup(LookupError::UserUnknown).into_problem(),
        LookupError::UserUnknown.into_problem()
    );

    let own = PauseError::AlreadyPaused.into_problem();
    assert_eq!(own.status, 409);
    assert_eq!(own.detail.as_deref(), Some("the torrent is already paused"));
}

/// A transparent variant's response is the held error's, through a tuple field
/// and a named one, in an enum declaring failures of its own and in one
/// declaring none; a failure the enum declares still answers with its own
/// `Display` as `detail`.
#[tokio::test]
async fn a_transparent_variant_responds_as_the_error_it_holds() {
    let invalid = || ValidationFailed {
        field: "name".to_owned(),
    };

    for (error, held) in [
        (
            PauseError::from(LookupError::TenantUnknown).into_response(),
            LookupError::TenantUnknown.into_response(),
        ),
        (
            PauseError::from(invalid()).into_response(),
            invalid().into_response(),
        ),
        (
            SharedOnly::<0>::Lookup(LookupError::UserUnknown).into_response(),
            LookupError::UserUnknown.into_response(),
        ),
        (
            SharedOnly::<0>::Invalid(invalid()).into_response(),
            invalid().into_response(),
        ),
    ] {
        let (error, held) = (answered(error).await, answered(held).await);
        assert_eq!(error.status, held.status);
        assert_eq!(error.headers, held.headers);
        assert_eq!(error.body, held.body);
    }

    let own = answered(PauseError::ProfileUnknown.into_response()).await;
    assert_eq!(own.status, 404);
    let body: serde_json::Value = serde_json::from_slice(&own.body).expect("a JSON body");
    assert_eq!(
        body,
        serde_json::json!({
            "type": "https://errors.example.com/profile-unknown",
            "title": "Profile unknown",
            "status": 404,
            "detail": "no profile with that name",
        })
    );
}

/// A status met both in the enum and in a held error is one response naming
/// every type that reaches it: the enum's own first, then the held error's.
#[test]
fn a_status_shared_with_a_transparent_variant_publishes_both_sides() {
    let responses = emitted_responses::<PauseError>();
    let schema = declared_problem(&responses, "404");
    let published: Vec<&serde_json::Value> = schema["oneOf"]
        .as_array()
        .unwrap_or_else(|| panic!("a shared status is a `oneOf`: {schema}"))
        .iter()
        .map(|branch| &branch["allOf"][1]["properties"]["type"]["const"])
        .collect();

    assert_eq!(
        published,
        vec![
            &serde_json::json!("https://errors.example.com/profile-unknown"),
            &serde_json::json!("https://errors.example.com/user-unknown"),
            &serde_json::json!("https://errors.example.com/tenant-unknown"),
        ],
        "{schema}"
    );
    assert_eq!(
        responses["404"]["description"],
        serde_json::json!("Profile unknown; User unknown; Tenant unknown"),
        "{responses}"
    );
    assert_eq!(
        responses["422"],
        emitted_responses::<ValidationFailed>()["422"],
        "{responses}"
    );
}

// --- A failure sends and declares its own header group ---------------------
//
// `#[problem(headers)]` puts a header group on the one failure that sends it:
// written onto that failure's response, and declared under its status alone,
// required only where every failure answering with that status sends it.

/// The field a throttled client waits on.
#[derive(Debug, HeaderParams)]
struct RetryAfter {
    #[header(rename = "Retry-After")]
    retry_after: u64,
}

/// One status two failures share, only one sending the group; one status no
/// failure sends it on; and one status reached only by a tuple variant that
/// sends it.
#[derive(Debug, thiserror::Error, ApiError)]
enum SessionError {
    #[error("too many sessions; retry in {}s", retry.retry_after)]
    #[problem(status = 429, title = "Too many sessions")]
    Throttled {
        #[problem(headers)]
        retry: RetryAfter,
    },

    #[error("the session queue is full")]
    #[problem(status = 429, title = "Queue full")]
    QueueFull,

    #[error("that session already exists")]
    #[problem(status = 409)]
    Exists,

    #[error("sessions are paused")]
    #[problem(status = 503)]
    Paused(#[problem(headers)] RetryAfter),
}

/// A struct sending a group beside an extension member.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("over the limit of {limit}")]
#[problem(status = 429)]
struct OverLimit {
    #[problem(extension)]
    limit: u32,
    #[problem(headers)]
    retry: RetryAfter,
}

/// A transparent variant over an error whose failure sends a group.
#[derive(Debug, thiserror::Error, ApiError)]
enum LoginError {
    #[error(transparent)]
    #[problem(transparent)]
    Session(#[from] SessionError),

    #[error("the credentials are malformed")]
    #[problem(status = 400)]
    Malformed,
}

/// Statuses met both here and in the held `SessionError`: 503 sent with the
/// group on both sides, 429 sent with it there and without it here.
#[derive(Debug, thiserror::Error, ApiError)]
enum GatewayError {
    #[error(transparent)]
    #[problem(transparent)]
    Session(SessionError),

    #[error("the gateway is shedding load")]
    #[problem(status = 503)]
    Shedding(#[problem(headers)] RetryAfter),

    #[error("the gateway is rate limited upstream")]
    #[problem(status = 429)]
    Upstream,
}

/// Statuses where one side requires the group and the other sends none: 503,
/// which every held failure sends it on and this one does not, and 409, which
/// this failure sends it on and no held one does.
#[derive(Debug, thiserror::Error, ApiError)]
enum RelayError {
    #[error(transparent)]
    #[problem(transparent)]
    Session(SessionError),

    #[error("the relay is down")]
    #[problem(status = 503)]
    Down,

    #[error("the relay is busy with that session")]
    #[problem(status = 409)]
    Busy(#[problem(headers)] RetryAfter),
}

/// The `Retry-After` a response carries, if any.
fn retry_after(response: &kynos::http::Response) -> (u16, Option<String>) {
    let status = response.status().as_u16();
    let field = response
        .headers()
        .get("retry-after")
        .map(|value| value.to_str().expect("an ASCII field").to_owned());
    (status, field)
}

/// The failure holding the group sends it, on its problem, and no other
/// failure does.
#[tokio::test]
async fn a_failure_sends_its_header_group_on_its_problem() {
    let throttled = || SessionError::Throttled {
        retry: RetryAfter { retry_after: 7 },
    };
    let Answered {
        status,
        headers,
        body,
    } = answered(throttled().into_response()).await;

    assert_eq!(status, 429);
    assert_eq!(headers["retry-after"], "7");
    assert_eq!(
        headers[kynos::http::header::CONTENT_TYPE],
        "application/problem+json"
    );
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    let problem = {
        use kynos::error::problem::IntoProblem;
        serde_json::to_value(throttled().into_problem()).expect("a problem serializes")
    };
    assert_eq!(body, problem);
    assert_eq!(body["detail"], "too many sessions; retry in 7s");

    assert_eq!(
        retry_after(&SessionError::QueueFull.into_response()),
        (429, None)
    );
    assert_eq!(
        retry_after(&SessionError::Exists.into_response()),
        (409, None)
    );
    assert_eq!(
        retry_after(&SessionError::Paused(RetryAfter { retry_after: 30 }).into_response()),
        (503, Some("30".to_owned()))
    );
}

/// A struct sends its group beside the extension members it publishes.
#[tokio::test]
async fn a_struct_sends_its_header_group_beside_its_extensions() {
    let error = OverLimit {
        limit: 10,
        retry: RetryAfter { retry_after: 2 },
    };
    let Answered {
        status,
        headers,
        body,
    } = answered(error.into_response()).await;

    assert_eq!(status, 429);
    assert_eq!(headers["retry-after"], "2");
    let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(
        body,
        serde_json::json!({
            "type": "about:blank",
            "title": "Too Many Requests",
            "status": 429,
            "detail": "over the limit of 10",
            "limit": 10,
        })
    );
}

/// A failure sending a group whose field renders as text.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("the session is held elsewhere")]
#[problem(status = 409)]
struct Held {
    #[problem(headers)]
    trace: Hardened,
}

/// A failure whose group refuses to encode answers 500, as `WithHeaders`
/// does, rather than its own status without a field that status declares.
#[test]
fn a_failure_whose_header_group_refuses_to_encode_answers_500() {
    let response = Held {
        trace: Hardened {
            nosniff: (),
            no_store: None,
            request_id: "a\nb".to_owned(),
        },
    }
    .into_response();

    assert_eq!(response.status(), 500);
    assert_eq!(response.headers().get("x-request-id"), None);
}

/// A group is declared under the status of the failure sending it and no
/// other, required only where every failure answering with it sends it.
#[test]
fn a_header_group_is_declared_under_its_failures_status_alone() {
    let responses = emitted_responses::<SessionError>();

    assert_eq!(responses["409"].get("headers"), None, "{responses}");
    assert_eq!(
        responses["503"]["headers"],
        retry_after_declared(true),
        "{responses}"
    );
    assert_eq!(
        responses["429"]["headers"],
        retry_after_declared(false),
        "{responses}"
    );

    let alone = emitted_responses::<OverLimit>();
    assert_eq!(
        alone["429"]["headers"],
        retry_after_declared(true),
        "{alone}"
    );
}

/// The `headers` a response declares for `RetryAfter`, required or not.
fn retry_after_declared(required: bool) -> serde_json::Value {
    let mut header = serde_json::json!({"schema": emitted::<u64>()});
    if required {
        header["required"] = serde_json::json!(true);
    }
    serde_json::json!({"Retry-After": header})
}

/// A transparent variant answers as its field answers, header group included,
/// and declares it where the held error does.
#[test]
fn a_transparent_variant_sends_the_headers_of_the_error_it_holds() {
    let error = LoginError::from(SessionError::Throttled {
        retry: RetryAfter { retry_after: 5 },
    });
    assert_eq!(
        retry_after(&error.into_response()),
        (429, Some("5".to_owned()))
    );
    assert_eq!(
        retry_after(&LoginError::Malformed.into_response()),
        (400, None)
    );

    let responses = emitted_responses::<LoginError>();
    assert_eq!(
        responses["429"],
        emitted_responses::<SessionError>()["429"],
        "{responses}"
    );
    assert_eq!(responses["400"].get("headers"), None, "{responses}");
}

/// A status met both in the enum and in a held error declares every group
/// either side sends there, required only where both require it.
#[test]
fn a_status_shared_with_a_transparent_variant_declares_both_sides_headers() {
    let responses = emitted_responses::<GatewayError>();

    assert_eq!(
        responses["503"]["headers"],
        retry_after_declared(true),
        "{responses}"
    );
    assert_eq!(
        responses["429"]["headers"],
        retry_after_declared(false),
        "{responses}"
    );

    // One side requiring the group and the other sending none requires
    // nothing, whichever side the requiring one is.
    let relayed = emitted_responses::<RelayError>();
    for status in ["503", "409"] {
        assert_eq!(
            relayed[status]["headers"],
            retry_after_declared(false),
            "{status}: {relayed}"
        );
    }
}

// --- A failure sends and declares `Retry-After` from a delay ----------------
//
// `#[problem(retry_after)]` on a `Duration` sends and declares what
// `RetryAfter` does, alone or beside a group; on an `Option<Duration>`, only
// when it holds one, and required nowhere.

/// A group naming another field, sent beside a delay.
#[derive(Debug, HeaderParams)]
struct QueuePolicy {
    #[header(rename = "RateLimit-Policy")]
    policy: String,
}

/// One status every failure sends a delay on, and one some do: from an
/// `Option`, from a tuple field, and beside a group.
#[derive(Debug, thiserror::Error, ApiError)]
enum LoginThrottle {
    #[error("too many login attempts")]
    #[problem(status = 429, title = "Too many login attempts")]
    Throttled {
        #[problem(retry_after)]
        wait: std::time::Duration,
    },

    #[error("logins are paused")]
    #[problem(status = 503)]
    Paused(#[problem(retry_after)] Option<std::time::Duration>),

    #[error("the login queue is full")]
    #[problem(status = 503)]
    Full {
        #[problem(retry_after)]
        wait: std::time::Duration,
        #[problem(headers)]
        quota: QueuePolicy,
    },
}

/// A delay is sent as `RetryAfter` sends it, rounded up; an `Option` holding
/// none sends nothing, and a group beside a delay sends its own field too.
#[test]
fn a_failure_sends_its_delay_as_retry_after_rounded_up() {
    use std::time::Duration;

    let throttled = LoginThrottle::Throttled {
        wait: Duration::from_millis(1_200),
    };
    assert_eq!(
        retry_after(&throttled.into_response()),
        (429, Some("2".to_owned()))
    );

    assert_eq!(
        retry_after(&LoginThrottle::Paused(None).into_response()),
        (503, None)
    );
    assert_eq!(
        retry_after(&LoginThrottle::Paused(Some(Duration::from_secs(30))).into_response()),
        (503, Some("30".to_owned()))
    );

    let full = LoginThrottle::Full {
        wait: Duration::ZERO,
        quota: QueuePolicy {
            policy: "burst".to_owned(),
        },
    }
    .into_response();
    assert_eq!(retry_after(&full), (503, Some("0".to_owned())));
    assert_eq!(full.headers()["ratelimit-policy"], "burst");
}

/// A delay is declared as `RetryAfter` declares it, required only where
/// every failure answering with the status sends one, beside the group a
/// failure also sends.
#[test]
fn a_delay_is_declared_as_retry_after_declares_it() {
    let declared = |required: bool| {
        let mut header = serde_json::to_value(
            <kynos::http::retry_after::RetryAfter as HeaderParams>::response_headers(
                &mut kynos::schema::registry::Registry::new(),
            ),
        )
        .expect("a header serializes");
        if !required {
            header["Retry-After"]
                .as_object_mut()
                .expect("a header object")
                .remove("required");
        }
        header
    };
    let responses = emitted_responses::<LoginThrottle>();

    assert_eq!(responses["429"]["headers"], declared(true), "{responses}");

    let mut expected = declared(false);
    expected["RateLimit-Policy"] = serde_json::json!({"schema": emitted::<String>()});
    assert_eq!(responses["503"]["headers"], expected, "{responses}");
}

// --- A member is named as serde names it ------------------------------------
//
// serde names a raw identifier without its `r#`, and uses each side of a split
// `rename` in the direction it names. These pin the emitted names against what
// serde writes and reads; `docs/schema.md` states the rule. None carries a doc
// comment, for the reason `Labels` gives.

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct RawField {
    r#type: u8,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRenamed {
    r#type_name: u8,
}

#[allow(non_camel_case_types)]
#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum RawVariant {
    r#match,
    Other,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct ReadOnlyRenamed {
    #[serde(skip_serializing, default, rename(serialize = "w", deserialize = "r"))]
    x: u8,
    y: u8,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct AliasedWrittenSide {
    #[serde(rename(serialize = "a", deserialize = "b"), alias = "a")]
    x: u8,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
struct SameSides {
    #[serde(rename(serialize = "n", deserialize = "n"))]
    x: u8,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
struct OneSidedRenames {
    #[serde(rename(deserialize = "r"), alias = "TYPE")]
    r#type: u8,
    #[serde(skip_serializing, default, rename(serialize = "w"))]
    r#match: u8,
    #[serde(rename(serialize = "a"), alias = "a")]
    r#loop: u8,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum OneSidedVariant {
    Now,
    #[serde(skip_serializing, rename(serialize = "w"))]
    LaterOn,
}

/// The keys of the object `value` is, in order.
fn keys(value: &serde_json::Value) -> Vec<&str> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("expected an object: {value}"))
        .keys()
        .map(String::as_str)
        .collect()
}

/// A raw identifier is named without its `r#`, before `rename_all` reaches it,
/// as serde names it.
#[test]
fn a_raw_identifier_is_named_as_serde_names_it() {
    let schema = emitted::<RawField>();
    let written = serde_json::to_value(RawField { r#type: 1 }).expect("a struct serializes");
    assert_eq!(keys(&schema["properties"]), vec!["type"], "{schema}");
    assert_eq!(keys(&schema["properties"]), keys(&written));

    let schema = emitted::<RawRenamed>();
    let written = serde_json::to_value(RawRenamed { r#type_name: 1 }).expect("a struct serializes");
    assert_eq!(keys(&schema["properties"]), vec!["typeName"], "{schema}");
    assert_eq!(keys(&schema["properties"]), keys(&written));

    let schema = emitted::<RawVariant>();
    let written = serde_json::json!([
        serde_json::to_value(RawVariant::r#match).expect("a variant serializes"),
        serde_json::to_value(RawVariant::Other).expect("a variant serializes"),
    ]);
    assert_eq!(
        schema["enum"],
        serde_json::json!(["match", "Other"]),
        "{schema}"
    );
    assert_eq!(schema["enum"], written);
}

#[derive(Schema, QueryParams, serde::Deserialize)]
struct RawQuery {
    r#type: u8,
}

/// A parameter derive names a raw identifier as serde does, without its `r#`,
/// since it takes the name the `Schema` derive gives the property.
#[test]
fn a_raw_identifier_parameter_is_named_as_serde_names_it() {
    let read: RawQuery = serde_json::from_str(r#"{"type":1}"#).expect("serde reads the unraw name");
    assert_eq!(read.r#type, 1);
    assert_eq!(
        query_parameters::<RawQuery>(),
        serde_json::json!([
            {"name": "type", "in": "query", "required": true, "schema": emitted::<u8>()},
        ])
    );
}

/// A member serde uses in one direction is named by that side of its split
/// `rename`, and one whose two sides agree by the name both give.
#[test]
fn a_split_rename_is_described_under_the_side_serde_uses() {
    let schema = emitted::<ReadOnlyRenamed>();
    assert_eq!(keys(&schema["properties"]), ["r", "y"], "{schema}");
    let read: ReadOnlyRenamed =
        serde_json::from_str(r#"{"r":1,"y":2}"#).expect("serde reads the deserialize side");
    assert_eq!(read.x, 1);

    let schema = emitted::<SameSides>();
    let written = serde_json::to_value(SameSides { x: 1 }).expect("a struct serializes");
    assert_eq!(keys(&schema["properties"]), vec!["n"], "{schema}");
    assert_eq!(keys(&schema["properties"]), keys(&written));
}

/// A split `rename` whose written side serde also reads, as an `alias`, is
/// described under every name serde reads, the written one among them, so the
/// one schema is true of what serde writes and of what it reads.
#[test]
fn a_split_rename_whose_written_side_is_an_alias_is_described_under_both() {
    let schema = emitted::<AliasedWrittenSide>();
    let mut described = keys(&schema["properties"]);
    described.sort_unstable();
    assert_eq!(described, vec!["a", "b"], "{schema}");
    let written = serde_json::to_value(AliasedWrittenSide { x: 1 }).expect("a struct serializes");
    assert_eq!(keys(&written), vec!["a"]);
    for document in [r#"{"a":1}"#, r#"{"b":1}"#] {
        let read: AliasedWrittenSide =
            serde_json::from_str(document).expect("serde reads either name");
        assert_eq!(read.x, 1, "{document}");
    }
}

/// A `rename` giving one side leaves the other to the identifier without its
/// `r#` under `rename_all`, as serde does, on a member serde uses one way and
/// on one whose written side is also an `alias`. A one-sided `rename` whose
/// sides then differ, with no `alias` covering the written one, is refused;
/// `a_split_rename_is_refused_on_every_member_serde_writes_and_reads` pins that.
#[test]
fn a_one_sided_rename_leaves_the_other_side_to_rename_all() {
    let schema = emitted::<OneSidedRenames>();
    let mut described = keys(&schema["properties"]);
    described.sort_unstable();
    assert_eq!(
        described,
        vec!["LOOP", "MATCH", "TYPE", "a", "r"],
        "{schema}"
    );
    let written = serde_json::to_value(OneSidedRenames {
        r#type: 1,
        r#match: 2,
        r#loop: 3,
    })
    .expect("a struct serializes");
    assert_eq!(keys(&written), vec!["TYPE", "a"]);
    for document in [
        r#"{"r":1,"MATCH":2,"LOOP":3}"#,
        r#"{"TYPE":1,"MATCH":2,"a":3}"#,
    ] {
        let read: OneSidedRenames =
            serde_json::from_str(document).expect("serde reads every described name");
        assert_eq!(
            (read.r#type, read.r#match, read.r#loop),
            (1, 2, 3),
            "{document}"
        );
    }

    let schema = emitted::<OneSidedVariant>();
    assert_eq!(
        schema["enum"],
        serde_json::json!(["now", "later_on"]),
        "{schema}"
    );
    let read: OneSidedVariant =
        serde_json::from_str(r#""later_on""#).expect("serde reads the described name");
    assert!(matches!(read, OneSidedVariant::LaterOn));
}

// A split container rename_all

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "camelCase"))]
struct SplitRenameAll {
    user_id: u8,
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(
    rename_all(serialize = "lowercase", deserialize = "lowercase"),
    tag = "kind"
)]
enum SplitRenameAllThenTag {
    Circle { radius: u8 },
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(
    rename_all(serialize = "camelCase", deserialize = "camelCase"),
    deny_unknown_fields
)]
struct SplitRenameAllThenClosed {
    user_id: u8,
}

/// A split `rename_all` whose sides agree names every member by that one
/// style, as serde does, and every key after it in the same attribute is still
/// read: the `tag` that makes the enum internally tagged, and the
/// `deny_unknown_fields` that closes the struct.
#[test]
fn a_split_rename_all_whose_sides_agree_is_read() {
    let schema = emitted::<SplitRenameAll>();
    let written = serde_json::to_value(SplitRenameAll { user_id: 1 }).expect("a struct serializes");
    assert_eq!(keys(&schema["properties"]), vec!["userId"], "{schema}");
    assert_eq!(keys(&schema["properties"]), keys(&written));
    assert_eq!(
        schema["required"],
        serde_json::json!(["userId"]),
        "{schema}"
    );

    let schema = emitted::<SplitRenameAllThenTag>();
    let written = serde_json::to_value(SplitRenameAllThenTag::Circle { radius: 1 })
        .expect("a variant serializes");
    assert_eq!(written, serde_json::json!({"kind": "circle", "radius": 1}));
    assert_eq!(
        schema["oneOf"][0]["properties"]["kind"],
        serde_json::json!({"type": "string", "const": "circle"}),
        "{schema}"
    );
    assert_eq!(keys(&schema["oneOf"][0]["properties"]), keys(&written));

    let schema = emitted::<SplitRenameAllThenClosed>();
    assert_eq!(keys(&schema["properties"]), vec!["userId"], "{schema}");
    assert_eq!(
        schema["additionalProperties"],
        serde_json::json!(false),
        "{schema}"
    );
    assert!(
        serde_json::from_str::<SplitRenameAllThenClosed>(r#"{"userId":1,"z":2}"#).is_err(),
        "serde must refuse the member `additionalProperties` refuses"
    );
}

// rename_all, against serde

/// The fields and variants of `rename_all_names_every_member_as_serde_does`,
/// under each of serde's styles.
///
/// Each identifier is one a rule that splits it into words names otherwise
/// than serde, which reads a field as `snake_case` and a variant as `PascalCase`:
/// a leading, trailing or doubled `_`, an uppercase letter in a field, an `_`
/// and an acronym in a variant, and a non-ASCII letter, which serde never
/// changes the case of: first and mid-word in a field, a capital in a variant.
macro_rules! styled {
    ($($module:ident => $style:literal),* $(,)?) => {
        $(
            mod $module {
                #[derive(kynos::Schema, serde::Serialize, Default)]
                #[serde(rename_all = $style)]
                #[allow(non_snake_case)]
                pub(super) struct Fields {
                    type_: u8,
                    _private: u8,
                    page__size: u8,
                    very_tasty: u8,
                    aB: u8,
                    z42: u8,
                    naïve_é: u8,
                }

                #[derive(kynos::Schema, serde::Serialize)]
                #[serde(rename_all = $style)]
                #[allow(non_camel_case_types)]
                pub(super) enum Variants {
                    Outcome,
                    VeryTasty,
                    Foo_Bar,
                    HTTPServer,
                    Z42,
                    NaïveÉtat,
                }

                pub(super) const VARIANTS: [Variants; 6] = [
                    Variants::Outcome,
                    Variants::VeryTasty,
                    Variants::Foo_Bar,
                    Variants::HTTPServer,
                    Variants::Z42,
                    Variants::NaïveÉtat,
                ];
            }
        )*

        /// Under every style serde accepts, a field is named as serde's
        /// `apply_to_field` names it and a variant as its `apply_to_variant`
        /// does, down to the byte: serde's own output is the oracle.
        #[test]
        fn rename_all_names_every_member_as_serde_does() {
            $(
                assert_named_as_serde_names::<$module::Fields, _>($style, &$module::VARIANTS);
            )*
        }
    };
}

styled! {
    lowercase => "lowercase",
    uppercase => "UPPERCASE",
    pascal_case => "PascalCase",
    camel_case => "camelCase",
    snake_case => "snake_case",
    screaming_snake_case => "SCREAMING_SNAKE_CASE",
    kebab_case => "kebab-case",
    screaming_kebab_case => "SCREAMING-KEBAB-CASE",
}

/// `S`'s properties and required list, and `E`'s compact `enum`, are the
/// names serde writes `S::default()` and each of `variants` under.
fn assert_named_as_serde_names<S, E>(style: &str, variants: &[E])
where
    S: SchemaTrait + serde::Serialize + Default,
    E: SchemaTrait + serde::Serialize,
{
    use std::collections::BTreeSet;

    let schema = emitted::<S>();
    let written = serde_json::to_value(S::default()).expect("a struct serializes");
    let written: BTreeSet<&str> = keys(&written).into_iter().collect();
    let properties: BTreeSet<&str> = keys(&schema["properties"]).into_iter().collect();
    let required: BTreeSet<&str> = schema["required"]
        .as_array()
        .unwrap_or_else(|| panic!("{style}: expected a required list: {schema}"))
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    assert_eq!(properties, written, "{style}: {schema}");
    assert_eq!(required, written, "{style}: {schema}");

    let schema = emitted::<E>();
    let written: Vec<serde_json::Value> = variants
        .iter()
        .map(|variant| serde_json::to_value(variant).expect("a variant serializes"))
        .collect();
    assert_eq!(
        schema["enum"],
        serde_json::Value::Array(written),
        "{style}: {schema}"
    );
}

// Struct-variant fields, against serde

/// Per tagging, three enums whose one struct variant serde writes with its
/// fields named by a different rule: by nothing under an enum `rename_all`,
/// which serde applies to variant names alone; by the enum's
/// `rename_all_fields`; and by the variant's own `rename_all` over a
/// `rename_all_fields` it overrides.
macro_rules! variant_fields {
    ($($module:ident => $tagging:ident [$($serde:tt)*]),* $(,)?) => {
        $(
            mod $module {
                #[derive(kynos::Schema, serde::Serialize)]
                #[serde($($serde)* rename_all = "camelCase")]
                pub(super) enum EnumRule {
                    UserCreated { user_id: u8, made_at: u8 },
                }

                #[derive(kynos::Schema, serde::Serialize)]
                #[serde($($serde)* rename_all_fields = "camelCase")]
                pub(super) enum FieldsRule {
                    UserCreated { user_id: u8, made_at: u8 },
                }

                #[derive(kynos::Schema, serde::Serialize)]
                #[serde($($serde)* rename_all_fields = "kebab-case")]
                pub(super) enum VariantRule {
                    #[serde(rename_all = "camelCase")]
                    UserCreated { user_id: u8, made_at: u8 },
                }
            }
        )*

        /// Under every tagging, a struct variant's field is named by the
        /// variant's `rename_all`, else the enum's `rename_all_fields`, else
        /// its identifier, and never by the enum's `rename_all`: serde's own
        /// output is the oracle.
        #[test]
        fn a_struct_variants_fields_are_named_as_serde_names_them() {
            $(
                assert_variant_fields_named_as_serde_names(
                    Tagging::$tagging,
                    $module::EnumRule::UserCreated { user_id: 1, made_at: 2 },
                );
                assert_variant_fields_named_as_serde_names(
                    Tagging::$tagging,
                    $module::FieldsRule::UserCreated { user_id: 1, made_at: 2 },
                );
                assert_variant_fields_named_as_serde_names(
                    Tagging::$tagging,
                    $module::VariantRule::UserCreated { user_id: 1, made_at: 2 },
                );
            )*
        }
    };
}

variant_fields! {
    external => External [],
    internal => Internal [tag = "kind",],
    adjacent => Adjacent [tag = "t", content = "c",],
}

/// Where a struct variant's fields travel under each of serde's taggings.
#[derive(Debug, Clone, Copy)]
enum Tagging {
    /// In the object under the variant's name.
    External,
    /// Beside the tag, in the variant's own object.
    Internal,
    /// In the object under the content key, `c`.
    Adjacent,
}

/// The object the only branch of `E`'s schema describes a variant's fields by
/// names, in its properties and its required list, exactly the keys serde
/// writes `value`'s fields under.
fn assert_variant_fields_named_as_serde_names<E>(tagging: Tagging, value: E)
where
    E: SchemaTrait + serde::Serialize,
{
    use std::collections::BTreeSet;

    let schema = emitted::<E>();
    let branch = &schema["oneOf"][0];
    let written = serde_json::to_value(value).expect("a variant serializes");
    let (described, written) = match tagging {
        Tagging::External => {
            let name = keys(&written)[0];
            (&branch["properties"][name], &written[name])
        }
        Tagging::Internal => (branch, &written),
        Tagging::Adjacent => (&branch["properties"]["c"], &written["c"]),
    };
    let written: BTreeSet<&str> = keys(written).into_iter().collect();
    let properties: BTreeSet<&str> = keys(&described["properties"]).into_iter().collect();
    let required: BTreeSet<&str> = described["required"]
        .as_array()
        .unwrap_or_else(|| panic!("{tagging:?}: expected a required list: {schema}"))
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    assert_eq!(properties, written, "{tagging:?}: {schema}");
    assert_eq!(required, written, "{tagging:?}: {schema}");
}

// A split field rule

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(
    rename_all_fields(serialize = "camelCase", deserialize = "camelCase"),
    tag = "kind"
)]
enum SplitFieldsRuleThenTag {
    UserCreated { user_id: u8 },
}

#[derive(Schema, serde::Serialize, serde::Deserialize)]
enum SplitVariantRule {
    #[serde(rename_all(serialize = "camelCase", deserialize = "camelCase"))]
    UserCreated { user_id: u8 },
}

/// A split `rename_all_fields`, and a variant's split `rename_all` with no
/// `rename_all_fields` beside it, whose sides agree name the variant's fields
/// by that one style, as serde does; and the `tag` after the split
/// `rename_all_fields` in the same attribute is still read.
#[test]
fn a_split_field_rule_whose_sides_agree_is_read() {
    let written = serde_json::to_value(SplitFieldsRuleThenTag::UserCreated { user_id: 1 })
        .expect("a variant serializes");
    assert_eq!(
        written,
        serde_json::json!({"kind": "UserCreated", "userId": 1})
    );
    assert!(
        serde_json::from_value::<SplitFieldsRuleThenTag>(written).is_ok(),
        "serde reads what it writes under one style"
    );
    let schema = emitted::<SplitFieldsRuleThenTag>();
    assert_eq!(
        schema["oneOf"][0]["properties"]["kind"],
        serde_json::json!({"type": "string", "const": "UserCreated"}),
        "{schema}"
    );
    assert_variant_fields_named_as_serde_names(
        Tagging::Internal,
        SplitFieldsRuleThenTag::UserCreated { user_id: 1 },
    );

    let written = serde_json::to_value(SplitVariantRule::UserCreated { user_id: 1 })
        .expect("a variant serializes");
    assert_eq!(written, serde_json::json!({"UserCreated": {"userId": 1}}));
    assert!(
        serde_json::from_value::<SplitVariantRule>(written).is_ok(),
        "serde reads what it writes under one style"
    );
    assert_variant_fields_named_as_serde_names(
        Tagging::External,
        SplitVariantRule::UserCreated { user_id: 1 },
    );
}

// A variant serde only reads

#[derive(Schema, serde::Serialize, serde::Deserialize)]
#[serde(rename_all_fields = "kebab-case")]
enum ReadOnlyVariantRule {
    Kept,
    #[serde(skip_serializing, rename_all(deserialize = "camelCase"))]
    OwnRule {
        user_id: u8,
    },
    #[serde(skip_serializing, rename_all(serialize = "camelCase"))]
    FallsBack {
        user_id: u8,
    },
}

/// A variant serde only reads names its fields by its own rule's deserialize
/// side, else the enum's `rename_all_fields`, as serde reads them: a split rule
/// naming the serialize side alone leaves the fields to `rename_all_fields`.
#[test]
fn a_read_only_variants_fields_are_named_as_serde_reads_them() {
    let schema = emitted::<ReadOnlyVariantRule>();
    for (variant, expected) in [("OwnRule", "userId"), ("FallsBack", "user-id")] {
        let payload = schema["oneOf"]
            .as_array()
            .unwrap_or_else(|| panic!("expected a oneOf: {schema}"))
            .iter()
            .find_map(|branch| branch["properties"].get(variant))
            .unwrap_or_else(|| panic!("{variant}: expected a branch: {schema}"));
        assert_eq!(
            keys(&payload["properties"]),
            [expected],
            "{variant}: {schema}"
        );
        assert_eq!(
            payload["required"],
            serde_json::json!([expected]),
            "{variant}: {schema}"
        );
        let request = serde_json::json!({ variant: { expected: 1 } });
        if let Err(error) = serde_json::from_value::<ReadOnlyVariantRule>(request) {
            panic!("{variant}: serde refuses the field under `{expected}`: {error}");
        }
    }
}

/// Every derive, in a module whose own items shadow the prelude's names: an
/// expansion naming `None`, `String` or `Sized` unqualified resolves to the
/// user's item rather than the standard library's. `no_implicit_prelude`
/// below removes the names instead of shadowing them.
#[cfg(all(feature = "json", feature = "cookie", feature = "multipart"))]
mod shadowed_prelude {
    use ::kynos::{extract::body::json::Json, response::status::Created};
    use ::std::collections::BTreeMap;
    #[allow(unused_imports)]
    use Pick::*;

    pub(super) enum Pick {
        Some,
        None,
        Ok,
        Err,
    }
    pub(super) struct String;
    pub(super) struct Vec;
    pub(super) struct Box;
    pub(super) struct Option;
    pub(super) struct Result;
    pub(super) trait Sized {}
    pub(super) trait Send {}
    pub(super) trait Sync {}
    pub(super) trait Copy {}
    pub(super) trait Clone {}
    pub(super) trait Default {}
    pub(super) trait From {}
    pub(super) trait Into {}
    pub(super) trait Iterator {}

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    pub(super) struct Item {
        id: u64,
        note: ::core::option::Option<::std::string::String>,
        #[serde(flatten)]
        #[schema(open)]
        extra: BTreeMap<::std::string::String, ::std::string::String>,
    }

    #[derive(::kynos::Schema, ::serde::Serialize)]
    #[serde(tag = "kind")]
    enum Shape {
        Circle { radius: f64 },
        Square { side: f64 },
    }

    #[derive(::kynos::Reply)]
    enum Outcome {
        #[reply(status = 201, response)]
        Made(Created<Json<Item>>),
        #[reply(status = 200)]
        Found(Item),
        #[reply(status = 404)]
        Missing,
    }

    #[derive(::core::fmt::Debug, ::thiserror::Error, ::kynos::ApiError)]
    enum Failure {
        #[error("not found")]
        #[problem(status = 404)]
        NotFound,
    }

    /// No `credential`, so the default one.
    #[derive(::kynos::SecurityScheme)]
    #[security(bearer)]
    pub(super) struct Bearer;

    #[derive(::kynos::PathParams)]
    struct ItemPath {
        id: u64,
    }

    #[derive(::kynos::Schema, ::kynos::QueryParams)]
    struct Listing {
        page: u32,
        per: ::core::option::Option<u32>,
    }

    #[derive(::kynos::HeaderParams)]
    struct Conditional {
        #[header(rename = "If-None-Match")]
        if_none_match: ::core::option::Option<::std::string::String>,
    }

    #[derive(::kynos::CookieParams)]
    struct Session {
        session: ::std::string::String,
    }

    #[derive(::kynos::Schema, ::kynos::MultipartForm)]
    struct Upload {
        name: ::std::string::String,
    }

    #[derive(::kynos::Schema, ::kynos::ParamValue, ::serde::Serialize, ::serde::Deserialize)]
    enum Order {
        Ascending,
        Descending,
    }

    #[derive(::kynos::Tag)]
    #[tag(name = "items")]
    struct Items;

    #[derive(::kynos::Provider)]
    struct App {
        limit: u32,
    }
}

/// A scheme naming no `credential` reads its credential as the standard
/// library's `String`, not as a type the user's scope happens to call that.
#[cfg(all(feature = "json", feature = "cookie", feature = "multipart"))]
#[test]
fn a_default_credential_is_the_standard_string() {
    fn reads_a_string<S: SecuritySchemeTrait<Credential = std::string::String>>() {}

    reads_a_string::<shadowed_prelude::Bearer>();
}

/// Every derive, in a module with no prelude at all: neither its names nor its
/// traits are in scope, so an expansion calling `Default::default`,
/// `From::from` or an `Iterator` method by method syntax fails to resolve.
/// Each derive's attribute forms that emit such a call are spelled out.
#[cfg(all(feature = "json", feature = "cookie", feature = "multipart"))]
#[no_implicit_prelude]
mod no_prelude {
    use ::kynos::{
        extract::body::{json::Json, multipart::FilePart},
        response::status::Created,
    };
    use ::std::{collections::BTreeMap, option::Option, string::String, vec::Vec};

    /// An item, described by its prose.
    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Item {
        /// The item's identifier.
        #[schema(minimum = 1, maximum = 1000, multiple_of = 1)]
        id: u64,
        #[schema(min_length = 1, max_length = 10)]
        #[cfg_attr(feature = "pattern", schema(pattern = "^[a-z]+$"))]
        #[serde(alias = "label")]
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[schema(min_items = 1)]
        tags: Vec<String>,
        #[serde(skip)]
        cache: u8,
    }

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    struct Open {
        id: u64,
        #[serde(flatten)]
        #[schema(open)]
        extra: BTreeMap<String, String>,
    }

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    struct Stamp {
        created: u64,
    }

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    struct Flattened {
        #[serde(flatten)]
        stamp: Stamp,
        #[deprecated(since = "1.0.0")]
        old: bool,
    }

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    #[serde(transparent)]
    struct Wrapper(#[schema(as = String, min_length = 4, max_length = 4)] String);

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    struct Pair(u32, String);

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum Internal {
        Circle { radius: f64 },
        Square { side: f64 },
        Empty,
    }

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    #[serde(tag = "t", content = "c")]
    enum Adjacent {
        Number(u32),
        Text { body: String },
        Nothing,
    }

    #[derive(::kynos::Schema, ::serde::Serialize, ::serde::Deserialize)]
    enum External {
        /// A bare number.
        Number(u32),
        Pair(u32, String),
        Text {
            #[serde(alias = "content")]
            body: String,
        },
        #[serde(alias = "none", alias = "nil")]
        Nothing,
    }

    #[derive(::kynos::Schema, ::kynos::ParamValue, ::serde::Serialize, ::serde::Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Order {
        #[serde(alias = "up")]
        Ascending,
        Descending,
    }

    #[derive(::kynos::Reply)]
    enum Outcome {
        #[reply(status = 201, response, description = "the item as stored")]
        Made(Created<Json<Item>>),
        #[reply(status = 200, description = "the item")]
        Found(Item),
        #[reply(status = 204)]
        Gone,
        #[reply(status = 404)]
        Missing,
    }

    #[derive(::core::fmt::Debug, ::kynos::HeaderParams)]
    struct RetryAfter {
        #[header(rename = "Retry-After")]
        retry_after: u64,
    }

    #[derive(::core::fmt::Debug, ::kynos::ApiError)]
    #[problem(base = "https://errors.example.com/")]
    enum Failure {
        #[problem(status = 404, title = "Item not found")]
        NotFound,
        #[problem(status = 422, type = "https://errors.example.com/invalid")]
        Invalid {
            #[problem(extension)]
            field: String,
        },
        #[problem(status = 429)]
        Throttled {
            #[problem(headers)]
            retry: RetryAfter,
        },
        #[problem(status = 503)]
        Paused(#[problem(headers)] RetryAfter),
        #[problem(transparent)]
        Inner(Inner),
    }

    #[derive(::core::fmt::Debug, ::kynos::ApiError)]
    #[problem(status = 409)]
    struct Inner {
        #[problem(extension)]
        limit: u32,
    }

    impl ::core::fmt::Display for Failure {
        fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
            f.write_str("failure")
        }
    }

    impl ::core::error::Error for Failure {}

    impl ::core::fmt::Display for Inner {
        fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
            f.write_str("inner")
        }
    }

    impl ::core::error::Error for Inner {}

    #[derive(::kynos::SecurityScheme)]
    #[security(bearer)]
    struct Bearer;

    #[derive(::kynos::SecurityScheme)]
    #[security(bearer(format = "JWT"), name = "BearerAuth")]
    struct SignedBearer;

    #[cfg(feature = "openapi32")]
    #[derive(::kynos::SecurityScheme)]
    #[security(bearer, deprecated)]
    struct RetiredBearer;

    #[derive(::kynos::SecurityScheme)]
    #[security(bearer, carrier = optional)]
    struct OptionalBearer;

    #[derive(::kynos::SecurityScheme)]
    #[security(basic, description = "A login.")]
    struct Basic;

    #[derive(::kynos::SecurityScheme)]
    #[security(http(scheme = "Digest"))]
    struct Digest;

    #[derive(::kynos::SecurityScheme)]
    #[security(api_key(in = "header", name = "X-Api-Key"))]
    struct KeyInHeader;

    #[derive(::kynos::SecurityScheme)]
    #[security(api_key(in = "query", name = "key"))]
    struct KeyInQuery;

    #[derive(::kynos::SecurityScheme)]
    #[security(api_key(in = "cookie", name = "session"), unavailable)]
    struct KeyInCookie;

    #[derive(::kynos::SecurityScheme)]
    #[security(mutual_tls)]
    struct Certificate;

    #[derive(::kynos::SecurityScheme)]
    #[security(openid_connect(url = "https://auth.example.com/.well-known/openid-configuration"))]
    struct Federated;

    #[derive(::kynos::SecurityScheme)]
    #[security(oauth2(
        authorization_code(
            authorization_url = "https://auth.example.com/authorize",
            token_url = "https://auth.example.com/token",
            refresh_url = "https://auth.example.com/refresh",
            scopes("read" = "Read your records", "write"),
        ),
        client_credentials(token_url = "https://auth.example.com/token"),
        implicit(authorization_url = "https://auth.example.com/authorize"),
        password(token_url = "https://auth.example.com/token", scopes("admin")),
    ))]
    struct EveryFlow;

    #[derive(::kynos::PathParams)]
    struct ItemPath {
        id: u64,
        order: Order,
    }

    #[derive(::kynos::Schema, ::kynos::QueryParams)]
    struct Listing {
        page: u32,
        #[param(rename = "per_page")]
        per: Option<u32>,
        order: Option<Order>,
    }

    #[derive(::kynos::HeaderParams)]
    struct Conditional {
        #[header(rename = "If-None-Match")]
        if_none_match: Option<String>,
        /// The request's correlation identifier.
        #[header(rename = "X-Request-Id")]
        request: String,
        #[header(rename = "X-Content-Type-Options", value = "nosniff")]
        nosniff: (),
        #[header(rename = "Cache-Control", value = "no-store")]
        no_store: Option<()>,
    }

    #[derive(::kynos::HeaderParams)]
    #[header(described = false)]
    struct Undescribed {
        #[header(rename = "X-Tenant")]
        tenant: String,
    }

    #[derive(::kynos::CookieParams)]
    struct Jar {
        session: String,
        theme: Option<String>,
        #[cfg(feature = "openapi32")]
        #[cookie(style = "cookie")]
        raw: Option<String>,
    }

    #[derive(::kynos::Schema, ::kynos::MultipartForm)]
    struct Upload {
        name: String,
        caption: Option<String>,
        #[serde(default)]
        images: Vec<FilePart>,
    }

    #[derive(::kynos::Schema, ::kynos::MultipartForm)]
    #[serde(deny_unknown_fields)]
    struct ClosedUpload {
        name: String,
    }

    #[derive(::kynos::Tag)]
    #[tag(name = "items", description = "Managing items")]
    struct Items;

    #[cfg(feature = "openapi32")]
    #[derive(::kynos::Tag)]
    #[tag(name = "archived", summary = "Archived items", kind = "nav", parent = Items)]
    struct Archived;

    #[derive(::kynos::Provider)]
    struct App {
        limit: u32,
        #[provide(skip)]
        name: String,
    }
}

// --- A tagged type names its tag as serde writes it -------------------------
//
// `SerdeTagged` is a derive's output read at run time, so its names are pinned
// against serde's own: the member and value `serde_json` writes for each
// value, and every value only once, in declaration order.

mod serde_tagged {
    use kynos::{Schema, schema::SerdeTagged};
    use serde::Serialize;

    #[derive(Schema, Serialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum Internal {
        ReadingTaken {
            value: u8,
        },
        #[serde(rename = "alarm")]
        Alert(Inner),
        Closed,
        #[serde(skip_serializing)]
        Retired,
    }

    #[derive(Schema, Serialize)]
    struct Inner {
        level: u8,
    }

    #[derive(Schema, Serialize)]
    #[serde(tag = "t", content = "c")]
    enum Adjacent<T> {
        Moved(T),
        Stopped,
    }

    #[derive(Schema, Serialize)]
    #[serde(tag = "type", rename = "ping")]
    struct Ping {
        at: u8,
    }

    #[allow(non_camel_case_types)]
    #[derive(Schema, Serialize)]
    #[serde(tag = "type")]
    struct r#pong {
        at: u8,
    }

    /// Each value's `variant` is what serde writes under its type's `TAG`.
    fn agrees<T: Serialize + SerdeTagged>(data: &T) {
        let value = serde_json::to_value(data).expect("a written value serializes");
        assert_eq!(value[T::TAG].as_str(), Some(data.variant()), "{value}");
    }

    #[test]
    fn an_internally_tagged_enum_names_each_variant_as_serde_writes_it() {
        agrees(&Internal::ReadingTaken { value: 1 });
        agrees(&Internal::Alert(Inner { level: 2 }));
        agrees(&Internal::Closed);
        assert_eq!(Internal::VARIANTS, ["reading_taken", "alarm", "closed"]);
    }

    /// serde refuses to write it, so it is no value the tag is written with.
    #[test]
    fn a_variant_serde_never_writes_is_not_among_the_variants() {
        assert!(serde_json::to_value(Internal::Retired).is_err());
        assert_eq!(Internal::Retired.variant(), "retired");
        assert!(!Internal::VARIANTS.contains(&"retired"));
    }

    #[test]
    fn an_adjacently_tagged_enum_names_each_variant_as_serde_writes_it() {
        agrees(&Adjacent::Moved(1_u8));
        agrees(&Adjacent::<u8>::Stopped);
        assert_eq!(Adjacent::<u8>::VARIANTS, ["Moved", "Stopped"]);
    }

    #[test]
    fn a_tagged_struct_is_its_own_variant_under_its_serde_name() {
        agrees(&Ping { at: 1 });
        assert_eq!(Ping::VARIANTS, ["ping"]);
        agrees(&r#pong { at: 1 });
        assert_eq!(r#pong::VARIANTS, ["pong"]);
    }
}

// --- A derived 5xx logs its cause, and only a 5xx ---------------------------
//
// The other runtime exception: the event `into_response` emits before the
// failure is consumed is invisible to every description, and `detail` keeps
// only the `Display` the client is owed.
#[cfg(feature = "trace")]
mod logged {
    use kynos::{ApiError, response::IntoResponse};

    use super::{Answered, answered};

    /// The lines a `fmt` subscriber writes while `emitting` runs on this
    /// thread.
    fn captured<T>(emitting: impl FnOnce() -> T) -> (T, String) {
        #[derive(Clone, Default)]
        struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

        impl std::io::Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0
                    .lock()
                    .expect("an unpoisoned sink")
                    .extend_from_slice(bytes);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let sink = Sink::default();
        let writer = sink.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .without_time()
            .with_writer(move || writer.clone())
            .finish();
        let value = tracing::subscriber::with_default(subscriber, emitting);

        let bytes = sink.0.lock().expect("an unpoisoned sink").clone();
        (value, String::from_utf8(bytes).expect("UTF-8 log lines"))
    }

    #[derive(Debug, thiserror::Error)]
    #[error("the disk is full")]
    struct DiskFull;

    #[derive(Debug, thiserror::Error)]
    #[error("writing the journal failed")]
    struct JournalError(#[source] DiskFull);

    const BASE: &str = "https://errors.example.com/";

    #[derive(Debug, thiserror::Error, ApiError)]
    #[problem(base = BASE)]
    enum PauseError {
        #[error("pausing the torrent failed; the log has the cause")]
        #[problem(status = 500, title = "Internal error")]
        Internal(#[source] JournalError),

        #[error("no torrent with that hash")]
        #[problem(status = 404)]
        Unknown,
    }

    #[derive(Debug, thiserror::Error, ApiError)]
    enum Outer {
        #[error(transparent)]
        #[problem(transparent)]
        Pause(PauseError),
    }

    /// Only `Display`: no `source()` to walk, so its message alone is logged.
    #[derive(Debug, ApiError)]
    #[problem(status = 503)]
    struct Unavailable;

    impl std::fmt::Display for Unavailable {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("the store is unavailable")
        }
    }

    /// An `Error` that borrows, which `tracing` could not record as the
    /// `'static` error it asks for without the chain being copied out.
    #[derive(Debug, thiserror::Error, ApiError)]
    #[error("the {0} shard is unreachable")]
    #[problem(status = 502)]
    struct Unreachable<'a>(&'a str);

    /// One `ERROR` event, carrying the status, the type URI and the whole
    /// chain, while `detail` on the wire keeps the cause out.
    #[tokio::test]
    async fn a_server_failure_logs_its_source_chain_and_withholds_it_from_detail() {
        let (response, lines) =
            captured(|| PauseError::Internal(JournalError(DiskFull)).into_response());

        assert_eq!(lines.lines().count(), 1, "{lines}");
        assert!(
            lines.contains("ERROR kynos::error: operation failed"),
            "{lines}"
        );
        assert!(lines.contains("status=500"), "{lines}");
        assert!(
            lines.contains("problem_type=\"https://errors.example.com/internal\""),
            "{lines}"
        );
        assert!(
            lines.contains("error=pausing the torrent failed; the log has the cause"),
            "{lines}"
        );
        assert!(
            lines.contains("error.sources=[writing the journal failed, the disk is full]"),
            "{lines}"
        );

        let Answered { status, body, .. } = answered(response).await;
        assert_eq!(status, 500);
        let body: serde_json::Value = serde_json::from_slice(&body).expect("a JSON body");
        assert_eq!(
            body["detail"],
            "pausing the torrent failed; the log has the cause"
        );
    }

    /// A client failure is the client's to read, so nothing is logged for it.
    #[test]
    fn a_client_failure_logs_nothing() {
        let (response, lines) = captured(|| PauseError::Unknown.into_response());

        assert_eq!(response.status(), 404);
        assert_eq!(lines, "");
    }

    /// A transparent variant is logged by the error it holds, once.
    #[test]
    fn a_transparent_server_failure_is_logged_once() {
        let (response, lines) =
            captured(|| Outer::Pause(PauseError::Internal(JournalError(DiskFull))).into_response());

        assert_eq!(response.status(), 500);
        assert_eq!(lines.matches("operation failed").count(), 1, "{lines}");
        assert!(
            lines.contains("error.sources=[writing the journal failed"),
            "{lines}"
        );
    }

    /// A built-in refusal held transparently is sent by its own
    /// `into_response`, which logs nothing; the derive adds no event of its
    /// own for it.
    #[test]
    fn a_transparent_built_in_server_refusal_logs_nothing() {
        #[derive(ApiError)]
        enum Shed {
            #[problem(transparent)]
            Full(kynos::middleware::limits::concurrency::AtCapacity),
        }

        impl std::fmt::Display for Shed {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("the service is at capacity")
            }
        }

        let (response, lines) = captured(|| {
            Shed::Full(kynos::middleware::limits::concurrency::AtCapacity::new(
                None,
            ))
            .into_response()
        });

        assert_eq!(response.status(), 503);
        assert_eq!(lines, "");
    }

    /// A failure that is only `Display` is logged by it, under `about:blank`.
    #[test]
    fn a_display_only_server_failure_logs_its_message() {
        let (response, lines) = captured(|| Unavailable.into_response());

        assert_eq!(response.status(), 503);
        assert!(lines.contains("status=503"), "{lines}");
        assert!(lines.contains("problem_type=\"about:blank\""), "{lines}");
        assert!(lines.contains("error=the store is unavailable"), "{lines}");
        assert!(!lines.contains("error.sources"), "{lines}");
    }

    /// A borrowing failure is logged like any other.
    #[test]
    fn a_borrowing_server_failure_is_logged() {
        let shard = String::from("east");
        let (response, lines) = captured(|| Unreachable(&shard).into_response());

        assert_eq!(response.status(), 502);
        assert!(
            lines.contains("error=the east shard is unreachable"),
            "{lines}"
        );
    }
}
