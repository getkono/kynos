//! One declared operation: what a route attribute produces, and the builder it
//! expands into.
//!
//! [`Endpoint`] and its erasure live here; [`meta`] holds the compile-time
//! facts a route attribute knows, [`set`] the collection a router mounts, and
//! [`builder`] the runtime alternative to the attribute.

pub mod builder;
pub mod meta;
pub mod set;

use std::{borrow::Cow, convert::Infallible, future::Future, pin::Pin, sync::Arc};

use kynos_openapi::{Method, PathTemplate};

use crate::{
    handler::Handler,
    http::{Request, Response},
    middleware::{
        Continued, Interceptor, MiddlewareError, Next, erased::ErasedInterceptor, stack::Declared,
    },
    router::{
        dispatch::recovery,
        operation::{OperationCx, OperationIdCase},
    },
};

/// A declared API operation.
///
/// Implemented by [`EndpointBuilder`](builder::EndpointBuilder), which is also
/// what a route attribute's operation becomes: the attribute emits a braced
/// zero-sized type implementing [`EndpointMeta`](meta::EndpointMeta) under the
/// handler's name, which occupies only the type namespace and so does not
/// shadow the function, and `routes![get_user]` builds an `EndpointBuilder`
/// from the two.
///
/// Prefer the attribute over the builder: it takes the doc comment as the
/// operation's summary and description, and checks the path template against
/// the handler's parameters at compile time.
pub trait Endpoint<C>: Send + Sync + 'static {
    /// The HTTP method.
    fn method(&self) -> Method;

    /// The path template, relative to any enclosing group.
    fn path(&self) -> &PathTemplate;

    /// Describes this operation, registering any schemas it needs.
    fn describe(&self, operation: &mut OperationCx<'_>);

    /// Handles a request.
    fn call(&self, request: Request, context: &C) -> impl Future<Output = Response> + Send;

    /// The configuration conflict an interceptor this operation holds itself
    /// carries, which the router refuses to build over.
    ///
    /// Not part of the stable API: [`EndpointBuilder`](builder::EndpointBuilder)
    /// answers it from what `intercept` added, and an endpoint holding no
    /// interceptor of its own has nothing to answer.
    #[doc(hidden)]
    fn __unhonourable_interceptor(&self) -> Option<MiddlewareError> {
        None
    }

    /// Hands each interceptor this operation holds itself to `each`, outermost
    /// first: its type name, the response headers it adds, the statuses it
    /// short-circuits with and the refusal it shares, which the router
    /// compares against the scopes enclosing it.
    ///
    /// Not part of the stable API, as
    /// [`__unhonourable_interceptor`](Endpoint::__unhonourable_interceptor).
    #[doc(hidden)]
    fn __declare_interceptors(
        &self,
        _each: &mut dyn FnMut(
            &'static str,
            &'static [&'static str],
            &'static [u16],
            Option<crate::__private::SharedRefusal>,
        ),
    ) {
    }

    /// Whether this operation's handler takes a guard, which
    /// [`__guard_ahead`](Endpoint::__guard_ahead) then runs.
    ///
    /// Not part of the stable API: [`EndpointBuilder`](builder::EndpointBuilder)
    /// answers it from its handler, and an endpoint holding no guard has
    /// nothing to answer.
    #[doc(hidden)]
    fn __guarded(&self) -> bool {
        false
    }

    /// The guard this operation's handler takes, which an interceptor keyed
    /// on what it admitted must run inside.
    ///
    /// Not part of the stable API, as [`__guarded`](Endpoint::__guarded).
    #[doc(hidden)]
    fn __guard_type(&self) -> Option<crate::__private::GuardType> {
        None
    }

    /// Every guard read by an interceptor this operation holds itself, each
    /// of which the router refuses to build unless a scope runs that guard
    /// ahead of it, outermost interceptor first.
    ///
    /// Not part of the stable API: [`EndpointBuilder`](builder::EndpointBuilder)
    /// answers it from what `intercept` added. Read only while the router is
    /// built.
    #[doc(hidden)]
    fn __admitted_readers(&self) -> Vec<crate::__private::AdmittedReader> {
        vec![]
    }

    /// Whether this operation takes no guard deliberately, which a group
    /// whose other operations take one requires of it.
    ///
    /// Not part of the stable API: [`EndpointBuilder`](builder::EndpointBuilder)
    /// answers it from [`public`](builder::EndpointBuilder::public). An
    /// endpoint with no handler, such as an asset, has no guard argument to
    /// leave out, so the default answers yes.
    #[doc(hidden)]
    fn __public(&self) -> bool {
        true
    }

    /// Whether this operation reads the request body, which an interceptor
    /// covering [`Covers::BodyReading`](crate::middleware::Covers::BodyReading)
    /// is run and declared on.
    ///
    /// Not part of the stable API: [`EndpointBuilder`](builder::EndpointBuilder)
    /// answers it from its handler and its own interceptors. Any other endpoint is taken to read one,
    /// so nothing is left uncovered by accident.
    #[doc(hidden)]
    fn __reads_body(&self) -> bool {
        true
    }

    /// The `operationId` of the `HEAD` this operation describes beside
    /// itself, if it does, as a router spelling derived ones in `case`
    /// publishes it.
    ///
    /// Not part of the stable API: [`EndpointBuilder`](builder::EndpointBuilder)
    /// answers it from [`describe_head`](builder::EndpointBuilder::describe_head),
    /// and any other endpoint describes only itself.
    #[doc(hidden)]
    fn __described_head(&self, _case: OperationIdCase) -> Option<Cow<'static, str>> {
        None
    }

    /// Runs this operation's guard from the request head, ahead of the
    /// interceptors a [`guard_first`](crate::router::group::Group::guard_first)
    /// scope puts it before, handing the request on with what the guard
    /// admitted or answering with its rejection.
    ///
    /// Not part of the stable API, as [`__guarded`](Endpoint::__guarded).
    #[doc(hidden)]
    fn __guard_ahead(
        &self,
        request: Request,
        context: &C,
    ) -> impl Future<Output = Result<Request, Response>> + Send {
        let _ = context;
        std::future::ready(Ok(request))
    }
}

/// Runs handler `H`'s guard from `request`'s head, under recovery where
/// `catches`: the request, carrying what the guard admitted, or the response
/// that refused it.
#[allow(
    clippy::result_large_err,
    reason = "the refusal is the response the chain answers with; a box would allocate per refusal"
)]
async fn guard_ahead<C: Sync, H: Handler<C, A>, A>(
    request: Request,
    context: &C,
    catches: bool,
) -> Result<Request, Response> {
    let (mut parts, body) = request.into_parts();

    let refused = if catches {
        // The head is back once recovery ends, so the policy is read only
        // where a panic needs it.
        recovery::recover(H::__guard_ahead(&mut parts, context))
            .await
            .unwrap_or_else(|payload| {
                let problems = crate::error::members::Installed::on(&parts.extensions);
                Some(recovery::recovered_response(payload, problems))
            })
    } else {
        H::__guard_ahead(&mut parts, context).await
    };

    match refused {
        Some(refused) => Err(refused),
        None => Ok(Request::from_parts(parts, body)),
    }
}

/// An operation's guard, run as an interceptor at the point of the chain a
/// [`guard_first`](crate::router::group::Group::guard_first) scope chose.
///
/// Installed only when the service is built, and reading, adding and
/// short-circuiting with nothing it declares, so it contributes nothing to the
/// description: the guard argument has declared its refusals already. Its
/// refusal is the guard's response, handed through as the chain's own.
struct GuardAhead<E>(Arc<E>);

impl<C, E> Interceptor<C> for GuardAhead<E>
where
    C: Send + Sync + 'static,
    E: Endpoint<C>,
{
    type Reads = ();
    type Adds = ();
    type Short = Infallible;

    const READS_BODY: bool = false;

    async fn intercept(
        &self,
        request: Request,
        reads: (),
        context: &C,
        next: Next<'_, C>,
    ) -> Result<Continued<()>, Infallible> {
        let () = reads;
        Ok(match self.0.__guard_ahead(request, context).await {
            Ok(admitted) => next.run(admitted).await,
            Err(refused) => Continued::new(refused),
        })
    }
}

/// The object-safe form of [`Endpoint`], so a router can hold a heterogeneous
/// set of them.
pub(crate) trait DynEndpoint<C>: Send + Sync + 'static {
    fn method(&self) -> Method;

    fn path(&self) -> &PathTemplate;

    fn describe(&self, operation: &mut OperationCx<'_>);

    fn call<'a>(
        &'a self,
        request: Request,
        context: &'a C,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>>;

    fn unhonourable_interceptor(&self) -> Option<MiddlewareError>;

    /// What each interceptor this operation holds itself declares, outermost
    /// first.
    fn declared_interceptors(&self) -> Vec<Declared>;

    fn guarded(&self) -> bool;

    fn guard_type(&self) -> Option<crate::__private::GuardType>;

    fn admitted_readers(&self) -> Vec<crate::__private::AdmittedReader>;

    fn public(&self) -> bool;

    fn reads_body(&self) -> bool;

    fn described_head(&self, case: OperationIdCase) -> Option<Cow<'static, str>>;

    /// This operation's guard as an interceptor, where its handler takes one.
    fn guard_ahead(self: Arc<Self>) -> Option<Arc<dyn ErasedInterceptor<C>>>;
}

impl<C: Send + Sync + 'static, E: Endpoint<C>> DynEndpoint<C> for E {
    fn method(&self) -> Method {
        Endpoint::method(self)
    }

    fn path(&self) -> &PathTemplate {
        Endpoint::path(self)
    }

    fn describe(&self, operation: &mut OperationCx<'_>) {
        Endpoint::describe(self, operation);
    }

    fn call<'a>(
        &'a self,
        request: Request,
        context: &'a C,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
        Box::pin(Endpoint::call(self, request, context))
    }

    fn unhonourable_interceptor(&self) -> Option<MiddlewareError> {
        Endpoint::__unhonourable_interceptor(self)
    }

    fn declared_interceptors(&self) -> Vec<Declared> {
        let mut declared = Vec::new();
        Endpoint::__declare_interceptors(self, &mut |name, adds, statuses, shares| {
            declared.push(Declared {
                name,
                adds,
                statuses,
                shares,
            });
        });
        declared
    }

    fn guarded(&self) -> bool {
        Endpoint::__guarded(self)
    }

    fn guard_type(&self) -> Option<crate::__private::GuardType> {
        Endpoint::__guard_type(self)
    }

    fn admitted_readers(&self) -> Vec<crate::__private::AdmittedReader> {
        Endpoint::__admitted_readers(self)
    }

    fn public(&self) -> bool {
        Endpoint::__public(self)
    }

    fn reads_body(&self) -> bool {
        Endpoint::__reads_body(self)
    }

    fn described_head(&self, case: OperationIdCase) -> Option<Cow<'static, str>> {
        Endpoint::__described_head(self, case)
    }

    fn guard_ahead(self: Arc<Self>) -> Option<Arc<dyn ErasedInterceptor<C>>> {
        // Concrete, so the one box the interceptor's future takes holds the
        // guard's own.
        Endpoint::__guarded(&*self).then(|| Arc::new(GuardAhead(self)) as _)
    }
}

/// A stable, readable identifier for one served path, for operations no
/// handler function names. Derived from the path, so it does not move when a
/// sibling is added.
#[cfg(any(feature = "assets", feature = "docs"))]
pub(crate) fn operation_id(prefix: &str, path: &str) -> String {
    let mut id = String::with_capacity(prefix.len() + path.len() + 1);
    id.push_str(prefix);

    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        id.push_str("_index");
        return id;
    }

    id.push('_');
    for character in trimmed.chars() {
        // Generators turn an `operationId` into a function name.
        if character.is_ascii_alphanumeric() {
            id.push(character);
        } else {
            id.push('_');
        }
    }
    id
}
