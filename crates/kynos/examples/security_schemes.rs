//! Every kind of security scheme, declared as a type.
//!
//! Run it without the JSON codec, since nothing here has a body:
//!
//! ```text
//! cargo run -p kynos --example security_schemes --no-default-features \
//!   --features openapi31,macros,server,http1
//! ```
//!
//! A credential is required and described by the same act. `Auth<S>` is not
//! application state and injecting it would make the requirement invisible: an
//! operation taking one cannot be served without the credential, and cannot be
//! described without saying so. The context proves it can authenticate, so a
//! router built with a context implementing no `Authenticates<S>` does not
//! compile — in the same way, and at the same place, as a missing dependency.
//!
//! Six things are worth noticing:
//!
//! * **The scheme's kind is in the attribute, not in a string somewhere.** A
//!   misspelled kind is a compile error, and the grammar nests the kind so that
//!   `name` is unambiguous — the component key a document registers the scheme
//!   under and the header an API key travels in are different things that would
//!   otherwise share a word.
//! * **`Credential` is the application's type.** The description says "a bearer
//!   token" whatever the handler receives, so there is no reason to force a raw
//!   string on it. Verifying is a separate trait for the same reason: Kynos
//!   ships no JWT verifier and no session store, because that is policy.
//! * **`Authorization` cannot be an API key.** The derive rejects it, along
//!   with `Accept` and `Content-Type`, because the specification says a
//!   parameter definition for those is ignored. An API key in a header is for
//!   the `X-Api-Key`-shaped schemes; a credential in `Authorization` is `http`,
//!   `bearer` or `basic`.
//! * **Scopes are a type either way, and the two ways differ.** `DelegatedAccess`
//!   declares them on the *scheme*, which is what every operation it guards
//!   demands. `ReadReports` declares them on the *operation* through `Scoped`,
//!   which is what this particular endpoint demands on top. Both are values of `Grant`, the scope type each scheme names
//!   once, so neither is a string a handler passes or an authorizer parses.
//!   And both are checked: every guard naming `DelegatedAccess` hands its
//!   scopes to `authorize`, exactly as `/reports` hands it `ReadReports`.
//! * **A context declares what it can verify.** One `App`, eight
//!   implementations, so the set of schemes an application supports is visible
//!   in one place rather than spread across the handlers requiring them. Only
//!   one of them verifies for real, one reports its store down, one is handed
//!   a header its carrier read beside the token, and the other five say so in
//!   their name.
//! * **An operation takes one guard.** A second credential argument does not
//!   compile, because both would run while the description listed them as
//!   alternatives. `/exports` accepts either of two schemes through `AnyOf`,
//!   and `/partners/settlements` demands two together through `AllOf`: the
//!   combination is the guard's type, so it is what runs and what is declared.
//!   `/reports/summary` demands one scope set of either of two schemes, through
//!   `Scoped` over an `AnyOf`, and `/exports/reports` demands one of a single
//!   alternative, through `Scoped` inside an `AnyOf`.
//!
//! The challenge is declared on the scheme rather than on the authenticator, so
//! the `WWW-Authenticate` a client receives and the one the description
//! advertises are one string.
//!
//! `Tokens::authorize` refuses with `AuthRejection::forbidden_as`, and `Rejects`
//! with the plain `AuthRejection::forbidden()`. That is the whole of the
//! asymmetry: a 403 is the one refusal here whose *meaning* is the
//! application's, so it is the one an authenticator may name. A 401 carries no
//! type at all, because which credential check refused is a fact a caller
//! cannot act on and an attacker would like to have.
//!
//! `Sessions` answers neither: its store is down, so it cannot say whether the
//! session is valid. `#[security(unavailable)]` on `SessionCookie` is what lets
//! it return `AuthRejection::unavailable`, a 503 with `Retry-After`, and what
//! declares that 503 on `/preferences` alone. A legacy session it cannot
//! decode is neither a verdict nor an outage, so `Sessions` fails with its own
//! `SessionError`, whose 500 `/preferences` declares beside the 401 and 503,
//! and which holds an `AuthRejection` transparently so both still reach it.
//! `ServiceKey` opts the other way, out of the 403 a key that is only right or
//! wrong cannot send.
//!
//! `ReadReports` says that URI a second time as `Scopes::FORBIDDEN_TYPE`, which
//! is the only seam a document assembled from *types* has for a value chosen at
//! run time. `/reports` and `/reports/summary` then declare a 403 publishing
//! that type or `about:blank`; every other guarded operation here declares the
//! shared `Problem` component, which is the widest thing true of a refusal
//! nothing has named. `/exports/reports` scopes its token by `ReadReports` too,
//! but its service key names no refusal, so its 403 stays wide.

// The traits are written as an application writes them, with `async fn`,
// where a body that happens not to wait would otherwise be a `ready`.
#![allow(clippy::unused_async_trait_impl)]

use std::{collections::HashMap, net::Ipv4Addr, time::Duration};

use kynos::{
    error::rejection::AuthRejection,
    prelude::*,
    security::{
        Authenticates, Authenticator, Authorizer, Head, Scope,
        auth::{Auth, MaybeAuth, Scoped},
        carrier::{ApiKey, BearerToken, Carries, Credentials, presented::Presented},
        requirement::{AllOf, AnyOf, Either2},
    },
    server::Server,
};

/// What a verified token yields a handler.
///
/// `scopes` is what makes `authorize` a real check rather than a formality: the
/// grants ride with the credential, so the comparison is against something the
/// token actually said.
#[derive(Clone, Debug)]
struct Claims {
    subject: String,
    scopes: Vec<String>,
}

/// A bearer token, in the `Authorization` header.
///
/// `format` is documentation for a human rather than something Kynos parses:
/// the wire form of a bearer token is opaque by definition, and a description
/// that claimed to know it would be claiming more than it can check.
#[derive(SecurityScheme)]
#[security(bearer(format = "JWT"))]
#[security(credential = Claims, scope = Grant, description = "A short-lived access token")]
struct AccessToken;

/// Every scope this service's tokens can carry.
///
/// The scope type `AccessToken` and `DelegatedAccess` each name once. A scope
/// set or a scheme default spelling one wrong is an unknown variant, and
/// `name` is the one place a scope becomes the string a token carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grant {
    ReadReports,
    ReadUsers,
}

impl Scope for Grant {
    fn name(&self) -> &'static str {
        match self {
            Self::ReadReports => "reports:read",
            Self::ReadUsers => "users:read",
        }
    }
}

/// A machine key, in a header of this service's choosing.
///
/// `in` and `name` are both required: a key that does not say where it travels
/// is a scheme a client cannot use, and there is no default worth guessing.
///
/// `forbids = false` because a key is right or wrong and grants its whole
/// integration: there is no valid key to refuse, so `/usage` declares the 401
/// alone. `/exports` still declares a 403, since `AccessToken` beside it may
/// refuse one.
#[derive(SecurityScheme)]
#[security(api_key(in = "header", name = "X-Api-Key"), forbids = false)]
#[security(name = "ServiceKey", description = "Issued per integration")]
struct ServiceKey;

/// A session, in a cookie.
///
/// The same scheme kind as above with a different location, which is why the
/// location is a member rather than three separate kinds.
///
/// `unavailable` because a session is looked up in a store that can be down,
/// and that is neither a 401 nor a 403: it declares a 503 on every operation
/// this scheme guards, and is what lets `Sessions` answer with one.
#[derive(SecurityScheme)]
#[security(api_key(in = "cookie", name = "session"), unavailable)]
struct SessionCookie;

/// Username and password, over the `Authorization` header.
///
/// `Credentials` is the shape Kynos supplies for the decoded pair, because
/// unlike a bearer token, basic authentication *does* have a wire form the
/// specification fixes.
#[derive(SecurityScheme)]
#[security(basic)]
#[security(credential = Credentials, challenge = "Basic realm=\"admin\", charset=\"UTF-8\"")]
struct AdminLogin;

/// A client certificate, presented during the TLS handshake.
///
/// The one scheme carried by no request field at all, which is exactly why it
/// has to be declared: nothing else in the request would reveal it.
#[derive(SecurityScheme)]
#[security(mutual_tls)]
#[security(credential = Vec<u8>, description = "A certificate issued by the partner CA")]
struct PartnerCertificate;

/// Delegated authorization.
///
/// The scopes are part of the scheme rather than of the handler, so an
/// operation requiring them and a document advertising them cannot disagree.
///
/// A flow's `scopes` takes either spelling. `"users:read" = "..."` gives the
/// scope the description an authorization server shows on its consent screen;
/// a bare `"users:write"` names one with none. The scheme-level `scopes(..)`
/// below is a different thing again — what this scheme demands by default
/// rather than what the server publishes — and so takes values of its
/// `scope = Grant` rather than strings.
#[derive(SecurityScheme)]
#[security(oauth2(authorization_code(
    authorization_url = "https://auth.example.com/authorize",
    token_url = "https://auth.example.com/token",
    refresh_url = "https://auth.example.com/token",
    scopes("users:read" = "Read a user's profile", "users:write"),
),))]
#[security(name = "DelegatedAccess", scope = Grant, scopes(Grant::ReadUsers))]
struct DelegatedAccess;

/// An identity provider that publishes its own metadata.
///
/// One URL instead of every endpoint, because discovery is what OpenID Connect
/// adds over bare OAuth 2.0.
#[derive(SecurityScheme)]
#[security(openid_connect(url = "https://auth.example.com/.well-known/openid-configuration"))]
struct Federated;

/// A verifier that actually verifies.
///
/// Opaque tokens against a table, because the point is the *shape* of the two
/// methods rather than the cryptography: a real one checks a signature or hits
/// a session store, and Kynos ships neither. What matters is that
/// `authenticate` reads the request and can fail, and that `authorize` compares
/// the scopes an operation demands against the ones the credential carries.
struct Tokens {
    issued: HashMap<&'static str, Claims>,
}

/// The problem type `Tokens` gives a scope refusal.
///
/// A constant, because that is what `forbidden_as` is shaped for: it takes a
/// `&'static str`, so the URI names a *class* of refusal — "a scope was
/// missing" — and the missing scope, or the caller, would have to be leaked
/// before it could be formatted into one.
const INSUFFICIENT_SCOPE: &str = "https://errors.example.com/insufficient-scope";

impl Tokens {
    /// Two callers, one of whom may read reports.
    fn seeded() -> Self {
        let mut issued = HashMap::new();
        issued.insert(
            "tok_reader",
            Claims {
                subject: "user-1".to_owned(),
                scopes: vec!["reports:read".to_owned()],
            },
        );
        issued.insert(
            "tok_plain",
            Claims {
                subject: "user-2".to_owned(),
                scopes: Vec::new(),
            },
        );
        Self { issued }
    }
}

impl<C: Sync> Authenticator<AccessToken, C> for Tokens {
    type Error = AuthRejection;

    async fn authenticate(
        &self,
        presented: Presented<BearerToken>,
        _: Head<'_>,
        context: &C,
    ) -> Result<Claims, AuthRejection> {
        let _ = context;

        // What this does *not* do is find the token. `#[security(bearer)]`
        // already said where it travels, so RFC 6750's framing -- the
        // `Authorization` field, the case-insensitive scheme name, the space --
        // is read by the carrier the same attribute wrote. All that is left
        // here is what the token means.
        let token = match presented {
            Presented::Present(token) => token,
            // A field that is no bearer credential is this method's to refuse,
            // so it can be counted by the rule it broke first:
            // `reason().as_str()` is a stable metric label.
            Presented::Malformed(malformed) => {
                let _label = malformed.reason().as_str();
                return Err(malformed.into_rejection());
            }
            // `AccessToken`'s carrier is not optional: the guard answers
            // absence, and this arm is never reached.
            Presented::Absent => return Err(AuthRejection::unauthenticated()),
        };
        self.issued
            .get(token.as_str())
            .cloned()
            .ok_or_else(AuthRejection::unauthenticated)
    }
}

/// `AccessToken` names `scope = Grant`, so a context authenticates it only
/// once its authenticator also authorizes those scopes. A scheme that names no
/// scope type needs no such impl, as `Sessions` below shows.
impl<C: Sync> Authorizer<AccessToken, C, Grant> for Tokens {
    async fn authorize(
        &self,
        credential: &Claims,
        scopes: &[Grant],
        context: &C,
    ) -> Result<(), AuthRejection> {
        let _ = context;

        // Every demanded scope must be granted. `Forbidden` and not
        // `Unauthenticated`: the credential was valid, it just does not reach.
        //
        // And named, which is the half only an application can write. A client
        // reading `about:blank` learns the status it already has; a client
        // reading this one learns which refusal it met and what to do about it.
        if scopes
            .iter()
            .all(|demanded| credential.scopes.iter().any(|held| held == demanded.name()))
        {
            Ok(())
        } else {
            Err(AuthRejection::forbidden_as(INSUFFICIENT_SCOPE))
        }
    }
}

/// A session store that is currently unreachable, beside its legacy rows that
/// no longer decode.
///
/// Answering 401 here would tell a browser its session is invalid, and it would
/// sign its user out over a database blip. A 503 says nothing about the
/// credential, and `Retry-After` says when to try again.
struct Sessions;

/// What reading a session fails with: the guard's own refusals, held
/// transparently, and the one failure that is the application's.
///
/// A row that exists and will not decode is neither a verdict on the cookie
/// nor an outage, so it is a 500, which no `AuthRejection` is. Naming this
/// type as `Sessions`' `Error` declares its 500 on every operation a guard
/// over `SessionCookie` covers, beside the guard's own 401 and 503.
#[derive(Debug, thiserror::Error, ApiError)]
#[problem(base = "https://errors.example.com/")]
enum SessionError {
    #[error(transparent)]
    Rejected(#[from] AuthRejection),

    #[error("the session could not be read")]
    #[problem(status = 500, title = "Session unreadable")]
    Unreadable,
}

impl<C: Sync> Authenticator<SessionCookie, C> for Sessions {
    type Error = SessionError;

    async fn authenticate(
        &self,
        presented: Presented<ApiKey>,
        head: Head<'_>,
        context: &C,
    ) -> Result<String, SessionError> {
        let _ = (head, context);
        // `?` carries a missing or malformed cookie's 401 in through `From`.
        let session = presented.require()?;
        if session.as_str().starts_with("legacy-") {
            return Err(SessionError::Unreadable);
        }
        Err(AuthRejection::unavailable::<SessionCookie>()
            .with_retry_after(Duration::from_secs(5))
            .into())
    }
}

impl Authenticates<SessionCookie> for App {
    type Authenticator = Sessions;

    fn authenticator(&self) -> &Self::Authenticator {
        &Sessions
    }
}

/// A peer's bearer token, sent with a signature beside it.
///
/// `reads = RequestSignature` names the header the signature travels in. The
/// carrier reads it beside the token, so the authenticator is handed both, and
/// every operation this scheme guards declares `Signature` without a handler
/// argument that exists only to declare it.
#[derive(SecurityScheme)]
#[security(bearer, reads = RequestSignature)]
struct PeerToken;

/// The header `PeerToken`'s carrier reads beside the token.
#[derive(HeaderParams)]
struct RequestSignature {
    #[header(rename = "Signature")]
    signature: String,
}

/// A stand-in for a peer's signature check.
///
/// A real one verifies the signature with the peer's key, over the request
/// line it signed. The carrier presents the token and the signature; the line
/// is the request's own, read off the [`Head`] the authenticator receives
/// beside them.
struct Peers;

impl<C: Sync> Authenticator<PeerToken, C> for Peers {
    type Error = AuthRejection;

    async fn authenticate(
        &self,
        presented: Presented<(BearerToken, RequestSignature)>,
        head: Head<'_>,
        context: &C,
    ) -> Result<String, AuthRejection> {
        let _ = context;
        // A token with no `Signature` beside it is malformed, and refused.
        let (token, signed) = presented.require()?;
        let signed_line = format!("{} {}", head.method(), head.uri().path());
        if signed.signature.is_empty() || signed_line.is_empty() {
            return Err(AuthRejection::unauthenticated());
        }
        Ok(token.into_inner())
    }
}

impl Authenticates<PeerToken> for App {
    type Authenticator = Peers;

    fn authenticator(&self) -> &Self::Authenticator {
        &Peers
    }
}

/// One stand-in, for the five schemes whose verifier would be arbitrary.
///
/// A client certificate is checked against a CA, a federated identity against
/// a discovery document — none of that is Kynos's business, and inventing five
/// of them would teach nothing `Tokens` does not.
/// What this one still shows is the shape: an authenticator is chosen by the
/// compiler from the scheme type, so a handler taking `Auth<S>` against a
/// context that cannot verify `S` is a compile error rather than a 500.
struct Rejects;

impl<S: Carries, C: Sync> Authenticator<S, C> for Rejects {
    type Error = AuthRejection;

    async fn authenticate(
        &self,
        presented: Presented<S::Presented>,
        head: Head<'_>,
        context: &C,
    ) -> Result<S::Credential, AuthRejection> {
        let _ = (presented, head, context);
        Err(AuthRejection::unauthenticated())
    }
}

/// Of the five, only `DelegatedAccess` names a scope type, so it alone needs
/// an authorizer; the other four's `Rejects` already is one.
impl<C: Sync> Authorizer<DelegatedAccess, C, Grant> for Rejects {
    async fn authorize(
        &self,
        credential: &String,
        scopes: &[Grant],
        context: &C,
    ) -> Result<(), AuthRejection> {
        let _ = (credential, scopes, context);
        Err(AuthRejection::forbidden())
    }
}

/// The application context.
///
/// A context declares what it can verify, so the set of schemes an application
/// supports is visible in one place rather than spread across the handlers that
/// happen to require them. Each `authenticates` emits one `Authenticates`
/// implementation borrowing its field; neither field is handed out to a
/// handler, since an authenticator is borrowed rather than injected.
///
/// The association is per scheme, so `AccessToken` reaching `Tokens` while
/// everything else reaches `Rejects` costs one key rather than a branch
/// anywhere. `SessionCookie` and `PeerToken` are wired by hand above, the
/// way to borrow an authenticator the context does not hold as a field.
#[derive(Provider)]
struct App {
    #[provide(authenticates = AccessToken)]
    tokens: Tokens,
    #[provide(
        authenticates = ServiceKey,
        authenticates = AdminLogin,
        authenticates = PartnerCertificate,
        authenticates = DelegatedAccess,
        authenticates = Federated,
    )]
    verifier: Rejects,
}

/// Reads the caller's own profile.
///
/// `Auth<S>` is both the enforcement and the declaration: this cannot be served
/// without the credential, and cannot be described without saying so.
#[kynos::get("/me")]
async fn get_me(auth: Auth<AccessToken>) -> NoContent {
    let _ = auth.into_inner().subject;
    NoContent
}

/// Serves a feed, personalised when the caller identified themselves.
///
/// `MaybeAuth` declares `security: [{}, {AccessToken: []}]` — the empty
/// requirement first, which is OpenAPI's spelling for "anonymous access is also
/// permitted".
/// A reader learns that the credential is *honoured* rather than *demanded*,
/// which no flag on a middleware can say.
///
/// A token that is present and wrong is still a 401. Only absence is anonymity:
/// a client that sent a broken credential is not an anonymous client, and
/// treating it as one would wave through the request most worth refusing.
#[kynos::get("/feed")]
async fn get_feed(caller: MaybeAuth<AccessToken>) -> NoContent {
    if let Some(claims) = caller.into_inner() {
        let _ = claims.subject;
    }
    NoContent
}

/// Reports usage for an integration.
#[kynos::get("/usage")]
async fn get_usage(auth: Auth<ServiceKey>) -> NoContent {
    let _ = auth.into_inner();
    NoContent
}

/// Reads a session-backed preference.
#[kynos::get("/preferences")]
async fn get_preferences(auth: Auth<SessionCookie>) -> NoContent {
    let _ = auth.into_inner();
    NoContent
}

/// Signs an administrator in.
#[kynos::post("/admin/session")]
async fn admin_sign_in(auth: Auth<AdminLogin>) -> NoContent {
    let _ = auth.into_inner();
    NoContent
}

/// Accepts a partner's mutually authenticated call.
#[kynos::post("/partners/events")]
async fn partner_event(auth: Auth<PartnerCertificate>) -> NoContent {
    let _ = auth.into_inner();
    NoContent
}

/// Lists users on a resource owner's behalf.
#[kynos::get("/delegated/users")]
async fn delegated_users(auth: Auth<DelegatedAccess>) -> NoContent {
    let _ = auth.into_inner();
    NoContent
}

/// Reads a federated identity.
#[kynos::get("/federated/me")]
async fn federated_me(auth: Auth<Federated>) -> NoContent {
    let _ = auth.into_inner();
    NoContent
}

/// Accepts a peer's signed sync, declaring `Signature` beside the token.
#[kynos::post("/peers/sync")]
async fn peer_sync(auth: Auth<PeerToken>) -> NoContent {
    let _ = auth.into_inner();
    NoContent
}

/// The scopes one operation demands, as a type.
///
/// Distinct from the scopes on `DelegatedAccess`: those are what every
/// operation guarded by that scheme demands, these are what this endpoint
/// insists on besides. A `Scoped` guard on a scheme with default scopes
/// demands both.
///
/// `forbidden` is the same URI `Tokens::authorize` refuses with, said once
/// more where a description can read it. `/reports` therefore declares a 403
/// publishing this type *or* `about:blank` -- both, because a plain
/// `AuthRejection::forbidden()` is still something an authorizer may return,
/// and a document naming only this URI would promise less than the operation
/// sends.
#[derive(kynos::Scopes)]
#[scopes(Grant::ReadReports, forbidden = INSUFFICIENT_SCOPE)]
struct ReadReports;

/// Only a caller holding `reports:read` may see this.
///
/// `Scoped` rather than `Auth`, so the scopes are part of the argument's type.
/// The description and the check read them from the same place and cannot name
/// different ones.
#[kynos::get("/reports")]
async fn reports(caller: Scoped<AccessToken, ReadReports>) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

/// Shows a report to a delegated client or a token holder, either one holding
/// `reports:read`.
///
/// A scope set over `AnyOf` is demanded of whichever alternative is tried, on
/// top of its scheme's defaults, and declared on each:
/// `[{DelegatedAccess: [users:read, reports:read]}, {AccessToken: [reports:read]}]`.
/// Both schemes name `Grant`, which is what lets one set apply to the two, and
/// `ReadReports` narrows this 403 as it does `/reports`'.
#[kynos::get("/reports/summary")]
async fn report_summary(
    caller: Scoped<AnyOf<(DelegatedAccess, AccessToken)>, ReadReports>,
) -> NoContent {
    match caller.into_inner() {
        Either2::First(subject) => drop(subject),
        Either2::Second(claims) => drop(claims.subject),
    }
    NoContent
}

/// Exports data for whoever is calling, a machine or a person.
///
/// `AnyOf` declares `security: [{ServiceKey: []}, {AccessToken: []}]`, which
/// OpenAPI reads as "either", and checks them in that order: the first that
/// authenticates, and holds its scheme's default scopes, wins, and the
/// credential says which one it was.
#[kynos::get("/exports")]
async fn exports(caller: Auth<AnyOf<(ServiceKey, AccessToken)>>) -> NoContent {
    match caller.into_inner() {
        Either2::First(key) => drop(key),
        Either2::Second(claims) => drop(claims.subject),
    }
    NoContent
}

/// Exports reports for an integration, or for a person whose token holds
/// `reports:read`.
///
/// A scope set written on one alternative scopes that alternative alone:
/// `[{ServiceKey: []}, {AccessToken: [reports:read]}]`. The key is trusted as
/// it is, so no second scheme type is needed to give the token its set.
#[kynos::get("/exports/reports")]
async fn report_exports(
    caller: Auth<AnyOf<(ServiceKey, Scoped<AccessToken, ReadReports>)>>,
) -> NoContent {
    match caller.into_inner() {
        Either2::First(key) => drop(key),
        Either2::Second(claims) => drop(claims.subject),
    }
    NoContent
}

/// Settles a partner's account, which needs both its certificate and a token.
///
/// `AllOf` declares the single requirement
/// `[{PartnerCertificate: [], AccessToken: []}]`, which OpenAPI reads as "both"
/// — exactly what the guard enforces.
#[kynos::post("/partners/settlements")]
async fn settlement(caller: Auth<AllOf<(PartnerCertificate, AccessToken)>>) -> NoContent {
    let (certificate, claims) = caller.into_inner();
    let _ = (certificate, claims.subject);
    NoContent
}

#[tokio::main]
async fn main() -> kynos::Result<()> {
    let router = Router::<App>::new().mount(kynos::routes![
        get_me,
        get_feed,
        get_usage,
        get_preferences,
        admin_sign_in,
        partner_event,
        delegated_users,
        federated_me,
        peer_sync,
        reports,
        report_summary,
        exports,
        report_exports,
        settlement,
    ]);

    let document = router.openapi()?;
    println!("{}", document.to_json()?);

    let context = App {
        tokens: Tokens::seeded(),
        verifier: Rejects,
    };

    Server::new(router.build(context)?)
        .bind((Ipv4Addr::UNSPECIFIED, 3000))
        .serve()
        .await?;
    Ok(())
}
