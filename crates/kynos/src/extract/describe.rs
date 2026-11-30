//! What a request-derived input contributes to the description.

use crate::{router::operation::OperationCx, schema::registry::Registry};

/// What a request-derived input contributes to the description.
///
/// There is no blanket implementation, so a handler with an undescribable
/// argument fails to compile.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not describe itself, so it cannot be a handler argument",
    label = "not describable",
    note = "every handler argument declares what it reads: `Path<T>`, `Query<T>`, `Headers<T>`, \
            `Json<T>` and the rest. There is deliberately no extractor for the raw request, \
            because one would let an operation read something its description never mentions"
)]
pub trait Describe {
    /// Adds this input's parameters or request body to the operation.
    fn describe(operation: &mut OperationCx<'_>);
}

/// Metadata shared by request-body extractors.
///
/// This trait deliberately has no implementation for request-part extractors.
/// Consequently `Option<Path<T>>` and similar ambiguous signatures do not
/// compile, while `Option<Json<T>>` means that the entire body is optional.
///
/// ```compile_fail
/// fn body<T: kynos::extract::FromRequest<()>>() {}
/// body::<Option<kynos::extract::params::path::Path<u64>>>();
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a request body",
    label = "not a request body",
    note = "a body is one of `Json<T>`, `JsonAs<M, T>`, `Form<T>`, `MultipartForm<T>`, \
            `Protobuf<T>`, `JsonLines<Records<T>>`, `JsonSeq<Records<T>>`, `Text`, `TextAs<M>` or \
            `Binary<M>`, optionally wrapped in `Option` or `OneOf`",
    note = "only the last handler argument may consume the body"
)]
pub trait RequestContent: Describe {
    /// Every media type accepted by this body extractor.
    fn media_types() -> Vec<&'static str>;

    /// Builds the required OpenAPI Request Body Object for this extractor.
    fn request_body(registry: &mut Registry) -> kynos_openapi::RequestBody;

    /// The problems this body's 422 answers a broken bound with, beside
    /// `about:blank`: the
    /// [`CONSTRAINT_PROBLEM`](crate::schema::Schema::CONSTRAINT_PROBLEM) of
    /// each type it holds to its bounds that names one.
    ///
    /// None by default, which is right for a body holding nothing to a schema;
    /// one that does reads it from the type it decodes, so the 422 it declares
    /// names what it sends.
    #[must_use]
    // Equivalent: the viable mutant's `vec![]` is `Vec::new()`; the other does not compile.
    #[cfg_attr(test, mutants::skip)]
    fn constraint_problems() -> Vec<crate::schema::constraints::ConstraintProblem> {
        Vec::new()
    }
}
