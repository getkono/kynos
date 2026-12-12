//! Implementation detail of the `kynos-macros` expansions. Not public API.
//!
//! What lives here is the constraint, endpoint, fixed header value, path,
//! problem, query parameter, reply, scope, string form, temporal and URI
//! support, and the protobuf body type, a route
//! attribute or a derive expands to. An item is `pub` only because
//! expanded code has to name it; a helper no expansion names, such as the
//! percent-coding in [`uri`], stays `pub(crate)`. Nothing in this module is
//! covered by the crate's compatibility promise; it may change in any release.
//!
//! `fuzz` is the one module no expansion names: the `fuzz/` crate's way into
//! parsers that have no public path, present only in a `cargo fuzz` build.
//! [`Refusing`], [`GuardType`], [`SharedRefusal`] and [`AdmittedReader`] are
//! the items no expansion names: the argument or the answer of a hidden trait
//! item, which a public trait's signature must name.

pub mod constraints;
pub mod endpoint;
// Not a feature, which an application could name.
#[cfg(fuzzing)]
pub mod fuzz;
pub mod header;
pub mod path;
pub mod problem;
pub mod query;
pub mod reply;
pub mod scope;
pub mod string_form;
pub mod temporal;
pub mod uri;

/// The body type `#[derive(ProtobufMessage)]`'s `decode` is handed, named so
/// the expansion needs no `bytes` dependency of the application's.
pub use bytes::Bytes;

/// The problem policy an interceptor's refusal is rendered under: what
/// [`Router::problems`](crate::router::Router::problems) installed, or
/// nothing, handed to
/// [`ShortCircuit::__refused`](crate::response::ShortCircuit::__refused).
#[derive(Clone, Copy, Debug, Default)]
pub struct Refusing(pub(crate) Option<crate::error::members::Policy>);

/// A guard's type, as a hidden `Handler`, `Endpoint` or `Interceptor` item
/// names it, so the router can tell whether an interceptor keyed on what a
/// guard admitted runs inside that guard.
///
/// Only this crate makes one, so no interceptor outside it can claim to read
/// an admission.
#[derive(Clone, Copy, Debug)]
pub struct GuardType {
    id: std::any::TypeId,
    name: &'static str,
}

impl GuardType {
    /// The guard type `G`.
    pub(crate) fn of<G: 'static>() -> Self {
        Self {
            id: std::any::TypeId::of::<G>(),
            name: std::any::type_name::<G>(),
        }
    }

    /// The type's name, as `std::any::type_name` spells it.
    pub(crate) fn name(self) -> &'static str {
        self.name
    }
}

impl PartialEq for GuardType {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for GuardType {}

/// The refusal a [`RateLimit`](crate::middleware::rate_limit::RateLimit)
/// answers with, as its hidden `Interceptor` item names it: the fields its
/// spelling writes, and the problem type its 429 carries.
///
/// Two limiters naming the same one answer the same 429 with the same fields,
/// so no consumer could tell which of them replied, and the collision check
/// lets both cover one operation. Only this crate makes one, so no other
/// interceptor can claim to share a limiter's refusal.
#[derive(Clone, Copy, Debug)]
pub struct SharedRefusal {
    /// The response fields the spelling writes.
    fields: &'static [&'static str],
    /// The problem type the 429 names, `None` for `about:blank`.
    problem_type: Option<&'static str>,
}

impl SharedRefusal {
    /// A limiter writing `fields` and refusing under `problem_type`.
    ///
    /// `about:blank` is no type, as RFC 9457 section 4.2.1 says, so it is the
    /// same refusal as naming none.
    pub(crate) const fn new(
        fields: &'static [&'static str],
        problem_type: Option<&'static str>,
    ) -> Self {
        let problem_type = match problem_type {
            Some(uri)
                if bytes_eq(
                    uri.as_bytes(),
                    crate::error::problem::ABOUT_BLANK.as_bytes(),
                ) =>
            {
                None
            }
            other => other,
        };

        Self {
            fields,
            problem_type,
        }
    }

    /// Whether `self` and `other` are the same refusal: the same fields, in
    /// any case, and the same problem type.
    pub(crate) const fn same(self, other: Self) -> bool {
        if self.fields.len() != other.fields.len() {
            return false;
        }
        let mut index = 0;
        while index < self.fields.len() {
            if !crate::http::header_name_eq(self.fields[index], other.fields[index]) {
                return false;
            }
            index += 1;
        }

        match (self.problem_type, other.problem_type) {
            (None, None) => true,
            (Some(left), Some(right)) => bytes_eq(left.as_bytes(), right.as_bytes()),
            _ => false,
        }
    }
}

/// Byte equality, in a `const`.
const fn bytes_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }

    true
}

/// An interceptor an endpoint holds itself that keys on what guard `guard`
/// admitted, one of those [`Endpoint`](crate::router::endpoint::Endpoint)'s
/// hidden `__admitted_readers` names: one per guard it reads.
#[derive(Clone, Copy, Debug)]
pub struct AdmittedReader {
    /// The interceptor's type, as `std::any::type_name` spells it.
    pub(crate) interceptor: &'static str,
    /// The guard it reads.
    pub(crate) guard: GuardType,
}

#[cfg(test)]
mod tests;
