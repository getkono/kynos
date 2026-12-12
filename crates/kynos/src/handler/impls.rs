//! [`Handler`] for functions of up to sixteen extractors, after an optional
//! guard.
//!
//! Four implementations per arity (body or head-only, each with or without a
//! guard), kept disjoint by the markers leading the argument tuple.

use std::future::Future;

use crate::{
    extract::{FromRequest, FromRequestParts, describe::Describe},
    handler::{Guarded, Handler, ViaParts, ViaRequest},
    http::{Parts, Response, body::Body},
    response::{IntoResponse, Responses},
    router::operation::OperationCx,
    security::Guard,
};

/// Awaits a guard or extractor, short-circuiting into its rejection's response
/// to the request whose head is `$parts`.
macro_rules! or_respond {
    ($future:expr, $parts:expr) => {
        match $future.await {
            Ok(value) => value,
            Err(rejection) => return rejection.__into_response_for($parts),
        }
    };
}

/// The guard `$guard` admitted the request with ahead of its interceptors, or,
/// where none ran there, the guard run now.
macro_rules! guard {
    ($guard:ident, $parts:expr, $context:expr) => {
        match crate::security::admitted::<C, $guard>($parts) {
            Some(admitted) => admitted,
            None => or_respond!($guard::guard($parts, $context), $parts),
        }
    };
}

/// The three hidden [`Handler`] items a guarded implementation answers, which
/// run guard `$guard` ahead of the interceptors covering the operation.
macro_rules! guard_ahead {
    ($guard:ident) => {
        const __GUARDED: bool = true;

        fn __guard_type() -> Option<crate::__private::GuardType> {
            Some(crate::__private::GuardType::of::<$guard>())
        }

        fn __guard_ahead(
            parts: &mut Parts,
            context: &C,
        ) -> impl Future<Output = Option<Response>> + Send {
            crate::security::guard_ahead::<C, $guard>(parts, context)
        }
    };
}

/// Merges one argument's description and the responses of the rejection it
/// raises as `FromRequestParts` or `FromRequest`: none for a head extractor
/// that never refuses, and for a body extractor whose every 413 is the body
/// limit's, less that 413 where an interceptor setting the limit covers the
/// operation, since the extractor then never sends it.
macro_rules! describe_argument {
    ($ty:ident as FromRequestParts, $operation:expr) => {{
        <$ty as Describe>::describe($operation);
        if <$ty as FromRequestParts<C>>::__REFUSES {
            let rejected =
                <<$ty as FromRequestParts<C>>::Rejection as Responses>::__served_responses(
                    $operation.registry(),
                );
            $operation.add_responses(&rejected);
        }
    }};
    ($ty:ident as FromRequest, $operation:expr) => {{
        <$ty as Describe>::describe($operation);
        let rejected =
            if <$ty as FromRequest<C>>::__ONLY_LIMIT_413 && $operation.body_limit_replaced() {
                <<$ty as FromRequest<C>>::Rejection as Responses>::__served_responses_under_limit(
                    $operation.registry(),
                )
            } else {
                <<$ty as FromRequest<C>>::Rejection as Responses>::__served_responses(
                    $operation.registry(),
                )
            };
        $operation.add_responses(&rejected);
    }};
}

/// Emits the four implementations for one arity: with or without a guard, and
/// with the last argument consuming the body or reading the head only.
///
/// A guard's description declares its refusals itself, so its rejection's
/// responses are not merged: only the guard knows its schemes, and its
/// rejection's `Responses` would add a 403 a scheme that never forbids leaves
/// out. It is described through `Guard::__describe`, which names the context,
/// so the error its schemes' authenticators fail with is declared too.
macro_rules! impl_handler {
    ( $($head:ident),* ; $last:ident ) => {
        // --- the last argument consumes the body ---------------------------
        impl<C, F, Fut, Res, $($head,)* $last>
            Handler<C, (ViaRequest, $($head,)* $last)> for F
        where
            F: FnOnce($($head,)* $last) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = Res> + Send,
            Res: IntoResponse + Responses,
            C: Send + Sync + 'static,
            $( $head: FromRequestParts<C> + Describe, )*
            $last: FromRequest<C> + Describe,
        {
            #[allow(non_snake_case, unused_variables)]
            async fn call(self, parts: &mut Parts, body: Body, context: &C) -> Response {
                $( let $head = or_respond!($head::from_request_parts(parts, context), parts); )*
                let $last = or_respond!($last::from_request(parts, body, context), parts);
                self($($head,)* $last).await.into_response()
            }

            fn describe(operation: &mut OperationCx<'_>) {
                $( describe_argument!($head as FromRequestParts, operation); )*
                describe_argument!($last as FromRequest, operation);
                let returned = <Res as Responses>::responses(operation.registry());
                operation.add_responses(&returned);
            }
        }

        // --- every argument reads the head only ----------------------------
        impl<C, F, Fut, Res, $($head,)* $last>
            Handler<C, (ViaParts, $($head,)* $last)> for F
        where
            F: FnOnce($($head,)* $last) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = Res> + Send,
            Res: IntoResponse + Responses,
            C: Send + Sync + 'static,
            $( $head: FromRequestParts<C> + Describe, )*
            $last: FromRequestParts<C> + Describe,
        {
            const __READS_BODY: bool = false;

            #[allow(non_snake_case, unused_variables)]
            async fn call(self, parts: &mut Parts, _body: Body, context: &C) -> Response {
                $( let $head = or_respond!($head::from_request_parts(parts, context), parts); )*
                let $last = or_respond!($last::from_request_parts(parts, context), parts);
                self($($head,)* $last).await.into_response()
            }

            fn describe(operation: &mut OperationCx<'_>) {
                $( describe_argument!($head as FromRequestParts, operation); )*
                describe_argument!($last as FromRequestParts, operation);
                let returned = <Res as Responses>::responses(operation.registry());
                operation.add_responses(&returned);
            }
        }

        // --- a guard, then the last argument consumes the body -------------
        impl<C, F, Fut, Res, G, $($head,)* $last>
            Handler<C, (Guarded, ViaRequest, G, $($head,)* $last)> for F
        where
            F: FnOnce(G, $($head,)* $last) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = Res> + Send,
            Res: IntoResponse + Responses,
            C: Send + Sync + 'static,
            G: Guard<C>,
            $( $head: FromRequestParts<C> + Describe, )*
            $last: FromRequest<C> + Describe,
        {
            #[allow(non_snake_case, unused_variables)]
            async fn call(self, parts: &mut Parts, body: Body, context: &C) -> Response {
                let G = guard!(G, parts, context);
                $( let $head = or_respond!($head::from_request_parts(parts, context), parts); )*
                let $last = or_respond!($last::from_request(parts, body, context), parts);
                self(G, $($head,)* $last).await.into_response()
            }

            fn describe(operation: &mut OperationCx<'_>) {
                <G as Guard<C>>::__describe(operation);
                $( describe_argument!($head as FromRequestParts, operation); )*
                describe_argument!($last as FromRequest, operation);
                let returned = <Res as Responses>::responses(operation.registry());
                operation.add_responses(&returned);
            }

            guard_ahead!(G);
        }

        // --- a guard, then every argument reads the head only --------------
        impl<C, F, Fut, Res, G, $($head,)* $last>
            Handler<C, (Guarded, ViaParts, G, $($head,)* $last)> for F
        where
            F: FnOnce(G, $($head,)* $last) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = Res> + Send,
            Res: IntoResponse + Responses,
            C: Send + Sync + 'static,
            G: Guard<C>,
            $( $head: FromRequestParts<C> + Describe, )*
            $last: FromRequestParts<C> + Describe,
        {
            const __READS_BODY: bool = false;

            #[allow(non_snake_case, unused_variables)]
            async fn call(self, parts: &mut Parts, _body: Body, context: &C) -> Response {
                let G = guard!(G, parts, context);
                $( let $head = or_respond!($head::from_request_parts(parts, context), parts); )*
                let $last = or_respond!($last::from_request_parts(parts, context), parts);
                self(G, $($head,)* $last).await.into_response()
            }

            fn describe(operation: &mut OperationCx<'_>) {
                <G as Guard<C>>::__describe(operation);
                $( describe_argument!($head as FromRequestParts, operation); )*
                describe_argument!($last as FromRequestParts, operation);
                let returned = <Res as Responses>::responses(operation.registry());
                operation.add_responses(&returned);
            }

            guard_ahead!(G);
        }
    };
}

/// A handler that takes nothing needs no marker: there is nothing to tell
/// apart, so `A` is the empty tuple.
impl<C, F, Fut, Res> Handler<C, ()> for F
where
    F: FnOnce() -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send,
    Res: IntoResponse + Responses,
    C: Send + Sync + 'static,
{
    const __READS_BODY: bool = false;

    async fn call(self, parts: &mut Parts, body: Body, context: &C) -> Response {
        let _ = (parts, body, context);
        self().await.into_response()
    }

    fn describe(operation: &mut OperationCx<'_>) {
        let returned = <Res as Responses>::responses(operation.registry());
        operation.add_responses(&returned);
    }
}

/// A handler that takes a guard and nothing else reads the head only, so it
/// needs only the guard's marker.
impl<C, F, Fut, Res, G> Handler<C, (Guarded, G)> for F
where
    F: FnOnce(G) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send,
    Res: IntoResponse + Responses,
    C: Send + Sync + 'static,
    G: Guard<C>,
{
    const __READS_BODY: bool = false;

    #[allow(non_snake_case)]
    async fn call(self, parts: &mut Parts, _body: Body, context: &C) -> Response {
        let G = guard!(G, parts, context);
        self(G).await.into_response()
    }

    /// The guard declares its refusals itself, as in `impl_handler!`.
    fn describe(operation: &mut OperationCx<'_>) {
        <G as Guard<C>>::__describe(operation);
        let returned = <Res as Responses>::responses(operation.registry());
        operation.add_responses(&returned);
    }

    guard_ahead!(G);
}

impl_handler!(; T1);
impl_handler!(T1; T2);
impl_handler!(T1, T2; T3);
impl_handler!(T1, T2, T3; T4);
impl_handler!(T1, T2, T3, T4; T5);
impl_handler!(T1, T2, T3, T4, T5; T6);
impl_handler!(T1, T2, T3, T4, T5, T6; T7);
impl_handler!(T1, T2, T3, T4, T5, T6, T7; T8);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8; T9);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9; T10);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10; T11);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11; T12);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12; T13);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13; T14);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14; T15);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15; T16);
