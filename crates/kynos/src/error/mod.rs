//! Errors, and the one recommended way to represent them on the wire.
//!
//! Kynos uses [RFC 9457 problem details] for every error it produces, and
//! `#[derive(ApiError)]` produces them for yours, so a client can handle
//! failures generically.
//!
//! This covers the framework's *own* rejections: a body that fails to parse is
//! a problem document in the operation's `responses`, because every
//! extractor's rejection must implement
//! [`Responses`](crate::response::Responses) — see
//! [Rejections describe themselves too](crate::extract#rejections-describe-themselves-too).
//!
//! [RFC 9457 problem details]: https://www.rfc-editor.org/rfc/rfc9457
//!
//! # How this module is laid out
//!
//! [`Error`] is the framework's own build-time failure and lives here.
//! [`problem`] holds the wire representation every error takes,
//! [`rejection`] the ways a built-in extractor can fail, [`precondition`] the
//! 412 a handler refuses a failed precondition with, and [`members`] the
//! extension members an application adds to the problems Kynos renders itself.

pub mod members;
pub mod precondition;
pub mod problem;
pub mod rejection;

#[cfg(test)]
mod tests;

/// The result type used throughout the framework.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A failure raised by the framework itself, not by a handler.
///
/// These surface while a router is built or a server runs — never as the
/// answer to a request, where a [`Problem`](problem::Problem) is returned instead.
///
/// # What describing a router refuses first
///
/// [`Router::validate`](crate::router::Router::validate),
/// [`openapi`](crate::router::Router::openapi),
/// [`openapi_as`](crate::router::Router::openapi_as) and
/// [`build`](crate::router::Router::build) each refuse these before reporting
/// any violation: [`Middleware`](Error::Middleware) for an interceptor
/// configured with a combination it cannot honour, [`Link`](Error::Link) for a
/// `Link` to an operation no URI can be rendered for, and
/// [`InstantiationName`](Error::InstantiationName), [`Schema`](Error::Schema),
/// [`KeyPattern`](Error::KeyPattern) or [`Contribution`](Error::Contribution)
/// for an instantiation's name, a component name, map key `pattern` or
/// security scheme the registry refuses.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The router describes an API that OpenAPI cannot express, or expresses
    /// incorrectly.
    ///
    /// Every violation is named in the message, so this variant has no
    /// `source()`: a chain holds one error and validation produces a set.
    #[error(
        "the router does not describe a valid API:\n{}",
        violations.iter().map(|violation| format!("  {violation}")).collect::<Vec<_>>().join("\n")
    )]
    Invalid {
        /// Every violation found, most structural first.
        violations: Vec<kynos_openapi::Violation<crate::router::error::RouterError>>,
    },

    /// A path template was malformed, or collided with another.
    #[error(transparent)]
    Path(#[from] kynos_openapi::model::paths::template::InvalidPathTemplate),

    /// Two types claimed the same component name.
    #[error(transparent)]
    Schema(#[from] crate::schema::registry::SchemaConflict),

    /// A name [`Router::name_instantiation`](crate::router::Router::name_instantiation)
    /// declared could not be given.
    ///
    /// Boxed, for [`KeyPattern`](Error::KeyPattern)'s reason.
    #[error(transparent)]
    InstantiationName(#[from] Box<crate::schema::registry::InstantiationNameRefusal>),

    /// A map key type declared a `pattern` no check could enforce: one that
    /// does not translate from ECMA-262, or any pattern without the `pattern`
    /// feature.
    ///
    /// A field's pattern is refused by the derive at compile time; a key's is
    /// a run-time value, so this is the earliest it can be.
    ///
    /// Boxed, so a refusal that names three strings does not widen every
    /// `kynos::Result`.
    #[error(transparent)]
    KeyPattern(#[from] Box<crate::schema::registry::UnenforceableKeyPattern>),

    /// Two declarations claimed one security scheme name with different
    /// schemes.
    ///
    /// Raised while the router is built, so the conflict is caught before the
    /// service starts.
    #[error(transparent)]
    Contribution(#[from] crate::middleware::contribution::ContributionConflict),

    /// An interceptor was configured with a combination it cannot honour.
    ///
    /// This is one interceptor disagreeing with the protocol it implements,
    /// caught while the router is built.
    #[error(transparent)]
    Middleware(#[from] crate::middleware::MiddlewareError),

    /// An operation extracts a [`Link`](crate::extract::link::Link) to an
    /// operation the router cannot render a URI for.
    ///
    /// Boxed, for [`KeyPattern`](Error::KeyPattern)'s reason.
    #[error(transparent)]
    Link(#[from] Box<crate::extract::link::UnresolvedLink>),

    /// The description could not be emitted as JSON.
    #[error("the description could not be emitted as JSON")]
    Json(#[from] serde_json::Error),

    /// A built service's description was to be edited, mutual TLS by
    /// `Server::prepare` or the flags `into_tower_unchecked` adds, while a
    /// clone of the service is still alive and its router mounts a docs
    /// reference.
    ///
    /// Every clone serves the reference's one set of bytes, so the edit would
    /// leave the other clone's `openapi()` disagreeing with what it serves.
    /// Drop the other clones first, or build the router a second time.
    #[cfg(all(feature = "docs", any(feature = "tls", feature = "unchecked")))]
    #[error(
        "the description cannot be edited while another clone of the service serves its docs reference"
    )]
    DescriptionShared,

    /// The description could not be emitted as YAML.
    #[cfg(feature = "yaml")]
    #[error(transparent)]
    Yaml(#[from] kynos_openapi::emit::yaml::YamlError),

    /// The server configuration or transport failed.
    #[cfg(feature = "server")]
    #[error(transparent)]
    Server(#[from] crate::server::error::ServerError),
}

/// Lets `?` carry a TLS failure out of a `kynos::Result` function, through
/// [`Error::Server`].
#[cfg(feature = "tls")]
impl From<crate::server::tls::error::TlsError> for Error {
    fn from(error: crate::server::tls::error::TlsError) -> Self {
        Self::Server(error.into())
    }
}
