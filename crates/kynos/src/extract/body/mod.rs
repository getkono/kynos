//! Inputs that consume the request body, each describing itself as an OpenAPI
//! Request Body Object.
//!
//! One module per codec: [`text`], [`text_as`] and [`binary`] in every build,
//! the rest each gated on its feature, and [`codec`] for a format the
//! application implements itself. [`OneOf`] and `Option<T>` combine them;
//! [`limit`] bounds how much of a body a buffering codec holds.

pub mod alternative;
pub mod binary;
pub mod codec;
pub mod limit;
pub mod text;
pub mod text_as;

mod optional;
#[cfg(test)]
mod tests;

#[cfg(feature = "form")]
pub mod form;
#[cfg(feature = "json")]
pub mod json;
#[cfg(feature = "json")]
pub mod json_as;
#[cfg(all(feature = "json", feature = "openapi32"))]
pub mod json_lines;
#[cfg(feature = "multipart")]
pub mod multipart;
#[cfg(feature = "protobuf")]
pub mod protobuf;

use bytes::Bytes;

use crate::{
    error::rejection::{BodyRejection, Input, constraint_responses},
    extract::{
        FromRequest,
        body::alternative::Alternative,
        describe::{Describe, RequestContent},
    },
    http::{HeaderMap, Parts, body::Body, header, unquoted_split},
    router::operation::OperationCx,
    schema::{
        constraints::{ConstraintProblem, Pointer, Violations},
        registry::Registry,
    },
};

/// The media type a request declares, split from its parameters; `None`, which
/// codecs treat as unacceptable, when absent, not text, or repeated, since
/// recipients resolve a repeated singleton differently (RFC 9110 section 8.3).
fn content_type(headers: &HeaderMap) -> Option<(&str, &str)> {
    let mut lines = headers.get_all(header::CONTENT_TYPE).iter();
    let value = lines.next().filter(|_| lines.next().is_none())?;
    let value = value.to_str().ok()?;
    let (media_type, parameters) = value.split_once(';').unwrap_or((value, ""));
    Some((media_type.trim(), parameters))
}

/// The parameters each codec reads beyond `charset`, keyed by its media type.
///
/// A codec absent here reads none. A table, so `OneOf` selects a side by the
/// same rule that side decodes by.
const CODEC_PARAMETERS: &[(&str, &[&str])] = &[
    #[cfg(feature = "multipart")]
    (multipart::MEDIA_TYPE, multipart::PARAMETERS),
];

/// One `name=value` parameter, its name trimmed and its value unquoted; `None`
/// without `=`.
fn parameter(parameter: &str) -> Option<(&str, &str)> {
    let (name, value) = parameter.split_once('=')?;
    Some((name.trim(), value.trim().trim_matches('"')))
}

/// Whether the parameters trailing `media_type` are ones its codec accepts: one
/// `declared` names, at exactly its value (a charset's in any case, RFC 9110
/// section 8.3.2); else `charset=utf-8` (every text format is decoded as UTF-8)
/// and the parameters [`CODEC_PARAMETERS`] lists, at any value. Both lists
/// split only at a `;` outside a quoted value (RFC 9110 section 5.6.6).
fn parameters_are_acceptable(media_type: &str, declared: &str, parameters: &str) -> bool {
    let read = CODEC_PARAMETERS
        .iter()
        .find(|(codec, _)| codec.eq_ignore_ascii_case(media_type))
        .map_or(&[][..], |&(_, read)| read);

    unquoted_split(parameters, b';')
        .filter(|parameter| !parameter.trim().is_empty())
        .all(|offered| {
            parameter(offered).is_some_and(|(name, value)| {
                let charset = name.eq_ignore_ascii_case("charset");
                let mut declared = unquoted_split(declared, b';').filter_map(parameter);
                match declared.find(|&(declared, _)| name.eq_ignore_ascii_case(declared)) {
                    Some((_, expected)) if charset => value.eq_ignore_ascii_case(expected),
                    Some((_, expected)) => value == expected,
                    None if charset => value.eq_ignore_ascii_case("utf-8"),
                    None => read.iter().any(|read| name.eq_ignore_ascii_case(read)),
                }
            })
        })
}

/// Whether the request offers `media_type`, compared by type and subtype.
///
/// Parameters are then held to [`parameters_are_acceptable`]; the request need
/// not repeat declared ones, nor contradict them. A structured suffix never
/// matches: `application/vnd.x+json` is not `application/json`.
pub(crate) fn offers(headers: &HeaderMap, media_type: &str) -> bool {
    let (essence, declared) = media_type.split_once(';').unwrap_or((media_type, ""));
    let essence = essence.trim_ascii(); // ASCII only, as `shares_requests` trims.
    content_type(headers).is_some_and(|(offered, parameters)| {
        offered.eq_ignore_ascii_case(essence)
            && parameters_are_acceptable(essence, declared, parameters)
    })
}

/// Whether the request offers any of `media_types`.
fn offers_any(headers: &HeaderMap, media_types: &[&str]) -> bool {
    media_types.iter().any(|media| offers(headers, media))
}

/// Each `name` line the request carries, lossily, joined by `, `; `None` for
/// none.
fn quoted(headers: &HeaderMap, name: header::HeaderName) -> Option<String> {
    let received: Vec<_> = headers
        .get_all(name)
        .iter()
        .map(|value| String::from_utf8_lossy(value.as_bytes()))
        .collect();
    (!received.is_empty()).then(|| received.join(", "))
}

/// The 415 a body extractor raises, quoting each `Content-Type` line.
fn unsupported_media_type(headers: &HeaderMap) -> BodyRejection {
    BodyRejection::UnsupportedMediaType {
        received: quoted(headers, header::CONTENT_TYPE),
    }
}

/// Whether a token of `Content-Encoding` names a coding: `identity` and empty
/// list elements do not (RFC 9110 sections 5.6.1 and 8.4).
fn is_coding(token: &str) -> bool {
    let token = token.trim();
    !token.is_empty() && !token.eq_ignore_ascii_case("identity")
}

/// The 415 a body extractor raises for a body still under a content coding,
/// or `Ok` when none is declared.
///
/// `Decompression` removes `Content-Encoding` once it decodes, so a coding left
/// on the request means nothing decoded the body, and reading it as its media
/// type would hand the handler coded bytes. A field that is not text names a
/// coding nothing here can read.
fn refuse_undecoded(headers: &HeaderMap) -> Result<(), BodyRejection> {
    let coded = headers
        .get_all(header::CONTENT_ENCODING)
        .iter()
        .any(|value| {
            value
                .to_str()
                .map_or(true, |text| text.split(',').any(is_coding))
        });
    if !coded {
        return Ok(());
    }

    Err(BodyRejection::UnsupportedCoding {
        // A coded request carries at least one line.
        received: quoted(headers, header::CONTENT_ENCODING).unwrap_or_default(),
    })
}

/// Admits a request head to a codec of `media_type`: the 415 when the request
/// does not offer it, before the 415 for a body still under a coding.
fn admit(headers: &HeaderMap, media_type: &str) -> Result<(), BodyRejection> {
    if !offers(headers, media_type) {
        return Err(unsupported_media_type(headers));
    }
    refuse_undecoded(headers)
}

/// Writes a body extractor's Request Body Object into `operation`, and the
/// 422 of each problem it names for a broken bound.
fn describe_body<T: RequestContent>(operation: &mut OperationCx<'_>) {
    let body = T::request_body(operation.registry());
    operation.read_request_body(body);
    describe_constraints::<T>(operation);
}

/// Declares the 422 of each problem `T` names for a broken bound, which
/// joins the `about:blank` one its rejection declares.
fn describe_constraints<T: RequestContent>(operation: &mut OperationCx<'_>) {
    let named = constraint_responses(
        operation.registry(),
        Input::Content,
        &T::constraint_problems(),
        true,
    );
    operation.add_responses(&named);
}

/// `T`'s [`CONSTRAINT_PROBLEM`](crate::schema::Schema::CONSTRAINT_PROBLEM),
/// as the list [`RequestContent::constraint_problems`] returns.
fn constraint_problem<T: crate::schema::Schema>() -> Vec<ConstraintProblem> {
    T::CONSTRAINT_PROBLEM.into_iter().collect()
}

/// Enforces `media_type` and refuses an undecoded coding, then reads the whole
/// body into memory, up to the operation's [limit](limit::DEFAULT_LIMIT).
///
/// The first half of every buffering codec; no byte is read before the content
/// type and coding are enforced.
async fn read_body(parts: &Parts, body: Body, media_type: &str) -> Result<Bytes, BodyRejection> {
    admit(&parts.headers, media_type)?;

    let limit = limit::of(parts);
    limit::refuse_declared(&parts.headers, limit)?;
    limit::collect_capped(body, limit).await.into_read()
}

/// Holds a decoded body, or the record of one sitting at `at`, to the bounds
/// its schema declares: a broken bound is a 422 keyed by where it broke, of
/// the problem `T` names.
fn checked<T: crate::schema::Schema>(value: T, at: Pointer<'_>) -> Result<T, BodyRejection> {
    match Violations::of(&value, at) {
        Ok(()) => Ok(value),
        Err(failures) => Err(BodyRejection::Schema {
            failures,
            problem: T::CONSTRAINT_PROBLEM,
        }),
    }
}

/// One of two request body representations, selected by `Content-Type`.
///
/// The alternatives must implement [`Alternative`], which is provided only
/// for pairs whose media types are known to be distinct. Unsupported media
/// types reject with 415; a malformed selected representation uses that
/// representation's normal rejection.
///
/// ```no_run
/// use kynos::{
///     extract::{
///         FromRequest,
///         body::{OneOf, binary::Binary, text::Text},
///     },
///     http::media::Pdf,
/// };
///
/// async fn upload(body: OneOf<Text, Binary<Pdf>>) {
///     match body {
///         OneOf::Left(text) => drop(text),
///         OneOf::Right(pdf) => drop(pdf),
///     }
/// }
///
/// // Naming the signature is not enough to prove the pair is offerable: the
/// // `Alternative` bound lives on the implementations rather than on the type,
/// // so an unproven pair still typechecks until something asks for one.
/// fn takes_a_body<C, T: FromRequest<C>>() {}
/// takes_a_body::<(), OneOf<Text, Binary<Pdf>>>();
/// ```
///
/// Alternatives with the same media type are intentionally not implemented:
///
/// ```compile_fail
/// use kynos::extract::body::{OneOf, text::Text};
///
/// fn body<T: kynos::extract::FromRequest<()>>() {}
/// body::<OneOf<Text, Text>>();
/// ```
///
/// Two [`Binary`](binary::Binary)s are refused even when the markers differ,
/// since the implementation cannot tell them from `Binary<Pdf>` beside itself:
///
/// ```compile_fail
/// use kynos::{extract::body::{OneOf, binary::Binary}, http::media::{Pdf, Png}};
///
/// fn body<T: kynos::extract::FromRequest<()>>() {}
/// body::<OneOf<Binary<Pdf>, Binary<Png>>>();
/// ```
///
// Gated with `json_lines` itself: without it the example fails to compile for
// want of the module, and a `compile_fail` example passes for any reason.
#[cfg_attr(
    all(feature = "json", feature = "openapi32"),
    doc = r"
Nor are two streamed JSON bodies, whose media type is the same:

```compile_fail
use kynos::extract::body::{OneOf, json_lines::{JsonLines, records::Records}};

fn body<T: kynos::extract::FromRequest<()>>() {}
body::<OneOf<JsonLines<Records<u64>>, JsonLines<Records<String>>>>();
```
"
)]
///
/// Nor is a [`Binary`](binary::Binary) whose marker names a codec's own media
/// type; [`Alternative::DISTINCT`] says how that pair is refused.
///
/// A nested `OneOf` offers more than two bodies, each distinct from every
/// other:
///
/// ```
/// use kynos::{
///     extract::{body::{OneOf, binary::Binary, json::Json, text::Text}, describe::RequestContent},
///     http::media::Pdf,
///     schema::registry::Registry,
/// };
///
/// let body = OneOf::<OneOf<Text, Json<u64>>, Binary<Pdf>>::request_body(&mut Registry::new());
/// assert_eq!(body.content.len(), 3);
/// ```
///
/// so a body repeating one of the nested sides is refused, by type, or by a
/// marker's value as a flat pair is:
///
/// ```compile_fail
/// use kynos::extract::body::{OneOf, json::Json, text::Text};
///
/// fn body<T: kynos::extract::FromRequest<()>>() {}
/// body::<OneOf<OneOf<Text, Json<u64>>, Json<String>>>();
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OneOf<L, R> {
    /// The left representation was selected.
    Left(L),
    /// The right representation was selected.
    Right(R),
}

impl<C, L, R> FromRequest<C> for OneOf<L, R>
where
    C: Sync,
    L: FromRequest<C, Rejection = BodyRejection> + Alternative<R>,
    R: FromRequest<C, Rejection = BodyRejection> + RequestContent,
{
    type Rejection = BodyRejection;
    const __ONLY_LIMIT_413: bool = L::__ONLY_LIMIT_413 && R::__ONLY_LIMIT_413;

    async fn from_request(
        parts: &mut Parts,
        body: Body,
        context: &C,
    ) -> Result<Self, Self::Rejection> {
        let () = <L as Alternative<R>>::DISTINCT;
        // Chosen from the head, so a malformed body fails as its own
        // representation rather than falling through.
        if offers_any(&parts.headers, &L::media_types()) {
            L::from_request(parts, body, context).await.map(Self::Left)
        } else if offers_any(&parts.headers, &R::media_types()) {
            R::from_request(parts, body, context).await.map(Self::Right)
        } else {
            Err(unsupported_media_type(&parts.headers))
        }
    }
}

impl<L, R> Describe for OneOf<L, R>
where
    L: Alternative<R>,
    R: RequestContent,
{
    fn describe(operation: &mut OperationCx<'_>) {
        describe_body::<Self>(operation);
    }
}

impl<L, R> RequestContent for OneOf<L, R>
where
    L: Alternative<R>,
    R: RequestContent,
{
    fn media_types() -> Vec<&'static str> {
        let () = <L as Alternative<R>>::DISTINCT;
        let mut media_types = L::media_types();
        media_types.extend(R::media_types());
        media_types
    }

    fn request_body(registry: &mut Registry) -> kynos_openapi::RequestBody {
        let () = <L as Alternative<R>>::DISTINCT;
        let mut body = L::request_body(registry);
        for (media_type, content) in R::request_body(registry).content {
            assert!(
                body.content.insert(media_type.clone(), content).is_none(),
                "request body alternative repeats media type `{media_type}`"
            );
        }
        body
    }

    fn constraint_problems() -> Vec<ConstraintProblem> {
        let mut named = L::constraint_problems();
        named.extend(R::constraint_problems());
        named
    }
}
