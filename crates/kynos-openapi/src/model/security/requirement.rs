//! The Security Requirement Object.

use serde::{Deserialize, Serialize};

use crate::Map;

/// The security schemes that must be satisfied to invoke an operation.
///
/// Each key names a scheme in
/// [`Components::security_schemes`](crate::Components::security_schemes); from
/// OpenAPI 3.2 a key may instead be the URI of a Security Scheme Object, though
/// a key matching a component name is always that component. The value lists
/// the scope names required for an `oauth2` or `openIdConnect` scheme, and for
/// any other scheme type the role names required, which the specification
/// leaves undefined in-band. Either list may be empty. All entries in one
/// requirement must be satisfied together;
/// a list of requirements is satisfied when any one of them is.
///
/// An empty requirement means anonymous access is permitted.
///
/// This object carries no extensions: the specification does not permit them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecurityRequirement(pub Map<Vec<String>>);

impl SecurityRequirement {
    /// Creates a requirement permitting anonymous access.
    // The `Default::default()` mutant is this empty map spelled another way, so
    // no test can tell the two apart.
    #[cfg_attr(test, mutants::skip)]
    #[must_use]
    pub fn anonymous() -> Self {
        Self(Map::new())
    }

    /// Requires a scheme that takes no scopes.
    pub fn scheme(name: impl Into<String>) -> Self {
        Self(Map::from_iter([(name.into(), Vec::new())]))
    }

    /// Requires a scheme together with a set of scopes.
    pub fn scoped(
        name: impl Into<String>,
        scopes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self(Map::from_iter([(
            name.into(),
            scopes.into_iter().map(Into::into).collect(),
        )]))
    }

    /// Adds another scheme that must be satisfied alongside the existing ones.
    #[must_use]
    pub fn and(
        mut self,
        name: impl Into<String>,
        scopes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.0
            .insert(name.into(), scopes.into_iter().map(Into::into).collect());
        self
    }

    /// Returns `true` when this requirement permits anonymous access.
    #[must_use]
    pub fn is_anonymous(&self) -> bool {
        self.0.is_empty()
    }
}
