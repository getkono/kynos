//! What it means for two declarations to disagree about one operation.
//!
//! Two interceptors that disagree are refused at compile time wherever the
//! types being joined hold both. Where one is an operation's own and no type
//! holds it beside the other, the router refuses the pair as it is built, with
//! [`RouterError::InterceptorsCollide`]: an operation's interceptor against
//!
//! - a [`Group::intercept`] written after the `mount` it came in through;
//! - an interceptor of any router over the group it is mounted in; and
//! - any scope's, where it was [pushed][push] into an `Endpoints`.
//!
//! [`ContributionConflict`] is neither: two declarations claiming one security
//! scheme name with different schemes, also reported while the router is
//! built.
//!
//! [push]: crate::router::endpoint::set::Endpoints::push
//! [`Group::intercept`]: crate::router::group::Group::intercept
//! [`RouterError::InterceptorsCollide`]: crate::router::error::RouterError::InterceptorsCollide

use kynos_openapi::ComponentName;

/// Two contributions to the description disagreed about the same part of it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ContributionConflict {
    /// Two different security schemes were registered under one component name.
    #[error("two different security schemes are registered under the name `{name}`")]
    SecurityScheme {
        /// The contested component name.
        name: ComponentName,
    },
}
