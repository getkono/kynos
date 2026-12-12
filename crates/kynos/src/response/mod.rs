//! Turning a handler's return value into a response — and into a Responses
//! Object.
//!
//! # Status codes are types
//!
//! There is no way to choose a status at runtime. `HttpResponse::build(code)`,
//! returning a bare `StatusCode`, `impl IntoResponse` for an ad-hoc tuple —
//! none of these exist, because a status the description does not list is a
//! status the description is wrong about.
//!
//! A handler returning [`Created<Json<User>>`](status::Created) produces 201
//! and says so. A handler that can produce several statuses returns an enum
//! deriving `Reply`, one variant per status.
//!
//! # Headers are part of the type
//!
//! Response headers are declared by wrapping in
//! [`WithHeaders`](headers::WithHeaders), not inserted ad hoc, so
//! `Response.headers` in the description is complete by construction.
//!
//! # How this module is laid out
//!
//! [`status`] holds the responses whose status their type fixes, [`headers`]
//! the header wrapper, [`disposition`] the header group that says whether a
//! representation is saved or shown, [`negotiate`] content negotiation,
//! [`language`] language negotiation, [`range`] the one part of a
//! representation a request asked for, [`codec`] the responding half of each
//! body codec, [`stream`] the responses delivered as a sequence, and `cookie`
//! (behind the `cookie` feature) the cookies a response sets.

use core::convert::Infallible;

pub mod codec;
#[cfg(feature = "cookie")]
pub mod cookie;
pub mod disposition;
pub mod headers;
pub mod language;
pub mod negotiate;
pub mod range;
pub mod status;

#[cfg(any(feature = "multipart", feature = "openapi32"))]
mod framing;

pub mod stream;

use crate::{
    http::{Response, body::Body},
    schema::registry::Registry,
};

/// A value that can be written as an HTTP response.
///
/// Implemented for the response types in this module and for anything deriving
/// `Reply`. There is deliberately no implementation for `String`, `&str`,
/// `StatusCode`, or tuples of them.
///
/// ```compile_fail
/// fn response<T: kynos::response::IntoResponse>(value: T) { drop(value); }
/// response(String::from("the content type would be unknown"));
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be turned into a response",
    label = "not a response",
    note = "return a body type, or wrap one in `Created`, `Accepted`, `NoContent` or `Redirect`",
    note = "a bare `StatusCode` is deliberately not one: a status the description does not list \
            is a status it is wrong about. Use `#[derive(Reply)]` when an operation has several"
)]
pub trait IntoResponse {
    /// Writes this value as a response.
    fn into_response(self) -> Response;

    /// Writes this value as the rejection of the routed request whose head is
    /// `request`, raised by a handler's argument or guard.
    ///
    /// Not part of the stable API: a rejection Kynos renders itself answers
    /// it under the policy
    /// [`Router::problems`](crate::router::Router::problems) installed, and
    /// declares what that policy renders through
    /// [`Responses::__served_responses`]. Anything else writes
    /// [`into_response`](IntoResponse::into_response); a type overrides both
    /// halves or neither.
    #[doc(hidden)]
    fn __into_response_for(self, request: &crate::http::Parts) -> Response
    where
        Self: Sized,
    {
        let _ = request;
        self.into_response()
    }
}

/// A value that can describe every response it may produce.
///
/// Bound on every handler return type, beside [`IntoResponse`]: one says what
/// the document claims, the other what goes on the wire.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not declare which responses it can produce",
    label = "undeclared responses",
    note = "a handler's return type has to say what a consumer might receive; derive it with \
            `#[derive(kynos::Reply)]`, or `#[derive(kynos::ApiError)]` for an error type"
)]
pub trait Responses {
    /// The responses this type may produce.
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses;

    /// The responses this type may produce as a handler's argument or guard
    /// rejection, which [`IntoResponse::__into_response_for`] writes.
    ///
    /// Not part of the stable API, as that method: [`responses`](Responses::responses)
    /// unless the type overrides both.
    #[doc(hidden)]
    fn __served_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        Self::responses(registry)
    }

    /// [`__served_responses`](Responses::__served_responses), for the
    /// rejection of a body argument whose every 413 is the body limit's,
    /// where an interceptor setting that limit covers the operation, such as
    /// [`BodySize`](crate::middleware::limits::body_size::BodySize): that
    /// interceptor answers the 413 past the limit, so the extractor's own is
    /// left out.
    ///
    /// Not part of the stable API, as that method: `__served_responses`
    /// unless the type overrides it.
    #[doc(hidden)]
    fn __served_responses_under_limit(registry: &mut Registry) -> kynos_openapi::Responses {
        Self::__served_responses(registry)
    }
}

/// A response an interceptor can produce without reaching the handler.
///
/// `STATUSES` restates [`Responses`] as a `const`, so two interceptors claiming
/// the same status on one operation are refused, at compile time or as the
/// router is built; [`middleware::stack`](crate::middleware::stack) says which.
///
/// `#[derive(kynos::ApiError)]` emits both from one declaration. A hand-written
/// implementation is checked while the router is built, and a mismatch is
/// [`RouterError::ShortCircuitMismatch`](crate::router::error::RouterError::ShortCircuitMismatch).
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be an interceptor's short circuit",
    label = "not a short circuit",
    note = "an interceptor answers with a type that says which statuses it can produce; derive it \
            with `#[derive(kynos::ApiError)]`",
    note = "use `std::convert::Infallible` for an interceptor that always reaches the handler"
)]
pub trait ShortCircuit: IntoResponse + Responses {
    /// The statuses this type can answer with.
    const STATUSES: &'static [u16];

    /// Writes this value as an interceptor's refusal, rendered under the
    /// problem policy `problems` holds.
    ///
    /// Not part of the stable API: a refusal an interceptor Kynos ships
    /// answers with is rendered under the policy
    /// [`Router::problems`](crate::router::Router::problems) installs, and
    /// declares what that policy renders through
    /// [`__refusal_responses`](ShortCircuit::__refusal_responses). Anything
    /// else writes [`into_response`](IntoResponse::into_response); a type
    /// overrides both halves or neither.
    #[doc(hidden)]
    fn __refused(self, problems: crate::__private::Refusing) -> Response
    where
        Self: Sized,
    {
        let _ = problems;
        self.into_response()
    }

    /// The responses this type may produce as an interceptor's refusal, which
    /// [`__refused`](ShortCircuit::__refused) writes.
    ///
    /// Not part of the stable API, as that method: [`Responses::responses`]
    /// unless the type overrides both.
    #[doc(hidden)]
    fn __refusal_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        Self::responses(registry)
    }
}

/// The empty body, which is 200 like every other bare body type.
///
/// Return [`NoContent`](status::NoContent) for a 204.
impl IntoResponse for () {
    // The `Default::default()` mutant is this response spelled another way: a
    // 200 with no fields over `Body::default`, which is `Body::empty`.
    #[cfg_attr(test, mutants::skip)]
    fn into_response(self) -> Response {
        Response::new(Body::empty())
    }
}

/// Describes that 200, with no content: there is no representation to name.
impl Responses for () {
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        let _ = registry;
        kynos_openapi::Responses::new().with(
            200,
            kynos_openapi::Response::new("the request succeeded, and the response has no body"),
        )
    }
}

/// The uninhabited type, so an infallible extractor can name it as its
/// `Rejection`.
impl IntoResponse for Infallible {
    // Uninhabited, so no test can call it and every mutant survives.
    #[cfg_attr(test, mutants::skip)]
    fn into_response(self) -> Response {
        match self {}
    }
}

/// Contributes no responses, because there are none to contribute.
impl Responses for Infallible {
    // `Responses::new` is `Responses::default`, so the `Default::default()`
    // mutant is this body and no test can tell them apart.
    #[cfg_attr(test, mutants::skip)]
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        let _ = registry;
        kynos_openapi::Responses::new()
    }
}

/// The short circuit of an interceptor that never short-circuits.
///
/// An empty `STATUSES` conflicts with nothing, so a pass-through interceptor
/// composes with every other one and adds nothing to any description.
impl ShortCircuit for Infallible {
    const STATUSES: &'static [u16] = &[];
}

/// `Result` unions the responses of both sides.
///
/// A `Result<Json<User>, ApiError>` documents 200 alongside every status
/// `ApiError` can produce.
///
/// # When both sides claim one status
///
/// The success side wins, through
/// [`kynos_openapi::Responses::merge_from`], and the failure side's entry is
/// dropped. A status that means two things calls for a
/// [`Reply`](crate::Reply) enum rather than a `Result`.
impl<T, E> Responses for Result<T, E>
where
    T: Responses,
    E: Responses,
{
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        let mut responses = T::responses(registry);
        responses.merge_from(&E::responses(registry));
        responses
    }
}

impl<T, E> IntoResponse for Result<T, E>
where
    T: IntoResponse,
    E: IntoResponse,
{
    fn into_response(self) -> Response {
        match self {
            Ok(value) => value.into_response(),
            Err(error) => error.into_response(),
        }
    }
}
