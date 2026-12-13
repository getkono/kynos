//! The 412 a handler answers a precondition that does not hold with.

use std::marker::PhantomData;

use crate::{
    __private::Refusing,
    error::{
        members::refused,
        problem::{IntoProblem, Problem, ProblemType, refusal_problem, served_refusal_response},
    },
    http,
    response::{IntoResponse, Responses, ShortCircuit},
    schema::registry::Registry,
};

/// The sentence the 412 carries as its `detail` and declares as its
/// description.
const SUMMARY: &str = "a precondition the request named does not hold";

/// A precondition the request named does not hold: RFC 9110 section 15.5.13's
/// 412, which sends no change.
///
/// Raised by the handler, which alone knows the current representation, as
/// [`IfMatch::holds`](crate::http::if_match::IfMatch::holds) decides. A
/// handler returns it, or an `ApiError` holding it in a transparent variant,
/// so the 412 is declared on exactly the operations whose return type names
/// it. An [`Interceptor`](crate::middleware::Interceptor) of the application's own
/// may answer with it too, rendered under the policy
/// [`Router::problems`](crate::router::Router::problems) installs.
///
/// `T` names the problem type the body carries; `()` leaves it to that policy,
/// and to `about:blank` without one.
///
/// ```
/// use kynos::{
///     error::{precondition::PreconditionFailed, problem::ProblemType},
///     response::IntoResponse,
/// };
///
/// struct StaleWrite;
///
/// impl ProblemType for StaleWrite {
///     const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/stale-write");
/// }
///
/// let response = PreconditionFailed::<StaleWrite>::new().into_response();
/// assert_eq!(response.status(), 412);
/// ```
pub struct PreconditionFailed<T = ()> {
    /// Carries `T` without storing one.
    problem_type: PhantomData<fn() -> T>,
}

impl<T> PreconditionFailed<T> {
    /// The refusal itself, which carries nothing but its type.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            problem_type: PhantomData,
        }
    }
}

// Not derived: a derive would bound each on the marker.
impl<T> Default for PreconditionFailed<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Clone for PreconditionFailed<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for PreconditionFailed<T> {}

impl<T> PartialEq for PreconditionFailed<T> {
    fn eq(&self, other: &Self) -> bool {
        let _ = other;
        true
    }
}

impl<T> Eq for PreconditionFailed<T> {}

impl<T> std::fmt::Debug for PreconditionFailed<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PreconditionFailed")
    }
}

impl<T> std::fmt::Display for PreconditionFailed<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(SUMMARY)
    }
}

/// No `source`: nothing failed beneath the condition.
impl<T> std::error::Error for PreconditionFailed<T> {}

impl<T: ProblemType> IntoProblem for PreconditionFailed<T> {
    fn into_problem(self) -> Problem {
        refusal_problem::<T>(http::StatusCode::PRECONDITION_FAILED).with_detail(SUMMARY)
    }

    fn statuses() -> &'static [http::StatusCode] {
        &[http::StatusCode::PRECONDITION_FAILED]
    }
}

impl<T: ProblemType> IntoResponse for PreconditionFailed<T> {
    fn into_response(self) -> http::Response {
        self.__refused(Refusing::default())
    }
}

impl<T: ProblemType> ShortCircuit for PreconditionFailed<T> {
    const STATUSES: &'static [u16] = &[412];

    fn __refused(self, problems: Refusing) -> http::Response {
        refused(self.into_problem(), problems.0, |_| {})
    }

    fn __refusal_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        precondition_responses::<T>(registry, true)
    }
}

impl<T: ProblemType> Responses for PreconditionFailed<T> {
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        precondition_responses::<T>(registry, false)
    }
}

/// [`PreconditionFailed`]'s 412, under the problem policy where `served`.
fn precondition_responses<T: ProblemType>(
    registry: &mut Registry,
    served: bool,
) -> kynos_openapi::Responses {
    kynos_openapi::Responses::new().with(
        412,
        served_refusal_response::<T>(
            registry,
            http::StatusCode::PRECONDITION_FAILED,
            SUMMARY,
            served,
        ),
    )
}
