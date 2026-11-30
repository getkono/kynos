//! Authentication and authorization, described by construction.
//!
//! The single rule here: **a [`Guard`] is the only way to guard an operation**.
//!
//! Requiring a credential and declaring it are the same act, so enforcement and
//! the description cannot drift apart.
//!
//! # One guard per operation
//!
//! A guard is a handler's first argument, and a handler takes at most one: two
//! would both be enforced while OpenAPI read their requirements as "either".
//! Schemes combine inside the guard's type parameter instead — see
//! [`requirement`].
//!
//! # How this module is laid out
//!
//! The traits live here; [`auth`] holds the guards a handler takes a verified
//! credential in, [`requirement`] the ways schemes combine inside one, and
//! [`schemes`] the schemes Kynos can describe without a derive.

/// Implements every trait `#[derive]` would for a marker whose one field is a
/// `PhantomData` over its parameters, bounding none of them.
///
/// A derive bounds each parameter even where only the `PhantomData` holds it,
/// so a claims or scope type deriving nothing would strip the marker of every
/// trait. `Debug` prints the `PhantomData` as a derive does.
macro_rules! phantom_traits {
    ($($name:ident<$($param:ident),+>),+ $(,)?) => {$(
        impl<$($param),+> Clone for $name<$($param),+> {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl<$($param),+> Copy for $name<$($param),+> {}

        impl<$($param),+> ::std::fmt::Debug for $name<$($param),+> {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                formatter.debug_tuple(stringify!($name)).field(&self.0).finish()
            }
        }

        impl<$($param),+> Default for $name<$($param),+> {
            fn default() -> Self {
                Self(::std::marker::PhantomData)
            }
        }

        impl<$($param),+> PartialEq for $name<$($param),+> {
            fn eq(&self, _: &Self) -> bool {
                true
            }
        }

        impl<$($param),+> Eq for $name<$($param),+> {}

        impl<$($param),+> PartialOrd for $name<$($param),+> {
            fn partial_cmp(&self, other: &Self) -> Option<::std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }

        impl<$($param),+> Ord for $name<$($param),+> {
            fn cmp(&self, _: &Self) -> ::std::cmp::Ordering {
                ::std::cmp::Ordering::Equal
            }
        }

        impl<$($param),+> ::std::hash::Hash for $name<$($param),+> {
            fn hash<H: ::std::hash::Hasher>(&self, _: &mut H) {}
        }
    )+};
}

pub mod auth;
pub mod carrier;
pub mod requirement;
pub mod schemes;

use std::future::Future;

use kynos_openapi::Parameter;

use crate::{
    error::{problem::IntoProblem, rejection::AuthRejection},
    extract::describe::Describe,
    http::Parts,
    response::{IntoResponse, Responses},
    router::operation::OperationCx,
    schema::registry::Registry,
};

/// What closes the set of guards.
mod sealed {
    /// The private supertrait.
    pub trait Sealed {}
}

/// A handler argument that enforces a security requirement.
///
/// Sealed, and implemented by [`Auth`](auth::Auth),
/// [`MaybeAuth`](auth::MaybeAuth) and [`Scoped`](auth::Scoped). A guard is not
/// a [`FromRequestParts`](crate::extract::FromRequestParts): it has a slot of
/// its own, the first, the way a body has the last. A
/// [`Handler`](crate::handler::Handler) is implemented for functions with that
/// slot and for functions without it, and for nothing with two, so a second
/// guard is a compile error.
///
/// ```no_run
/// # use kynos::{
/// #     error::rejection::AuthRejection,
/// #     extract::params::path::Path,
/// #     security::{Authenticates, Authenticator, Head, auth::Auth, schemes::Bearer},
/// #     security::carrier::{BearerToken, presented::Presented},
/// # };
/// # struct Tokens;
/// # impl<C: Sync> Authenticator<Bearer, C> for Tokens {
/// #     type Error = AuthRejection;
/// #     async fn authenticate(
/// #         &self, _: Presented<BearerToken>, _: Head<'_>, _: &C,
/// #     ) -> Result<String, AuthRejection> {
/// #         Err(AuthRejection::unauthenticated())
/// #     }
/// # }
/// # struct App;
/// # impl Authenticates<Bearer> for App {
/// #     type Authenticator = Tokens;
/// #     fn authenticator(&self) -> &Tokens { &Tokens }
/// # }
/// # #[derive(kynos::Schema, kynos::PathParams)]
/// # struct Id { id: u64 }
/// # fn is_handler<C, A, H: kynos::handler::Handler<C, A>>(_: H) {}
/// async fn read(caller: Auth<Bearer>, Path(id): Path<Id>) {}
///
/// is_handler::<App, _, _>(read);
/// ```
///
/// The guard comes first:
///
/// ```compile_fail
/// # use kynos::{
/// #     error::rejection::AuthRejection,
/// #     extract::params::path::Path,
/// #     security::{Authenticates, Authenticator, Head, auth::Auth, schemes::Bearer},
/// #     security::carrier::{BearerToken, presented::Presented},
/// # };
/// # struct Tokens;
/// # impl<C: Sync> Authenticator<Bearer, C> for Tokens {
/// #     type Error = AuthRejection;
/// #     async fn authenticate(
/// #         &self, _: Presented<BearerToken>, _: Head<'_>, _: &C,
/// #     ) -> Result<String, AuthRejection> {
/// #         Err(AuthRejection::unauthenticated())
/// #     }
/// # }
/// # struct App;
/// # impl Authenticates<Bearer> for App {
/// #     type Authenticator = Tokens;
/// #     fn authenticator(&self) -> &Tokens { &Tokens }
/// # }
/// # #[derive(kynos::Schema, kynos::PathParams)]
/// # struct Id { id: u64 }
/// # fn is_handler<C, A, H: kynos::handler::Handler<C, A>>(_: H) {}
/// async fn read(Path(id): Path<Id>, caller: Auth<Bearer>) {}
///
/// is_handler::<App, _, _>(read);
/// ```
///
/// And comes once. Two schemes are one guard's
/// [`AnyOf`](requirement::AnyOf) or [`AllOf`](requirement::AllOf):
///
/// ```compile_fail
/// # use kynos::{
/// #     error::rejection::AuthRejection,
/// #     security::{Authenticates, Authenticator, Head, auth::Auth, schemes::Bearer},
/// #     security::carrier::{BearerToken, presented::Presented},
/// # };
/// # struct Tokens;
/// # impl<C: Sync> Authenticator<Bearer, C> for Tokens {
/// #     type Error = AuthRejection;
/// #     async fn authenticate(
/// #         &self, _: Presented<BearerToken>, _: Head<'_>, _: &C,
/// #     ) -> Result<String, AuthRejection> {
/// #         Err(AuthRejection::unauthenticated())
/// #     }
/// # }
/// # struct App;
/// # impl Authenticates<Bearer> for App {
/// #     type Authenticator = Tokens;
/// #     fn authenticator(&self) -> &Tokens { &Tokens }
/// # }
/// # fn is_handler<C, A, H: kynos::handler::Handler<C, A>>(_: H) {}
/// async fn read(caller: Auth<Bearer>, again: Auth<Bearer>) {}
///
/// is_handler::<App, _, _>(read);
/// ```
pub trait Guard<C>: sealed::Sealed + Describe + Sized + Send + 'static {
    /// How this guard refuses.
    ///
    /// The guard's own [`Describe`] declares its refusals, from its schemes,
    /// rather than this type's [`Responses`]: the type knows no scheme, so it
    /// cannot leave out the 403 of one that never sets
    /// [`FORBIDS`](SecurityScheme::FORBIDS).
    type Rejection: IntoResponse + Responses;

    /// Describes the guard on an operation served with context `C`: its
    /// [`Describe`], and the responses of the error its schemes'
    /// authenticators fail with, which only `C` names.
    ///
    /// Not part of the stable API: a [`Handler`](crate::handler::Handler)
    /// describes its guard through this.
    #[doc(hidden)]
    fn __describe(operation: &mut OperationCx<'_>);

    /// Checks the request head, yielding the verified credential.
    ///
    /// Runs before every other argument is extracted, and reads the head
    /// without changing it.
    fn guard(
        parts: &Parts,
        context: &C,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send;
}

/// A guard run ahead of its operation's interceptors, waiting in the request's
/// extensions for the handler's guard slot.
///
/// Only this crate names it, so nothing outside can forge an admission. A
/// clone is empty: a copy of the request is not the request the guard
/// admitted, and its handler checks again.
pub(crate) struct Admitted<G>(std::sync::Mutex<Option<G>>);

impl<G> Clone for Admitted<G> {
    fn clone(&self) -> Self {
        Self(std::sync::Mutex::new(None))
    }
}

/// Runs guard `G` on `parts`, keeping what it admits for [`admitted`] to take;
/// its rejection's response where it refuses.
pub(crate) async fn guard_ahead<C, G: Guard<C>>(
    parts: &mut Parts,
    context: &C,
) -> Option<crate::http::Response> {
    match G::guard(parts, context).await {
        Ok(guard) => {
            admit(&mut parts.extensions, guard);
            None
        }
        Err(rejection) => Some(rejection.__into_response_for(parts)),
    }
}

/// Keeps `guard` in `extensions` as what admitted the request.
pub(crate) fn admit<G: Send + 'static>(extensions: &mut crate::http::Extensions, guard: G) {
    extensions.insert(Admitted(std::sync::Mutex::new(Some(guard))));
}

/// The guard [`guard_ahead`] admitted this request with, taken off it.
pub(crate) fn admitted<C, G: Guard<C>>(parts: &mut Parts) -> Option<G> {
    let Admitted(slot) = parts.extensions.remove::<Admitted<G>>()?;
    // Only a `read` handed to `peek_admitted` can panic while the slot is
    // held, and that unwinds the request before its handler takes the slot.
    slot.into_inner().ok().flatten()
}

/// What `read` makes of the guard [`guard_ahead`] admitted this request with,
/// leaving it for the handler; `None` where no guard of type `G` ran ahead of
/// the caller, or the request is a copy of the one it admitted.
pub(crate) fn peek_admitted<G: Send + 'static, R>(
    extensions: &crate::http::Extensions,
    read: impl FnOnce(&G) -> R,
) -> Option<R> {
    let Admitted(slot) = extensions.get::<Admitted<G>>()?;
    let guard = slot.lock().ok()?;
    guard.as_ref().map(read)
}

/// Compares two secrets without returning on the first byte that differs.
///
/// An ordinary `==` on a shared secret returns at the first difference, so its
/// timing says how much of a guess was right. Reach for this wherever an
/// [`Authenticator`] compares a credential against a value it holds -- an API
/// key against a table, a password against a stored one.
///
/// # What this does not promise
///
/// **The lengths are compared first, and a difference returns immediately.** A
/// secret's length is fixed by the scheme that issued it, so it is not secret.
///
/// **The guarantee is best-effort.** Every byte is folded into one accumulator
/// hidden behind [`black_box`](core::hint::black_box), which stops the loop
/// becoming an early return; a hard guarantee would need inline assembly, which
/// `unsafe_code = "forbid"` rules out.
///
/// ```
/// use kynos::security::constant_time_eq;
///
/// assert!(constant_time_eq(b"a-shared-secret", b"a-shared-secret"));
/// assert!(!constant_time_eq(b"a-shared-secret", b"a-shared-secre!"));
/// assert!(!constant_time_eq(b"short", b"longer"));
/// ```
#[must_use]
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }

    let difference = left
        .iter()
        .zip(right)
        .fold(0u8, |difference, (left, right)| difference | (left ^ right));

    core::hint::black_box(difference) == 0
}

/// A security scheme, as a type.
///
/// Derived with `#[derive(SecurityScheme)]` on a unit struct:
///
/// ```
/// # #[cfg(feature = "macros")]
/// # {
/// use kynos::SecurityScheme;
///
/// #[derive(SecurityScheme)]
/// #[security(bearer(format = "JWT"))]
/// struct AccessToken;
/// # }
/// ```
///
/// The scheme registers itself under [`NAME`](SecurityScheme::NAME) in
/// `components.securitySchemes` the first time an [`Auth`](auth::Auth) referencing it is
/// described.
pub trait SecurityScheme: Send + Sync + 'static {
    /// The component name this scheme is registered under.
    const NAME: &'static str;

    /// Whether the store this scheme's credential is checked against can be
    /// unreachable: `true` declares a 503, with an optional `Retry-After`, on
    /// every operation a guard naming it guards, and lets an [`Authenticator`]
    /// return [`AuthRejection::unavailable`] for it. `#[security(unavailable)]`
    /// sets it on a derived scheme; [`schemes`]' built-ins leave it `false`.
    const MAY_BE_UNAVAILABLE: bool = false;

    /// Whether this scheme's [`Authenticator`] can refuse a valid credential:
    /// `false` drops the 403 from every operation an [`Auth`](auth::Auth) or
    /// [`MaybeAuth`](auth::MaybeAuth) naming only such schemes guards, for a
    /// shared token that is right or wrong and grants nothing beyond itself.
    ///
    /// A promise the type system does not hold: an [`AuthRejection::forbidden`]
    /// from such a scheme's authenticator is a status the description does not
    /// name, which the conformance harness reports. Its default
    /// [`scopes`](SecurityScheme::scopes) should stay empty, since refusing one
    /// is a 403. A [`Scoped`](auth::Scoped) argument declares the 403 whatever
    /// this says, since it demands scopes an authorizer may refuse.
    /// `#[security(forbids = false)]` clears it on a derived scheme; [`schemes`]'
    /// built-ins leave it `true`.
    const FORBIDS: bool = true;

    /// What a successful authentication yields to the handler.
    ///
    /// `'static`, as the scheme itself is, so a guard run ahead of an
    /// operation's interceptors can hand it on in the request's extensions.
    type Credential: Send + 'static;

    /// What one scope of this scheme is, as a value.
    ///
    /// Named once, here, so every [`Scopes`](auth::Scopes) set a
    /// [`Scoped`](auth::Scoped) argument pairs with this scheme is checked
    /// against it at compile time, and
    /// [`Authorizer::authorize`] receives the demanded scopes as this type
    /// rather than as strings to parse back. [`Unscoped`] where the scheme
    /// demands none.
    type Scope: Scope;

    /// The scheme's description.
    fn describe() -> kynos_openapi::SecurityScheme;

    /// The scopes this scheme requires by default.
    ///
    /// Declared on every requirement naming the scheme, and handed to
    /// [`Authorizer::authorize`] by every guard naming it, so a credential
    /// lacking one is refused wherever the description says it is demanded.
    /// A scheme with none is never authorized but by a
    /// [`Scoped`](auth::Scoped) argument. OAuth 2.0 and OpenID
    /// Connect call them scopes; OpenAPI lets any other scheme list role names
    /// here instead.
    // Its one mutant is another empty slice, which is this one.
    #[cfg_attr(test, mutants::skip)]
    #[must_use]
    fn scopes() -> &'static [Self::Scope] {
        &[]
    }

    /// The `WWW-Authenticate` challenge sent with a 401, if this scheme has
    /// one.
    ///
    /// Declared on the scheme so the challenge in the description and the one
    /// on the wire are one string. RFC 9110 section 15.5.2 requires one on
    /// every 401, so every scheme in [`schemes`] and every derived kind names
    /// one, a derived `http` kind sending its own `scheme` token; the default
    /// of none is only for a scheme whose challenge the application alone can
    /// state.
    #[must_use]
    fn challenge() -> Option<&'static str> {
        None
    }

    /// The `WWW-Authenticate` challenge sent with a 403 refusing a scope, if
    /// this scheme has one.
    ///
    /// RFC 6750 section 3.1 defines `Bearer error="insufficient_scope"` for a
    /// bearer token lacking a scope the request demands, so
    /// [`Bearer`](schemes::Bearer) and a derived `bearer`, `oauth2` or
    /// `openid_connect` scheme answer that. Any other scheme has no registered
    /// error to send. Only a refusal from [`Authorizer::authorize`] carries
    /// it; a 403 from [`Authenticator::authenticate`] declines a credential
    /// rather than a scope, and sends none.
    #[must_use]
    fn insufficient_scope_challenge() -> Option<&'static str> {
        None
    }

    /// The request headers this scheme's carrier reads beside its
    /// credential, as header parameters.
    ///
    /// Declared on every operation a guard naming the scheme covers, so a
    /// header the guard depends on — a signature over the request, say — is in
    /// the description without a handler argument that only declares it. A
    /// guard that admits a request without this scheme's credential —
    /// [`MaybeAuth`](auth::MaybeAuth), or an [`AnyOf`](requirement::AnyOf)
    /// alternative — declares each as not required.
    ///
    /// `#[security(..., reads = T)]` writes this from a header group `T` and
    /// reads `T` beside the credential; a hand-written
    /// [`Carries`](carrier::Carries) that reads more than its credential
    /// declares it here. The default reads nothing more.
    // Its one viable mutant is another empty list, which is this one.
    #[cfg_attr(test, mutants::skip)]
    #[must_use]
    fn reads(registry: &mut Registry) -> Vec<Parameter> {
        let _ = registry;
        Vec::new()
    }
}

/// One scope a [`SecurityScheme`] can demand, as a value.
///
/// A scheme names its scope type once, as
/// [`SecurityScheme::Scope`], and a [`Scoped`](auth::Scoped) argument pairing
/// it with a [`Scopes`](auth::Scopes) set of another type does not compile. A
/// misspelt scope is an unknown variant rather than a string no authorizer
/// recognises; [`name`](Scope::name) is the one place it becomes a string,
/// for the description and for comparing against what a token carries.
///
/// `#[derive(kynos::Scope)]` writes `name` from the name serde writes each
/// variant under, so on an enum deriving serde the scopes a configuration
/// parses are the ones a token carries. A keyless enum whose serde is written
/// by hand derives its variant identifiers instead, which nothing compares
/// with its serde names; such an enum implements `Scope` by hand, as here:
///
/// ```
/// use kynos::security::Scope;
///
/// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// enum Grant {
///     ReadReports,
///     Admin,
/// }
///
/// impl Scope for Grant {
///     fn name(&self) -> &'static str {
///         match self {
///             Self::ReadReports => "reports:read",
///             Self::Admin => "admin",
///         }
///     }
/// }
///
/// assert_eq!(Grant::ReadReports.name(), "reports:read");
/// ```
///
/// `Clone`, so a [`Scoped`](auth::Scoped) argument can join its scheme's
/// default scopes and its set's into the one slice
/// [`Authorizer::authorize`] receives.
pub trait Scope: Clone + Send + Sync + 'static {
    /// The scope as a description and a token spell it.
    fn name(&self) -> &'static str;
}

/// The [`Scope`] of a scheme that demands none.
///
/// Uninhabited, so a scope set over it is empty and a scheme declaring it has
/// no scope to name. The scope type of [`schemes`]' built-ins by default, and
/// of a derived scheme that names no `scope = Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Unscoped {}

impl Scope for Unscoped {
    // Uninhabited, so no test can call it and every mutant survives.
    #[cfg_attr(test, mutants::skip)]
    fn name(&self) -> &'static str {
        match *self {}
    }
}

/// The head of the request a credential arrived on, borrowed.
///
/// What an [`Authenticator`] reads beside the credential: the request line, the
/// connection, the client the router resolved, a header a check over the
/// request depends on. The credential itself arrives as
/// [`Presented`](carrier::presented::Presented), read by the scheme's own
/// carrier from the field its description advertises; reading it again from
/// [`headers`](Self::headers) would be reading a field no description names.
///
/// `Copy`, and borrowed for as long as the authentication runs.
#[derive(Clone, Copy, Debug)]
pub struct Head<'a> {
    /// The request head.
    parts: &'a Parts,
}

impl<'a> Head<'a> {
    /// The head of the request `parts` holds.
    ///
    /// The guard builds one for each authentication; this is for calling an
    /// [`Authenticator`] directly, from a test.
    #[must_use]
    pub const fn new(parts: &'a Parts) -> Self {
        Self { parts }
    }

    /// The request method.
    #[must_use]
    pub fn method(&self) -> &'a crate::http::Method {
        &self.parts.method
    }

    /// The request target.
    #[must_use]
    pub fn uri(&self) -> &'a crate::http::Uri {
        &self.parts.uri
    }

    /// Every request header field, the credential's own included.
    #[must_use]
    pub fn headers(&self) -> &'a crate::http::HeaderMap {
        &self.parts.headers
    }

    /// The connection the request arrived on, where the server recorded one.
    #[must_use]
    pub fn connection(&self) -> Option<&'a crate::extract::connection::Connection> {
        self.parts.extensions.get()
    }

    /// The client and scheme the router resolved from the forwarding fields,
    /// under [`Router::trusted_proxies`](crate::Router::trusted_proxies).
    ///
    /// As [`Forwarded::of_parts`](crate::http::forwarded::Forwarded::of_parts)
    /// answers: `None` for a request the router did not route, which a guard
    /// the router runs never sees.
    #[must_use]
    pub fn forwarded(&self) -> Option<&'a crate::http::forwarded::Forwarded> {
        crate::http::forwarded::Forwarded::of_parts(self.parts)
    }

    /// The whole request head.
    ///
    /// For a check that reads one, such as
    /// [`Csrf::check`](crate::middleware::csrf::Csrf::check) or
    /// [`TrustedHosts::check`](crate::middleware::trusted_hosts::TrustedHosts::check).
    #[must_use]
    pub const fn parts(&self) -> &'a Parts {
        self.parts
    }
}

/// Verifies a credential.
///
/// The scheme says how a credential is *carried*; this says how it is
/// *checked*. Kynos ships no JWT verifier or session store: that is
/// application policy.
///
/// [`authenticate`](Authenticator::authenticate) receives the credential the
/// scheme's own carrier already read, as
/// [`Presented`](carrier::presented::Presented), so it never finds the
/// credential itself, and the request's [`Head`] beside it, for what a
/// decision about the credential depends on.
///
/// ```
/// use kynos::{
///     error::rejection::AuthRejection,
///     security::{Authenticator, Head, carrier::{BearerToken, presented::Presented}, schemes::Bearer},
/// };
///
/// struct Tokens;
///
/// impl<C: Sync> Authenticator<Bearer, C> for Tokens {
///     type Error = AuthRejection;
///
///     async fn authenticate(
///         &self,
///         presented: Presented<BearerToken>,
///         head: Head<'_>,
///         _: &C,
///     ) -> Result<String, AuthRejection> {
///         let token = match presented {
///             Presented::Present(token) => token,
///             // Counted, or logged with `head`, before it is refused.
///             Presented::Malformed(malformed) => return Err(malformed.into_rejection()),
///             // Only an optional carrier hands absence on.
///             Presented::Absent => return Err(AuthRejection::unauthenticated()),
///         };
///         let _ = head.method();
///         Ok(token.into_inner())
///     }
/// }
/// ```
pub trait Authenticator<S: carrier::Carries, C: Sync>: Send + Sync + 'static {
    /// What [`authenticate`](Authenticator::authenticate) and
    /// [`Authorizer::authorize`] fail with.
    ///
    /// [`AuthRejection`] where every failure is a 401, a 403 or the 503 of an
    /// unreachable store. The application's own `#[derive(ApiError)]` type
    /// where a failure is none of those — a lookup failing in a way that is no
    /// outage, which is a 500 — or where it should answer with the
    /// application's own problem. Such a type holds an `AuthRejection` in a
    /// transparent variant, which is the `From<AuthRejection>` this requires,
    /// so `?` carries [`Presented::require`](carrier::presented::Presented::require)'s
    /// 401 into it and a guard can answer its own 401 through it.
    ///
    /// A guard renders it as a handler's error is rendered, writing the
    /// scheme's challenge onto a 401 and a 403 as it does onto an
    /// `AuthRejection`'s, and declares every response it declares beside its
    /// own 401, 403 and 503 on each operation it guards. Every scheme one
    /// [`AnyOf`](requirement::AnyOf) or [`AllOf`](requirement::AllOf) names
    /// fails with the same one.
    ///
    /// ```
    /// # #[cfg(feature = "macros")]
    /// # {
    /// use kynos::{
    ///     ApiError,
    ///     error::rejection::AuthRejection,
    ///     security::{Authenticator, Head, carrier::{BearerToken, presented::Presented}, schemes::Bearer},
    /// };
    ///
    /// #[derive(Debug, thiserror::Error, ApiError)]
    /// enum SessionError {
    ///     #[error(transparent)]
    ///     Rejected(#[from] AuthRejection),
    ///
    ///     #[error("the session could not be read")]
    ///     #[problem(status = 500)]
    ///     Unreadable,
    /// }
    ///
    /// struct Sessions;
    ///
    /// impl<C: Sync> Authenticator<Bearer, C> for Sessions {
    ///     type Error = SessionError;
    ///
    ///     async fn authenticate(
    ///         &self,
    ///         presented: Presented<BearerToken>,
    ///         _: Head<'_>,
    ///         _: &C,
    ///     ) -> Result<String, SessionError> {
    ///         let token = presented.require()?;
    ///         match token.into_inner() {
    ///             token if token.is_ascii() => Ok(token),
    ///             _ => Err(SessionError::Unreadable),
    ///         }
    ///     }
    /// }
    /// # }
    /// ```
    type Error: IntoProblem + IntoResponse + Responses + From<AuthRejection> + Send + 'static;

    /// Checks the credential this request presented.
    ///
    /// Return [`AuthRejection::unauthenticated`] when the credential is invalid
    /// and [`AuthRejection::forbidden`] when it is valid but the application
    /// refuses it anyway — a suspended account is a *valid* credential the
    /// application declines, which is a 403 and not a 401. Such a refusal is
    /// the application's own, so [`AuthRejection::forbidden_as`] names it where
    /// there is a problem type for it, exactly as in
    /// [`Authorizer::authorize`]. The challenge is left unset:
    /// [`Auth`](auth::Auth) attaches
    /// [`challenge`](SecurityScheme::challenge) on the way out, so the wire and
    /// the description cannot name different ones.
    ///
    /// A store that cannot be reached is neither: [`AuthRejection::unavailable`].
    /// A failure that is no verdict on the credential and no outage either is
    /// the application's own [`Error`](Authenticator::Error), such as a 500.
    ///
    /// A [`Malformed`](carrier::presented::Presented::Malformed) credential
    /// reaches here under a guard over this scheme alone, so its refusal is
    /// this method's to name, count and log;
    /// [`Presented::require`](carrier::presented::Presented::require) refuses
    /// it, and absence, with the 401 the guard would answer. A combination
    /// asks only the schemes it gets to: an
    /// [`AnyOf`](requirement::AnyOf) stops at the first alternative
    /// satisfied, and an [`AllOf`](requirement::AllOf) answers a 401 before
    /// any authenticator runs when one of its credentials is absent, and
    /// asks no scheme after the first one refused.
    ///
    /// An [`Absent`](carrier::presented::Presented::Absent) credential never
    /// reaches here — that is [`Auth`](auth::Auth)'s 401 and
    /// [`MaybeAuth`](auth::MaybeAuth)'s anonymity — unless the scheme sets
    /// [`Carries::OPTIONAL`](carrier::Carries::OPTIONAL), which
    /// `carrier = optional` does. Absence is then this method's to admit, for
    /// a deployment configured with no credentials, or to refuse.
    fn authenticate(
        &self,
        presented: carrier::presented::Presented<S::Presented>,
        head: Head<'_>,
        context: &C,
    ) -> impl Future<Output = Result<S::Credential, Self::Error>> + Send;
}

/// Checks an authenticated credential's scopes.
///
/// Implemented for every [`Authenticator`] of a scheme whose
/// [`Scope`](SecurityScheme::Scope) is [`Unscoped`], admitting every
/// credential: no scope of such a scheme can be demanded, so there is nothing
/// to refuse. A scheme with a scope type of its own has no such impl, and a
/// context [`Authenticates`] it only once its authenticator implements this
/// too, so a scope check cannot be forgotten.
///
/// `P` is always the scheme's own scope type, which the `where` clause holds
/// it to. It is spelled out in the impl rather than read off `S` because the
/// compiler tells two impls apart by their headers alone: an impl naming
/// `Grant` cannot overlap the one every [`Unscoped`] scheme's authenticator
/// has, whatever `S` is. So one authorizer may also serve every scheme sharing
/// a scope type, as `impl<S, C> Authorizer<S, C, Grant>`.
///
/// ```
/// use kynos::{
///     error::rejection::AuthRejection,
///     security::{Authenticator, Authorizer, Head, Scope, schemes::Bearer},
///     security::carrier::{BearerToken, presented::Presented},
/// };
///
/// #[derive(Clone, Copy)]
/// enum Grant {
///     ReadReports,
/// }
///
/// impl Scope for Grant {
///     fn name(&self) -> &'static str {
///         "reports:read"
///     }
/// }
///
/// struct Tokens;
///
/// impl<C: Sync> Authenticator<Bearer<String, Grant>, C> for Tokens {
///     type Error = AuthRejection;
///
///     async fn authenticate(
///         &self,
///         presented: Presented<BearerToken>,
///         _: Head<'_>,
///         _: &C,
///     ) -> Result<String, AuthRejection> {
///         Ok(presented.require()?.into_inner())
///     }
/// }
///
/// impl<C: Sync> Authorizer<Bearer<String, Grant>, C, Grant> for Tokens {
///     async fn authorize(&self, subject: &String, scopes: &[Grant], _: &C) -> Result<(), AuthRejection> {
///         let granted = scopes.iter().all(|scope| match scope {
///             Grant::ReadReports => subject == "auditor",
///         });
///         if granted { Ok(()) } else { Err(AuthRejection::forbidden()) }
///     }
/// }
/// ```
///
/// An unscoped scheme's authenticator is already one, and writing it again
/// overlaps that impl:
///
/// ```compile_fail
/// use kynos::{
///     error::rejection::AuthRejection,
///     security::{Authenticator, Authorizer, Head, Unscoped, schemes::Bearer},
///     security::carrier::{BearerToken, presented::Presented},
/// };
///
/// struct Tokens;
///
/// impl<C: Sync> Authenticator<Bearer, C> for Tokens {
///     type Error = AuthRejection;
///
///     async fn authenticate(
///         &self,
///         presented: Presented<BearerToken>,
///         _: Head<'_>,
///         _: &C,
///     ) -> Result<String, AuthRejection> {
///         Ok(presented.require()?.into_inner())
///     }
/// }
///
/// impl<C: Sync> Authorizer<Bearer, C, Unscoped> for Tokens {
///     async fn authorize(&self, _: &String, _: &[Unscoped], _: &C) -> Result<(), AuthRejection> {
///         Ok(())
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not authorize the `{P}` scopes of `{S}`",
    label = "no `Authorizer<{S}, {C}, {P}>` impl",
    note = "a scheme whose `Scope` is not `Unscoped` needs \
            `impl Authorizer<{S}, {C}, {P}> for {Self}` beside its `Authenticator` impl"
)]
pub trait Authorizer<S, C: Sync, P>: Authenticator<S, C>
where
    S: carrier::Carries + SecurityScheme<Scope = P>,
{
    /// Checks that an authenticated credential has every requested scope.
    ///
    /// `scopes` are the scheme's own [`Scope`](SecurityScheme::Scope) values,
    /// so a scope this method does not handle is a non-exhaustive `match`
    /// rather than a string it silently skips.
    ///
    /// A refusal is [`AuthRejection::forbidden`], or
    /// [`AuthRejection::forbidden_as`] where the application has a problem type
    /// for the rule that refused, and [`AuthRejection::unavailable`] or the
    /// application's own [`Error`](Authenticator::Error) as in
    /// [`authenticate`](Authenticator::authenticate), whose error this shares.
    fn authorize(
        &self,
        credential: &S::Credential,
        scopes: &[P],
        context: &C,
    ) -> impl Future<Output = Result<(), <Self as Authenticator<S, C>>::Error>> + Send;
}

impl<S, C, A> Authorizer<S, C, Unscoped> for A
where
    S: carrier::Carries + SecurityScheme<Scope = Unscoped>,
    C: Sync,
    A: Authenticator<S, C>,
{
    /// Admits: an [`Unscoped`] slice is empty.
    fn authorize(
        &self,
        _: &S::Credential,
        _: &[Unscoped],
        _: &C,
    ) -> impl Future<Output = Result<(), A::Error>> + Send {
        std::future::ready(Ok(()))
    }
}

/// An application context that supplies an authenticator for scheme `S`.
///
/// A router using `Auth<S>` cannot be mounted with a context that does not
/// prove it can authenticate `S`, and, for a scheme with scopes, authorize
/// them: the authenticator is an [`Authorizer`], which every authenticator of
/// an [`Unscoped`] scheme already is.
///
/// A context holding its authenticator as a field need not write this:
/// `#[provide(authenticates = S)]` on that field of a `#[derive(Provider)]`
/// context emits it.
pub trait Authenticates<S: carrier::Carries>: Sync + Sized {
    /// The concrete authenticator owned by this context.
    type Authenticator: Authorizer<S, Self, S::Scope>;

    /// Borrows the authenticator used for this scheme.
    fn authenticator(&self) -> &Self::Authenticator;
}

#[cfg(test)]
mod tests;
