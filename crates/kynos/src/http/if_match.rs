//! `If-Match`: the precondition a handler evaluates before it changes a
//! resource.
//!
//! RFC 9110 section 13.1.1 has the condition decided before the method is
//! performed, so no interceptor can evaluate it after the handler returns as
//! [`Conditional`](crate::middleware::conditional::Conditional) does
//! `If-None-Match`. A handler takes [`IfMatch`] through
//! [`Headers`](crate::extract::params::header::Headers), reads the current
//! representation's tag, and refuses with
//! [`PreconditionFailed`](crate::error::precondition::PreconditionFailed)
//! where the condition does not hold:
//!
//! ```
//! use kynos::{
//!     error::precondition::PreconditionFailed,
//!     extract::params::header::Headers,
//!     http::{etag::ETag, if_match::IfMatch},
//!     response::status::NoContent,
//! };
//!
//! async fn replace(Headers(condition): Headers<IfMatch>) -> Result<NoContent, PreconditionFailed> {
//!     let current = ETag::strong("v2");
//!     if !condition.holds(Some(&current)) {
//!         return Err(PreconditionFailed::new());
//!     }
//!     // ...perform the change...
//!     Ok(NoContent)
//! }
//! ```

use kynos_openapi::model::schema::types::SchemaType;

use crate::{
    error::rejection::HeaderRejection,
    extract::params::header::{DecodeHeaders, HeaderParams},
    http::{
        HeaderMap, HeaderValue,
        etag::{self, ETag},
        header,
    },
    schema::registry::Registry,
};

/// A request's `If-Match` field lines, or their absence.
///
/// Every line is kept as sent and read only by [`holds`](Self::holds), so a
/// request pays for no copy of its tags. Two are equal when they hold the same
/// lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IfMatch {
    // Split from the rest so the one line a request almost always sends needs
    // no buffer.
    first: Option<HeaderValue>,
    rest: Vec<HeaderValue>,
}

impl IfMatch {
    /// Whether the request sent `If-Match` at all.
    ///
    /// For a handler that requires the condition, answering its absence with
    /// 428 (RFC 6585 section 3); [`holds`](Self::holds) holds for an absent
    /// field.
    #[must_use]
    pub fn is_present(&self) -> bool {
        self.first.is_some()
    }

    /// Whether the condition holds for the target resource, whose current
    /// representation is tagged `current`, or which has none where `current`
    /// is `None`.
    ///
    /// RFC 9110 section 13.1.1: an absent field holds; `*` holds where a
    /// current representation exists; a list holds where one tag it lists is
    /// `current` under the strong comparison of section 8.8.3.2, so a weak
    /// tag on either side never matches. Every field line is read as one list
    /// (section 5.3), and a line that is not visible ASCII names nothing,
    /// rather than being ignored into a condition that holds.
    ///
    /// A representation that exists but carries no tag has nothing a list can
    /// name; pass it a tag, since `None` here means no representation, which
    /// `*` does not hold for.
    #[must_use]
    pub fn holds(&self, current: Option<&ETag>) -> bool {
        let Some(first) = &self.first else {
            return true;
        };
        let Some(current) = current else {
            return false;
        };

        core::iter::once(first).chain(&self.rest).any(|line| {
            etag::line_holds(line, |candidate| etag::names_strongly(candidate, current))
        })
    }
}

impl HeaderParams for IfMatch {
    const NAMES: &'static [&'static str] = &["if-match"];

    fn parameters(registry: &mut Registry) -> Vec<kynos_openapi::Parameter> {
        let _ = registry;

        vec![
            kynos_openapi::Parameter::header(
                "If-Match",
                kynos_openapi::Schema::of_type(SchemaType::String),
            )
            .with_description(
                "The entity tags the change is conditional on, or `*`, per RFC 9110 section \
                 13.1.1.",
            ),
        ]
    }
}

impl DecodeHeaders for IfMatch {
    const FALLIBLE: bool = false;

    /// Never fails: a line that cannot name a tag is kept, and names none.
    fn decode(headers: &HeaderMap) -> Result<Self, HeaderRejection> {
        // A field value shares the request's buffer, so a clone copies no
        // bytes.
        let mut lines = headers.get_all(header::IF_MATCH).iter().cloned();

        Ok(Self {
            first: lines.next(),
            rest: lines.collect(),
        })
    }
}

#[cfg(test)]
mod tests;
