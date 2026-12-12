//! The `application/x-www-form-urlencoded` body codec.

use kynos_openapi::model::body::mime_names;

use crate::{
    error::rejection::BodyRejection,
    extract::{
        FromRequest,
        describe::{Describe, RequestContent},
    },
    http::{Parts, body::Body},
    router::operation::OperationCx,
    schema::{Schema, constraints::Pointer, registry::Registry},
};

/// An `application/x-www-form-urlencoded` request body.
///
/// Requires the `form` feature. A body that is not UTF-8 rejects with 400,
/// and pairs that cannot deserialize into `T` or break a bound `T`'s schema
/// declares reject with 422, as [`Json`](super::json::Json)'s do. Extracting
/// one therefore requires `T: Schema` as well as `T: DeserializeOwned`.
///
/// The body is described with no Encoding Object, so every property takes the
/// default `form` style with `explode`, and both directions follow it:
///
/// - A sequence field, such as `Vec<String>`, is one pair per item under the
///   field's name, so `tag=a&tag=b` is two items and `tag=a` is one. With no
///   pair at all it is missing, as any field is; `#[serde(default)]` reads that
///   as empty.
/// - Any other field is one pair. A second pair under its name does not fit the
///   description and is refused with 422 rather than resolved to either value.
/// - An empty value for an optional number or `bool`, as an empty number input
///   submits, reads as `None`.
///
/// Two shapes are described but not yet decoded, and are refused with 422: a
/// nested struct field, and a member that is not a string reached through
/// `#[serde(flatten)]`, which serde buffers as text and then cannot read as
/// the number or `bool` it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Form<T>(pub T);

/// The media type decoded and described.
pub(super) const MEDIA_TYPE: &str = mime_names::APPLICATION_FORM_URLENCODED;

/// `T: Schema` because the bounds a derived field declares are checked once `T`
/// is deserialized.
impl<C: Sync, T: serde::de::DeserializeOwned + Schema + Send> FromRequest<C> for Form<T> {
    type Rejection = BodyRejection;

    const __ONLY_LIMIT_413: bool = true;

    async fn from_request(
        parts: &mut Parts,
        body: Body,
        _context: &C,
    ) -> Result<Self, Self::Rejection> {
        let bytes = super::read_body(parts, body, MEDIA_TYPE).await?;

        // `serde_html_form` would replace non-UTF-8 octets, so refuse them
        // first with the 400 `Query<T>` gives. The escapes are checked in
        // place, so the decode below is the only one.
        let text = std::str::from_utf8(&bytes).map_err(|error| BodyRejection::Syntax {
            detail: format!("the form body is not valid UTF-8: {error}"),
        })?;
        crate::__private::uri::check_percent_decoded_utf8(text).map_err(|offset| {
            BodyRejection::Syntax {
                detail: format!(
                    "the escape at octet {offset} of the form body does not percent-decode \
                     to UTF-8"
                ),
            }
        })?;

        // Form syntax has no malformed input, so any failure is a 422. Keyed
        // at the root: serde names the field only inside its message.
        let value = serde_html_form::from_str(text)
            .map_err(|error| BodyRejection::schema_at(String::new(), error.to_string()))?;
        super::checked(value, Pointer::root()).map(Self)
    }
}

impl<T: Schema> Describe for Form<T> {
    fn describe(operation: &mut OperationCx<'_>) {
        super::describe_body::<Self>(operation);
    }
}

impl<T: Schema> RequestContent for Form<T> {
    fn media_types() -> Vec<&'static str> {
        vec![MEDIA_TYPE]
    }

    fn request_body(registry: &mut Registry) -> kynos_openapi::RequestBody {
        kynos_openapi::RequestBody::new(
            MEDIA_TYPE,
            kynos_openapi::MediaType::new(registry.resolve::<T>()),
        )
    }

    fn constraint_problems() -> Vec<crate::schema::constraints::ConstraintProblem> {
        super::constraint_problem::<T>()
    }
}
