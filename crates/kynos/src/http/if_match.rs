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
//!
//! [`holds`](IfMatch::holds) takes the strong comparison, which no weak tag
//! passes. A handler whose tags are weak because they name a version rather
//! than bytes reads the listed ones through [`IfMatch::tags`] and compares
//! them itself.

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
/// Every line is kept as sent and read only when asked, so a request pays for
/// no copy of its tags until [`tags`](Self::tags) yields one. Two are equal when they hold the same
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

    /// Whether the field is `*`, which asks only that the resource have a
    /// current representation.
    ///
    /// Any field line that is `*` makes it so. A `*` listed among tags is no
    /// `entity-tag` and does not. An absent field is not `*`.
    #[must_use]
    pub fn is_any(&self) -> bool {
        self.lines().any(etag::is_any)
    }

    /// The entity tags the field lists, in the order sent, weak ones included.
    ///
    /// For a handler that compares them itself, as one whose tags are weak
    /// version validators does, perhaps under its own lock. That departs from
    /// RFC 9110 section 13.1.1, which has `If-Match` compared strongly;
    /// [`holds`](Self::holds) is that comparison. Matching on
    /// [`value`](ETag::value) alone is the weak comparison of section 8.8.3.2.
    ///
    /// Every field line is read as one list. A member that is no `entity-tag`
    /// is dropped, and a line that is not visible ASCII lists nothing. No tags
    /// is therefore not the same as no condition: check
    /// [`is_present`](Self::is_present) and [`is_any`](Self::is_any) first,
    /// and refuse where the field is present and names nothing current.
    ///
    /// ```
    /// use kynos::http::if_match::IfMatch;
    ///
    /// /// Whether the write may proceed against an existing row at `version`.
    /// fn names_version(condition: &IfMatch, version: &str) -> bool {
    ///     !condition.is_present()
    ///         || condition.is_any()
    ///         || condition.tags().any(|tag| tag.value == version)
    /// }
    /// # assert!(names_version(&IfMatch::default(), "v1"));
    /// ```
    pub fn tags(&self) -> impl Iterator<Item = ETag> {
        self.lines().flat_map(etag::tags)
    }

    /// The field lines, in the order sent.
    fn lines(&self) -> impl Iterator<Item = &HeaderValue> {
        self.first.iter().chain(&self.rest)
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
        if !self.is_present() {
            return true;
        }
        let Some(current) = current else {
            return false;
        };

        self.lines().any(|line| {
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
