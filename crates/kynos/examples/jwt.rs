//! A JWT verifier the framework does not ship.
//!
//! ```text
//! cargo run -p kynos --example jwt --no-default-features \
//!   --features openapi31,macros,server,http1,json
//! ```
//!
//! Kynos deliberately has no `jwt` feature. Which algorithm, which claims,
//! which issuer, how keys rotate and what a subject *means* are all decisions
//! an application has already made by the time it reaches for a framework, and
//! a framework that made them for you would be wrong for most callers and
//! unremovable for the rest. `jsonwebtoken` is a dev-dependency of this file
//! and is named nowhere under `src/`.
//!
//! What Kynos does supply is everything around the token, which is the part
//! that is the same for everyone and the part that is easy to get wrong.
//!
//! Eight things are worth noticing:
//!
//! * **Nothing here finds the token.** `#[security(bearer(format = "JWT"))]`
//!   already said where a bearer token travels, so the carrier is emitted from
//!   that same attribute and `authenticate` receives a [`BearerToken`], read
//!   from the field the description advertises. There is no
//!   `strip_prefix("Bearer ")` to write. RFC 9110 makes the scheme name
//!   case-insensitive and RFC 6750 permits extra whitespace after it; a
//!   hand-rolled finder usually honours neither. A header that is not a bearer
//!   credential arrives as `Presented::Malformed`, and `require` refuses it
//!   with the 401 a forgery earns.
//! * **`bearerFormat` is documentation, not parsing.** A bearer token is opaque
//!   by definition. `format = "JWT"` tells a human reading the description what
//!   to expect; Kynos never looks inside.
//! * **Key rotation is a `kid` lookup, and it belongs here.** The header names
//!   the key, `Keys` resolves it, and an unknown `kid` fails exactly like a bad
//!   signature. A framework holding this would have to hold your key store too.
//! * **Every failure is `unauthenticated`.** Expired, wrong issuer, unknown
//!   `kid`, bad signature — telling a caller which one it was tells an attacker
//!   which tokens exist and which keys are live.
//! * **Scopes are a type, and they are checked where they are declared.**
//!   `AccessToken` names `Grant` as its scope type once, and
//!   `Scoped<AccessToken, ReadReports>` writes `reports:read` into the
//!   operation's security requirement *and* hands `Grant::ReadReports` to the
//!   check. A misspelling is an unknown variant, a compile error rather than a
//!   silent grant, and `Grant::name`, derived from the variant, is the one
//!   place a scope is a string.
//! * **`MaybeAuth` is a description, not a flag.** `/feed` declares
//!   `[{}, {AccessToken: []}]`, so a reader learns the credential is honoured
//!   rather than demanded. A token that is present and *wrong* is still a 401
//!   there: only absence is anonymity.
//! * **Issuing a token is an ordinary operation.** `POST /session` is guarded
//!   by `Auth<Basic<Credentials>>`, so both carriers are exercised, and the
//!   password is compared with [`constant_time_eq`] because comparing a shared
//!   secret with `==` leaks how much of it was right. The token it answers with
//!   is a credential, so the operation sits under [`SecurityHeaders`] and the
//!   response says `Cache-Control: no-store`, as RFC 6749 section 5.1 requires.
//! * **A caller without a token never sends a body anyone reads.** `POST
//!   /notes` sits under a [`BodySize`] limit, and its group calls
//!   [`guard_first`] before applying it, so the guard runs from the request
//!   head and its 401 is answered before the limit buffers a byte. The
//!   handler's `Auth` argument receives the token already checked.
//!
//! [`BearerToken`]: kynos::security::carrier::BearerToken
//! [`BodySize`]: kynos::middleware::limits::body_size::BodySize
//! [`guard_first`]: kynos::router::group::Group::guard_first
//! [`constant_time_eq`]: kynos::security::constant_time_eq

// The traits are written as an application writes them, with `async fn`,
// where a body that happens not to wait would otherwise be a `ready`.
#![allow(clippy::unused_async_trait_impl)]

use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use kynos::{
    error::rejection::AuthRejection,
    extract::body::text::Text,
    middleware::{limits::body_size::BodySize, security_headers::SecurityHeaders},
    prelude::*,
    router::service::Service,
    security::{
        Authenticator, Authorizer, Head, Scope,
        auth::{Auth, MaybeAuth, Scoped},
        carrier::{BearerToken, Credentials, presented::Presented},
        constant_time_eq,
        schemes::Basic,
    },
    server::Server,
};
use serde::{Deserialize, Serialize};

/// Who this service issues tokens as, and who it will not.
const ISSUER: &str = "https://auth.example.com";

/// How long a token is good for.
const TOKEN_LIFETIME: u64 = 900;

/// The audience a token has to name to be one of ours.
///
/// Without it a token minted for a *different* service by the same issuer would
/// authenticate here — the confused-deputy shape that makes `aud` mandatory in
/// practice rather than optional.
const AUDIENCE: &str = "https://api.example.com";

// --- What a token says ----------------------------------------------------

/// The claims this service mints and reads.
///
/// A type rather than a map, so a claim that is not written down is a claim no
/// handler can read.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Claims {
    /// The subject: who the token is about.
    sub: String,
    /// The issuer, checked rather than trusted.
    iss: String,
    /// The audience, likewise.
    aud: String,
    /// Expiry, as seconds since the epoch.
    exp: u64,
    /// Not-before, so a token minted for later cannot be used now.
    nbf: u64,
    /// The granted scopes, space-delimited per RFC 6749 section 3.3.
    scope: String,
}

impl Claims {
    /// The scopes this token grants.
    fn scopes(&self) -> impl Iterator<Item = &str> {
        self.scope.split(' ').filter(|scope| !scope.is_empty())
    }
}

/// The token a successful sign-in returns, in RFC 6749 section 5.1's shape.
///
/// The field names are the specification's, not this file's: `access_token` and
/// `token_type` are what an OAuth 2.0 client reads, so renaming them to please a
/// lint would produce a response no client understands.
#[derive(Schema, Serialize)]
#[expect(
    clippy::struct_field_names,
    reason = "RFC 6749 section 5.1 fixes these names"
)]
struct Token {
    access_token: String,
    token_type: String,
    expires_in: u64,
}

// --- The schemes ----------------------------------------------------------

/// A short-lived access token.
///
/// `format = "JWT"` is a hint for a human reading the description. The wire
/// form of a bearer token is opaque by definition, and a description claiming
/// to know it would be claiming more than it can check.
#[derive(SecurityScheme)]
#[security(bearer(format = "JWT"))]
#[security(credential = Claims, scope = Grant, description = "A short-lived access token")]
struct AccessToken;

/// Every scope an `AccessToken` can carry.
///
/// An enum rather than string literals, so a misspelling is a compile error and
/// renaming one is a single edit; the derived `name` is how the token and the
/// description spell it. An enum serde also reads, from a configuration, says
/// `#[serde(rename = "...")]` instead, and the derive names its scopes the
/// same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kynos::Scope)]
enum Grant {
    #[scope(rename = "reports:read")]
    ReadReports,
}

/// The scopes `/reports` demands; `Grant` is the set's scope type because its
/// scopes are named under it.
#[derive(kynos::Scopes)]
#[scopes(Grant::ReadReports)]
struct ReadReports;

// --- Verifying ------------------------------------------------------------

/// One signing key, and the identifier a token names it by.
struct Key {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

/// The keys this service will accept a token from.
///
/// Two of them, because rotation is the case a single key hides: a new key
/// starts signing while the previous one keeps verifying until every token it
/// signed has expired. A framework that owned this would have to own the store
/// the keys come from.
///
/// A handle: `sign_in` takes it as a dependency, and `Provides` hands out an
/// owned value per request, so a clone shares the one store rather than
/// copying it.
#[derive(Clone)]
struct Keys {
    /// The key new tokens are signed with.
    current: Arc<str>,
    by_id: Arc<HashMap<String, Key>>,
}

impl Keys {
    /// Two keys, seeded. A real service reads these from a secret manager.
    fn seeded() -> Self {
        let mut by_id = HashMap::new();
        for (id, secret) in [
            ("k1", &b"the-previous-secret"[..]),
            ("k2", &b"the-current-secret"[..]),
        ] {
            by_id.insert(
                id.to_owned(),
                Key {
                    encoding: EncodingKey::from_secret(secret),
                    decoding: DecodingKey::from_secret(secret),
                },
            );
        }
        Self {
            current: "k2".into(),
            by_id: Arc::new(by_id),
        }
    }

    /// Mints a token for `subject`, granting `scopes`.
    ///
    /// Infallible, and the two `expect`s say why: the current key is one this
    /// store seeded, and HMAC signing of a serializable claim set has no
    /// failure mode. A real store reading from a secret manager would have one,
    /// and would return a `Result` that an `ApiError` turns into a declared 500.
    fn issue(&self, subject: &str, scopes: &str) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the clock is after 1970")
            .as_secs();

        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some(self.current.to_string());

        let claims = Claims {
            sub: subject.to_owned(),
            iss: ISSUER.to_owned(),
            aud: AUDIENCE.to_owned(),
            exp: now + TOKEN_LIFETIME,
            nbf: now,
            scope: scopes.to_owned(),
        };

        let key = self
            .by_id
            .get(&*self.current)
            .expect("the current key is one this store holds");
        encode(&header, &claims, &key.encoding).expect("HMAC signing does not fail")
    }
}

impl<C: Sync> Authenticator<AccessToken, C> for Keys {
    type Error = AuthRejection;

    async fn authenticate(
        &self,
        presented: Presented<BearerToken>,
        _: Head<'_>,
        context: &C,
    ) -> Result<Claims, AuthRejection> {
        let _ = context;

        // A header that is no bearer credential is refused like a forgery:
        // the same 401, whichever rule it broke.
        let presented = presented.require()?;

        // The `kid` says which key signed this, which is the whole of rotation.
        // Reading the header is not trusting it: nothing below the signature
        // check is believed, and an unknown `kid` fails exactly like a forgery.
        let header =
            jsonwebtoken::decode_header(presented.as_str()).map_err(unauthenticated_whatever)?;
        let key = header
            .kid
            .and_then(|kid| self.by_id.get(&kid))
            .ok_or_else(AuthRejection::unauthenticated)?;

        let mut validation = Validation::new(Algorithm::HS256);
        // The algorithm is fixed here rather than read from the header. A
        // verifier that accepted whatever the token asked for is the `alg=none`
        // family of forgeries.
        validation.set_issuer(&[ISSUER]);
        validation.set_audience(&[AUDIENCE]);
        validation.validate_exp = true;
        validation.validate_nbf = true;
        // A small allowance for clocks that disagree, which they do.
        validation.leeway = 30;

        decode::<Claims>(presented.as_str(), &key.decoding, &validation)
            .map(|token| token.claims)
            .map_err(unauthenticated_whatever)
    }
}

/// `AccessToken` names a scope type of its own, so its authenticator also
/// says how a credential meets a demanded scope. `Passwords` below has no such
/// impl: `Basic` names no scope type, and an authenticator of such a scheme is
/// already an `Authorizer`, one that admits every credential.
impl<C: Sync> Authorizer<AccessToken, C, Grant> for Keys {
    async fn authorize(
        &self,
        credential: &Claims,
        scopes: &[Grant],
        context: &C,
    ) -> Result<(), AuthRejection> {
        let _ = context;

        // Every demanded scope must be granted. `Forbidden` rather than
        // `Unauthenticated`: the token was valid, it simply does not reach.
        if scopes
            .iter()
            .all(|demanded| credential.scopes().any(|held| held == demanded.name()))
        {
            Ok(())
        } else {
            Err(AuthRejection::forbidden())
        }
    }
}

/// Every verification failure is the same 401.
///
/// Expired, wrong issuer, wrong audience, bad signature: telling a caller which
/// one it was tells an attacker which tokens exist and which keys are live.
// By value for the reason the two `map_err` call sites above give: the
// combinator hands over the error, and discarding it is the whole point.
#[allow(clippy::needless_pass_by_value)]
fn unauthenticated_whatever<E>(error: E) -> AuthRejection {
    let _ = error;
    AuthRejection::unauthenticated()
}

// --- Signing in -----------------------------------------------------------

/// The one place a password is checked.
struct Passwords;

impl<C: Sync> Authenticator<Basic<Credentials>, C> for Passwords {
    type Error = AuthRejection;

    async fn authenticate(
        &self,
        presented: Presented<Credentials>,
        _: Head<'_>,
        context: &C,
    ) -> Result<Credentials, AuthRejection> {
        let _ = context;
        let presented = presented.require()?;

        // A real service compares against a password *hash* — argon2 or scrypt
        // — and Kynos ships neither, for the reason it ships no JWT verifier.
        // What it does ship is the comparison: `==` on a shared secret returns
        // at the first byte that differs, so how long it took says how much of
        // the guess was right.
        let known = matches!(presented.username(), "reporter" | "reader");
        let correct = constant_time_eq(presented.password().as_bytes(), b"correct-horse");

        // Both checks always run, so an unknown user and a wrong password take
        // the same path and the same time.
        if known && correct {
            Ok(presented)
        } else {
            Err(AuthRejection::unauthenticated())
        }
    }
}

// --- The application context ----------------------------------------------

/// One context, two schemes.
///
/// A router guarding a scheme this context cannot verify does not compile —
/// which is a different guarantee from a middleware that is simply absent at
/// run time.
#[derive(Provider)]
struct App {
    /// The authenticator for `AccessToken`, and handed out as well, since
    /// `sign_in` mints with it: `provided` opts it back in.
    #[provide(authenticates = AccessToken, provided)]
    keys: Keys,
    /// Only ever borrowed as the authenticator, so it need not be `Clone`.
    #[provide(authenticates = Basic<Credentials>)]
    passwords: Passwords,
}

// --- The operations -------------------------------------------------------

/// Exchanges a password for a token.
///
/// Guarded by `Auth<Basic<..>>`, so the operation that *issues* a credential is
/// itself described as requiring one — which is what stops a token endpoint
/// quietly becoming the unauthenticated hole in an otherwise guarded API.
#[kynos::post("/session")]
async fn sign_in(
    Auth(credentials): Auth<Basic<Credentials>>,
    Inject(keys): Inject<Keys>,
) -> Json<Token> {
    // The scopes a caller gets are the service's decision, not the caller's.
    let scopes = if credentials.username() == "reporter" {
        "reports:read"
    } else {
        ""
    };

    Json(Token {
        access_token: keys.issue(credentials.username(), scopes),
        token_type: "Bearer".to_owned(),
        expires_in: TOKEN_LIFETIME,
    })
}

/// Reads the caller's own subject.
#[kynos::get("/me")]
async fn me(Auth(claims): Auth<AccessToken>) -> Json<Subject> {
    Json(Subject {
        subject: claims.sub,
    })
}

/// What `/me` returns.
#[derive(Schema, Serialize)]
struct Subject {
    subject: String,
}

/// Reads reports, which needs a scope the token has to carry.
#[kynos::get("/reports")]
async fn reports(caller: Scoped<AccessToken, ReadReports>) -> NoContent {
    let _ = caller.into_inner();
    NoContent
}

/// A feed that is richer when the caller identified themselves.
#[kynos::get("/feed")]
async fn feed(caller: MaybeAuth<AccessToken>) -> Json<Subject> {
    Json(Subject {
        subject: caller
            .into_inner()
            .map_or_else(|| "anonymous".to_owned(), |claims| claims.sub),
    })
}

/// Keeps a note, which only a caller holding a token may send.
#[kynos::post("/notes")]
async fn note(Auth(claims): Auth<AccessToken>, Text(note): Text) -> NoContent {
    let _ = (claims, note);
    NoContent
}

/// The whole API, built over a seeded key store.
fn service() -> kynos::Result<Service<App>> {
    let router = Router::<App>::new()
        // A token response is a credential, and RFC 6749 section 5.1 forbids
        // every cache between here and the client from storing one.
        // `SecurityHeaders` sends `Cache-Control: no-store` and declares it, at
        // group scope so only the operation that issues a token says so.
        .group(
            Group::new("/")
                .intercept(SecurityHeaders::new())
                .mount(kynos::routes![sign_in]),
        )
        // The guard first, then the limit: an anonymous caller is refused
        // from the head, before the limit reads the body it sent.
        .group(
            Group::new("/")
                .guard_first()
                .intercept(BodySize::new(64 * 1024))
                .mount(kynos::routes![note]),
        )
        .mount(kynos::routes![me, reports, feed]);

    let context = App {
        keys: Keys::seeded(),
        passwords: Passwords,
    };

    router.build(context)
}

#[tokio::main]
async fn main() -> kynos::Result<()> {
    let service = service()?;

    println!("{}", service.openapi().to_json()?);

    Server::new(service)
        .bind((Ipv4Addr::UNSPECIFIED, 3000))
        .serve()
        .await?;
    Ok(())
}

// --- The tests ------------------------------------------------------------

/// What a token response tells the caches between the client and here.
#[cfg(test)]
mod tests {
    use kynos::http::{HeaderValue, Method, Request, StatusCode, body::Body, header};

    use super::*;

    /// RFC 6749 section 5.1: a response carrying a token is never stored.
    #[tokio::test]
    async fn a_token_response_is_not_stored() {
        let service = service().expect("a valid router");

        let mut request = Request::new(Body::empty());
        *request.method_mut() = Method::POST;
        *request.uri_mut() = "/session".parse().expect("a path");
        request.headers_mut().insert(
            header::AUTHORIZATION,
            // `reporter:correct-horse`
            HeaderValue::from_static("Basic cmVwb3J0ZXI6Y29ycmVjdC1ob3JzZQ=="),
        );

        let response = service.call(request).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CACHE_CONTROL),
            Some(&HeaderValue::from_static("no-store")),
        );
    }
}
