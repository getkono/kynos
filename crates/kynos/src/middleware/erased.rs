//! Object-safe forms of the traits that use return-position `impl Trait`.
//!
//! Both box their future; staying `pub(crate)` keeps the box out of user
//! signatures.

use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

use kynos_openapi::RefOr;

use crate::{
    __private::Refusing,
    error::{
        members::{Head, ProblemOrigin, Rendered, served},
        problem::IntoProblem,
        rejection::{HeaderRejection, constraint_responses},
    },
    extract::params::header::{DecodeHeaders, HeaderParams},
    http::{Request, Response},
    middleware::{Continued, Covers, Interceptor, Next, stack::Declared},
    response::{Responses, ShortCircuit},
    router::operation::OperationCx,
};

/// The object-safe form of [`Interceptor`].
pub(crate) trait ErasedInterceptor<C>: Send + Sync + 'static {
    /// Adds this interceptor's three declarations to `operation`, which are
    /// the same for every operation it covers.
    fn describe(&self, operation: &mut OperationCx<'_>);

    /// What the collision rule reads off this interceptor.
    fn declared(&self) -> Declared;

    /// Which operations this interceptor covers: its [`Interceptor::COVERS`].
    fn covers(&self) -> Covers;

    /// Whether this interceptor may read the request body: its
    /// [`Interceptor::READS_BODY`].
    fn reads_body(&self) -> bool;

    /// Whether this interceptor sets the limit a body extractor beneath it
    /// reads under: its [`Interceptor::__SETS_BODY_LIMIT`].
    fn sets_body_limit(&self) -> bool;

    /// Every guard whose admission this interceptor keys on: its
    /// [`Interceptor::__reads_admitted`].
    fn reads_admitted(&self) -> Vec<crate::__private::GuardType>;

    /// This interceptor's type, as `std::any::type_name` spells it, for a
    /// refusal naming it.
    fn name(&self) -> &'static str;

    /// Hands `request` to this interceptor, boxing the future it returns and
    /// nothing else.
    ///
    /// Decodes [`Interceptor::Reads`] at the call rather than in the box, so
    /// the box does not also keep the arguments that future already holds.
    fn intercept<'a>(
        &'a self,
        request: Request,
        context: &'a C,
        next: Next<'a, C>,
    ) -> Intercepted<'a>;

    /// This interceptor as a concrete value.
    ///
    /// The one exception to reading an interceptor from its types: the router
    /// downcasts to [`Cors`](crate::middleware::cors::Cors) alone. See
    /// `docs/middleware.md`, "The one interceptor the router recognises by
    /// identity".
    fn as_any(&self) -> &dyn std::any::Any;
}

/// An interceptor's own future, boxed as it is and polled for the response it
/// settles to.
///
/// Erased as [`Settle`] rather than as `Future<Output = Response>`: the latter
/// needs a wrapper mapping the outcome, and an `async` block awaiting a future
/// it captured keeps that future twice.
pub(crate) type Intercepted<'a> = Pin<Box<dyn Settle + Send + 'a>>;

/// A future whose outcome becomes a response once it is ready, a refusal
/// rendered under the problem policy `problems` holds.
///
/// The refusal is rendered here, where the refusing interceptor's future
/// settles, so every interceptor outside it sees the problem the client
/// receives.
pub(crate) trait Settle {
    fn poll_settle(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        problems: Refusing,
    ) -> Poll<Response>;
}

impl<F, A, S> Settle for F
where
    F: Future<Output = Result<Continued<A>, S>>,
    S: Refuse,
{
    fn poll_settle(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        problems: Refusing,
    ) -> Poll<Response> {
        self.poll(context).map(|outcome| match outcome {
            Ok(continued) => Continued::into_response(continued),
            Err(short) => short.refuse(problems),
        })
    }
}

/// What an interceptor's chain settles to on a refusal.
pub(crate) trait Refuse {
    /// The refusal, rendered under `problems`.
    fn refuse(self, problems: Refusing) -> Response;
}

impl<S: ShortCircuit> Refuse for S {
    fn refuse(self, problems: Refusing) -> Response {
        ShortCircuit::__refused(self, problems)
    }
}

/// A header rejection, rendered under the policy before the interceptor took
/// the request.
impl Refuse for Rendered {
    fn refuse(self, _: Refusing) -> Response {
        self.into_response()
    }
}

impl<C, I> ErasedInterceptor<C> for I
where
    C: Sync + 'static,
    I: Interceptor<C>,
{
    fn describe(&self, operation: &mut OperationCx<'_>) {
        if <I::Reads as HeaderParams>::DESCRIBED {
            let parameters = <I::Reads as HeaderParams>::parameters(operation.registry());
            for parameter in parameters {
                operation.add_parameter(parameter);
            }
        }

        // Whether or not the group is described: an undescribed one still
        // answers the 400, as a handler's `Headers` extractor does, and with
        // the members the router installs, as `intercept` renders it.
        if <I::Reads as DecodeHeaders>::FALLIBLE {
            let rejected = <HeaderRejection as Responses>::__served_responses(operation.registry());
            operation.add_responses(&rejected);
            let named = constraint_responses(
                operation.registry(),
                crate::error::rejection::Input::Parameter,
                &<I::Reads as HeaderParams>::constraint_problems(),
                true,
            );
            operation.add_responses(&named);
        }

        // As `Settle` renders it: under the problem policy, for a refusal
        // Kynos ships.
        let responses = <I::Short as ShortCircuit>::__refusal_responses(operation.registry());
        operation.add_responses(&responses);

        if <I::Adds as HeaderParams>::DESCRIBED {
            let headers = <I::Adds as HeaderParams>::response_headers(operation.registry());
            for (name, header) in headers {
                // A `$ref` is already reachable through `components`.
                if let RefOr::Item(header) = header {
                    operation.place_response_header(I::ADDS_ON, name, &header);
                }
            }
        }
    }

    fn declared(&self) -> Declared {
        Declared::of::<C, I>()
    }

    fn covers(&self) -> Covers {
        I::COVERS
    }

    fn reads_body(&self) -> bool {
        I::READS_BODY
    }

    fn sets_body_limit(&self) -> bool {
        I::__SETS_BODY_LIMIT
    }

    fn reads_admitted(&self) -> Vec<crate::__private::GuardType> {
        Interceptor::__reads_admitted(self)
    }

    fn name(&self) -> &'static str {
        std::any::type_name::<I>()
    }

    fn intercept<'a>(
        &'a self,
        request: Request,
        context: &'a C,
        next: Next<'a, C>,
    ) -> Intercepted<'a> {
        let reads = match <I::Reads as DecodeHeaders>::decode(request.headers()) {
            Ok(reads) => reads,
            Err(rejection) => {
                debug_assert!(
                    <I::Reads as DecodeHeaders>::FALLIBLE,
                    "`{}` sets `FALLIBLE = false` and rejected a request",
                    std::any::type_name::<I::Reads>(),
                );
                return refuse(rejection, request);
            }
        };

        Box::pin(Interceptor::intercept(self, request, reads, context, next))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Renders an interceptor's header rejection while the request is in hand,
/// so it carries the members the router installs.
///
/// Takes the request by value: a borrow of it in `intercept` changes the
/// codegen of the path that moves it, even where this arm is dead, at a cost
/// paid on every layer of every request.
#[cold]
#[inline(never)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "moving the request in is the point; see above"
)]
fn refuse<'a>(rejection: HeaderRejection, request: Request) -> Intercepted<'a> {
    let refused = served(
        IntoProblem::into_problem(rejection),
        ProblemOrigin::HeaderField,
        Head::from(&request),
    );
    Box::pin(std::future::ready(Err::<Continued, _>(refused)))
}

/// The end of a chain: whatever runs when no interceptor is left.
///
/// Serving only: the description is assembled from the mounted endpoints, not
/// from terminals.
pub(crate) trait ErasedTerminal<C>: Send + Sync + 'static {
    fn call<'a>(
        &'a self,
        request: Request,
        context: &'a C,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>>;
}
