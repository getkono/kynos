//! Middleware that declares what it does to the contract.
//!
//! A `tower::Layer` can change the status, rewrite the body, add headers, or
//! refuse the request, and its type says nothing about which. Kynos splits
//! middleware in two instead:
//!
//! - An [`Interceptor`] can affect the exchange, and declares how in its own
//!   signature: the responses it can answer with, the headers it adds, and the
//!   headers it reads are three associated types. Attaching one to a group
//!   documents its effect on every operation underneath.
//! - An [`Observer`] sees everything and changes nothing, so it needs to
//!   declare nothing. Logging, tracing and metrics live here, except a span
//!   the rest of the chain runs inside: holding one across it takes an
//!   interceptor that declares nothing, as `trace::TraceSpan` is.
//!
//! The `unchecked` feature restores `Layer` support, at the price of a
//! description marked non-authoritative.
//!
//! # Wire-visible but contract-neutral
//!
//! Headers HTTP itself defines -- `Content-Encoding`, the CORS set -- are
//! still *declared*, but their group sets [`HeaderParams::DESCRIBED`] to
//! `false`, so they stay out of the emitted description. `Vary` is not
//! declared at all: a group contributes its field names through
//! [`HeaderParams::VARIES`], a union rather than a claim, so two interceptors
//! covering one route can both vary on a field.
//!
//! [`HeaderParams::DESCRIBED`]: crate::extract::params::header::HeaderParams::DESCRIBED
//! [`HeaderParams::VARIES`]: crate::extract::params::header::HeaderParams::VARIES
//!
//! # The order a chain runs in
//!
//! **The first `intercept` call is the outermost interceptor.** Each scope's
//! own interceptors come before the ones a group or a nested router
//! contributed -- so a router's are outside a group's, and an endpoint's are
//! innermost of all.
//!
//! Order is not part of the type: [`CompatibleWith`](stack::CompatibleWith)
//! checks only that two interceptors do not add one header or answer with one
//! status. `docs/middleware.md`'s ordering section names the places order
//! matters, such as `Conditional` outside `Cache` and `Cache` outside `Cors`
//! and `Compression`.

/// Implements, for a type carrying phantom markers, the traits `#[derive]`
/// would only implement with every marker bounded too.
///
/// `Name<P, ..> where Q, .. { marker: _, field, .. }: Traits` names the marker
/// and every other field; each impl destructures `self` by them, so a new field
/// is a compile error at the invocation. A parameter after `where` is held by a
/// field, and is bounded on each trait. `Traits` takes:
///
/// - `Copy`, with a `Clone` that copies; `Clone` alone clones field by field.
/// - `Debug`, printing every field but the marker; `Debug(..)` prints `..` for
///   it.
/// - `PartialEq`, comparing every field but the marker, with `Eq`.
/// - `new`, a constructor and `Default` for a refusal with no other field.
macro_rules! marker_traits {
    (
        $name:ident<$($param:ident),+> $(where $($held:ident),+)?
        { $marker:ident: _ $(, $field:ident)* $(,)? }: $($traits:tt)+
    ) => {
        marker_traits!(
            @each [$name [$($param),+] [$($($held),+)?] $marker [$($field),*]] $($traits)+
        );
    };

    (@each $type:tt) => {};
    (@each $type:tt Debug(..) $(, $($rest:tt)*)?) => {
        marker_traits!(@Debug finish_non_exhaustive $type);
        marker_traits!(@each $type $($($rest)*)?);
    };
    (@each $type:tt $trait:ident $(, $($rest:tt)*)?) => {
        marker_traits!(@$trait $type);
        marker_traits!(@each $type $($($rest)*)?);
    };
    (@Debug $type:tt) => {
        marker_traits!(@Debug finish $type);
    };

    (@Copy [$name:ident [$($param:ident),+] [$($held:ident),*] $marker:ident [$($field:ident),*]]) => {
        impl<$($param),+> Clone for $name<$($param),+>
        where
            $($held: Copy,)*
        {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl<$($param),+> Copy for $name<$($param),+> where $($held: Copy,)* {}
    };
    (@Clone [$name:ident [$($param:ident),+] [$($held:ident),*] $marker:ident [$($field:ident),*]]) => {
        impl<$($param),+> Clone for $name<$($param),+>
        where
            $($held: Clone,)*
        {
            fn clone(&self) -> Self {
                let Self { $($field,)* $marker: _ } = self;

                Self {
                    $($field: Clone::clone($field),)*
                    $marker: ::std::marker::PhantomData,
                }
            }
        }
    };
    (@Debug $finish:ident [$name:ident [$($param:ident),+] [$($held:ident),*] $marker:ident [$($field:ident),*]]) => {
        impl<$($param),+> ::std::fmt::Debug for $name<$($param),+>
        where
            $($held: ::std::fmt::Debug,)*
        {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                let Self { $($field,)* $marker: _ } = self;

                formatter
                    .debug_struct(stringify!($name))
                    $(.field(stringify!($field), $field))*
                    .$finish()
            }
        }
    };
    (@PartialEq [$name:ident [$($param:ident),+] [$($held:ident),*] $marker:ident [$($field:ident),*]]) => {
        impl<$($param),+> PartialEq for $name<$($param),+>
        where
            $($held: PartialEq,)*
        {
            fn eq(&self, other: &Self) -> bool {
                let Self { $($field,)* $marker: _ } = self;
                let _ = other;

                true $(&& *$field == other.$field)*
            }
        }

        impl<$($param),+> Eq for $name<$($param),+> where $($held: Eq,)* {}
    };
    (@new [$name:ident [$($param:ident),+] [$($held:ident),*] $marker:ident []]) => {
        impl<$($param),+> $name<$($param),+> {
            /// The refusal itself, which carries nothing but its type.
            #[must_use]
            pub fn new() -> Self {
                Self {
                    $marker: ::std::marker::PhantomData,
                }
            }
        }

        impl<$($param),+> Default for $name<$($param),+> {
            fn default() -> Self {
                Self::new()
            }
        }
    };
}

pub mod catch_panic;
pub mod contribution;
pub mod cors;
pub mod csrf;
pub mod limits;
pub mod rate_limit;
pub mod request_id;
pub mod security_headers;
pub mod stack;
pub mod stamp;
pub mod trusted_hosts;

// Never `pub`, so `Pin<Box<dyn Future>>` reaches no user signature.
pub(crate) mod erased;

#[cfg(feature = "cache")]
pub mod cache;
#[cfg(feature = "compression")]
pub mod compression;
#[cfg(feature = "cache")]
pub mod conditional;
#[cfg(feature = "cookie")]
pub mod cookies;
#[cfg(feature = "compression")]
pub mod decompression;
#[cfg(feature = "trace")]
pub mod trace;

use std::{future::Future, sync::Arc};

use crate::{
    extract::params::header::{DecodeHeaders, EncodeHeaders},
    http::{Request, Response},
    middleware::erased::{ErasedInterceptor, ErasedTerminal},
    response::ShortCircuit,
    router::{group::Methods, operation::Route},
};

/// Middleware that can affect the exchange, and says how in its own signature.
///
/// Each associated type is both the obligation and the declaration:
///
/// * [`Short`](Interceptor::Short) is the only way to answer without reaching
///   the handler, and its [`Responses`](crate::response::Responses) is what
///   the document prints. Use [`Infallible`](std::convert::Infallible) to
///   always continue.
/// * [`Adds`](Interceptor::Adds) is the response headers this interceptor
///   attaches. [`Next::run`] yields `Continued<()>` and
///   [`Continued::with_headers`] is the only way to reach `Continued<H>`, so
///   the headers attached are exactly the ones declared.
/// * [`Reads`](Interceptor::Reads) is the request headers it consumes, handed
///   over already extracted.
///
/// The `C: Sync + 'static` bound is what makes [`Next`] `Send`
/// unconditionally.
///
/// # What is left undeclared
///
/// [`Continued::take_body`] and [`Continued::set_body`] rewrite a body without
/// declaring anything. Injecting a route and retrying are not expressible here
/// at all; the first is what the `unchecked` escape hatches are for. See
/// [`docs/middleware.md`] for the invariant this buys and the one it does not.
///
/// [`docs/middleware.md`]: https://github.com/getkono/kynos/blob/master/docs/middleware.md
pub trait Interceptor<C: Sync + 'static>: Send + Sync + 'static {
    /// Request headers this interceptor reads, and therefore declares.
    ///
    /// `()` when it reads none.
    type Reads: DecodeHeaders + Send;

    /// Response headers this interceptor adds to a forwarded response.
    ///
    /// `()` when it adds none.
    type Adds: EncodeHeaders;

    /// Responses this interceptor produces without reaching the handler.
    ///
    /// [`Infallible`](std::convert::Infallible) when it always continues, which
    /// declares nothing.
    type Short: ShortCircuit;

    /// The declared responses [`Adds`](Interceptor::Adds) is described on.
    ///
    /// Only where the group is described at all, which
    /// [`HeaderParams::DESCRIBED`] decides. Defaults to
    /// [`Placement::Success`].
    ///
    /// [`HeaderParams::DESCRIBED`]: crate::extract::params::header::HeaderParams::DESCRIBED
    const ADDS_ON: Placement = Placement::Success;

    /// Which of the operations this interceptor is mounted over it covers,
    /// by what reads their body beneath it. Defaults to [`Covers::Every`].
    ///
    /// An operation it does not cover neither runs it nor declares it, at
    /// whatever scope it is mounted. The collision check still compares it
    /// with every interceptor it is mounted beside, since no value narrows
    /// what it covers to operations another one leaves out.
    const COVERS: Covers = Covers::Every;

    /// Whether this interceptor may read the request body itself, rather than
    /// leave it for what runs beneath. Defaults to `true`.
    ///
    /// An interceptor mounted above this one covering
    /// [`Covers::BodyReading`], such as
    /// [`BodySize`](limits::body_size::BodySize), keeps covering every
    /// operation this one runs on while it may read, so a body buffered here
    /// stays bounded even where the handler reads none. Set it to `false` for
    /// one that touches only the head, or only wraps the body for whatever
    /// beneath reads it, so the limit above can leave a head-only operation
    /// alone.
    const READS_BODY: bool = true;

    /// Not part of the API: the methods of the operations a stack element
    /// covers, which the collision check reads.
    ///
    /// Every interceptor but [`When`](stack::When) leaves it at its default,
    /// and mounting one that does not fails to compile.
    #[doc(hidden)]
    const __METHODS: Methods = Methods::EVERY;

    /// Not part of the API: whether this interceptor sets the limit a body
    /// extractor beneath it reads under, refusing past it with its own 413.
    ///
    /// An extractor whose every 413 is that limit's can then never send its
    /// own, so an operation this covers declares this interceptor's 413 in
    /// its place. Only
    /// [`BodySize`](limits::body_size::BodySize) and the `compression`
    /// feature's `Decompression` set it: the limit is crate-private, so no
    /// other interceptor moves it.
    #[doc(hidden)]
    const __SETS_BODY_LIMIT: bool = false;

    /// Not part of the API: the refusal this interceptor shares with any
    /// other naming the same one, which the collision check then lets cover
    /// an operation beside it.
    ///
    /// Only a [`RateLimit`](rate_limit::RateLimit) names one: two limiters of
    /// one spelling and one problem type answer the same 429 with the same
    /// fields, and the response sent carries the refusing limiter's fields, or
    /// the tightest allowance. Another interceptor copying a limiter's is
    /// exempt only where its `Adds` and `Short` claim exactly what the limiter
    /// does.
    #[doc(hidden)]
    const __SHARES_REFUSAL: Option<crate::__private::SharedRefusal> = None;

    /// Not part of the API: every guard whose admission this interceptor
    /// keys on, each of which the router refuses to build unless a scope's
    /// `guard_first` runs that guard ahead of it.
    ///
    /// Every interceptor but a [`RateLimit`](rate_limit::RateLimit), which
    /// answers what its policy's
    /// [`reads_admitted`](rate_limit::decision::RateLimitPolicy::reads_admitted)
    /// does, leaves it at its default, naming none. Read only while the
    /// router is built, never per request.
    // Its one viable mutant is another empty list, which is this one.
    #[cfg_attr(test, mutants::skip)]
    #[doc(hidden)]
    fn __reads_admitted(&self) -> Vec<crate::__private::GuardType> {
        Vec::new()
    }

    /// Handles a request, calling `next` to continue.
    ///
    /// `reads` arrives already extracted from the request headers; a failure to
    /// extract it is answered before this is called.
    fn intercept(
        &self,
        request: Request,
        reads: Self::Reads,
        context: &C,
        next: Next<'_, C>,
    ) -> impl Future<Output = Result<Continued<Self::Adds>, Self::Short>> + Send;
}

/// Which of an operation's declared responses an interceptor's response headers
/// are described on: its [`Interceptor::ADDS_ON`].
///
/// A declaration rather than a guarantee. [`Continued::with_headers`] attaches
/// the group to whatever response the rest of the chain produced, and an
/// interceptor may write the same fields onto its own
/// [`Short`](Interceptor::Short) response; only its author knows which
/// responses actually carry them. `docs/middleware.md`, "Where a described
/// header lands", gives the reasoning.
///
/// Each placement files the header on the declared responses it reaches, under
/// whatever key each is already declared at, and never mints an entry, a range
/// included. It leaves a header that response already declares, in any case,
/// alone. A Kynos refusal is no `$ref` here: it is declared in place, and
/// shared under `components/responses` only once described.
///
/// [`Every`](Self::Every) and [`Problems`](Self::Problems) also reach a
/// response held as a `$ref` to a component the router's description
/// declares, a [`map_openapi`](crate::Router::map_openapi) edit's included,
/// by what that component is. The header is filed on the component where
/// every reference to it is covered, and on a copy written in place of each
/// covered reference otherwise. [`Success`](Self::Success) is filed before
/// any edit runs, so it leaves a `$ref` alone, as does every placement on a
/// reference an edit rewrote.
///
/// The 500 of a panic recovered around the interceptor never passes through
/// it, so no placement files the header on that 500: a router's or group's
/// `catch_panics` wraps every interceptor of both scopes, and an endpoint's
/// wraps its own and, for a guard a scope's `guard_first` runs ahead, every
/// interceptor mounted after that point. Where something else answering the
/// operation's 500 does pass through, the header is declared on it without
/// `required`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Placement {
    /// Every successful (`2XX`) response the operation declares when this
    /// interceptor is described: the handler's and an extractor's, never a
    /// response only a short circuit or panic recovery adds after it.
    #[default]
    Success,

    /// Every response the finished operation declares, whatever contributed
    /// it: the handler, an extractor, any interceptor's short circuit this one
    /// included, and the 500 of a panic recovered inside this interceptor.
    ///
    /// For a header written onto every response, as a request identifier is.
    Every,

    /// Every response the finished operation declares with an
    /// `application/problem+json` body, and no other.
    ///
    /// For a header meaningful only on a failure, as `Retry-After` on a 429 or
    /// 503 is.
    Problems,
}

/// Which operations an interceptor covers, by what reads their request body:
/// its [`Interceptor::COVERS`].
///
/// Settled when the router is built, from each operation's handler type and
/// the [`Interceptor::READS_BODY`] of each interceptor beneath, so a request
/// pays nothing for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Covers {
    /// Every operation it is mounted over.
    #[default]
    Every,

    /// Only the operations whose request body something beneath it reads:
    /// the handler, where its last argument is a
    /// [`FromRequest`](crate::extract::FromRequest) extractor such as
    /// `Json<T>` rather than one reading the head alone, or an interceptor
    /// mounted beneath this one whose [`Interceptor::READS_BODY`] says it may.
    ///
    /// For an interceptor whose only work is on the request body, as
    /// [`BodySize`](limits::body_size::BodySize)'s is: on an operation whose
    /// body nothing reads it could only declare a refusal it never makes. A
    /// request no operation matched has no handler to read it, so a router's
    /// own interceptor covering this leaves its fallbacks alone unless a
    /// router interceptor beneath it may read the body. An operation
    /// with no handler of Kynos's, such as an `unchecked` route or a
    /// hand-written [`Endpoint`](crate::router::endpoint::Endpoint), counts
    /// as reading one, so it is never left uncovered by accident.
    BodyReading,
}

impl Covers {
    /// Whether an operation is covered where `reads_body` says whether
    /// something beneath the interceptor reads its body.
    pub(crate) const fn reaches(self, reads_body: bool) -> bool {
        match self {
            Self::Every => true,
            Self::BodyReading => reads_body,
        }
    }
}

/// An interceptor configured with a combination it cannot honour.
///
/// Checked once, where the interceptor is constructed or while the router is
/// assembled, and never per request.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MiddlewareError {
    /// A [`Cors`](cors::Cors) permitted every origin and credentials together.
    ///
    /// The CORS protocol forbids `Access-Control-Allow-Origin: *` on a
    /// credentialed response, and echoing the request's origin instead would
    /// grant every origin credentialed access.
    #[error(
        "a CORS configuration permits any origin and also permits credentials, which the protocol \
         forbids; drop `allow_credentials`, or replace `allow_any_origin` with the origins \
         `allow_origins` should name"
    )]
    CredentialedWildcardOrigin,

    /// A [`Cors`](cors::Cors) exposed every response header and also permitted
    /// credentials.
    ///
    /// On a credentialed response the CORS protocol reads
    /// `Access-Control-Expose-Headers: *` as the literal field name `*` rather
    /// than as a wildcard, so the pair silently exposes nothing.
    #[error(
        "a CORS configuration exposes every response header and also permits credentials, which \
         the protocol reads as exposing a header literally named `*`; name the headers \
         `expose_headers` should expose, or drop `allow_credentials`"
    )]
    CredentialedWildcardExposure,

    /// A [`Stamp`](stamp::Stamp) was given a header group holding a value
    /// that is not a field value (RFC 9110 section 5.5), so no response could
    /// carry the group it declares.
    ///
    /// Boxed, so the field name it holds widens neither this error nor
    /// every `kynos::Result`.
    #[error("a `Stamp` was given a header group that no response can carry")]
    UnencodableStamp(#[source] Box<crate::extract::params::header::UnencodableHeader>),
}

/// A response that came back through the rest of the chain.
///
/// Obtainable only from [`Next::run`], so an interceptor either forwards what
/// the chain produced or answers with its [`Interceptor::Short`].
///
/// `H` records the header group attached. It starts as `()` and only
/// [`with_headers`](Continued::with_headers) changes it.
#[must_use = "a `Continued` is the response; dropping it drops what the chain produced"]
pub struct Continued<H = ()> {
    response: Response,
    _headers: std::marker::PhantomData<fn() -> H>,
}

impl<H> std::fmt::Debug for Continued<H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Continued")
            .field("status", &self.response.status())
            .finish_non_exhaustive()
    }
}

impl Continued<()> {
    /// Wraps what the rest of the chain produced.
    pub(crate) fn new(response: Response) -> Self {
        Self {
            response,
            _headers: std::marker::PhantomData,
        }
    }

    /// Attaches a declared header group.
    ///
    /// Changes the type, so an interceptor whose `Adds` names a group has to
    /// call this to return at all. Available on `Continued<()>` alone, so a
    /// response carries exactly one group.
    ///
    /// A group that refuses to [`encode`](EncodeHeaders::encode) replaces
    /// what the chain produced with a 500, rather than letting it go out
    /// without a field the group declares.
    // By value so the call reads `.with_headers(Group { .. })`.
    #[allow(clippy::needless_pass_by_value)]
    pub fn with_headers<G: EncodeHeaders>(mut self, headers: G) -> Continued<G> {
        crate::response::headers::write_or_refuse(&mut self.response, &headers);
        self.retag()
    }

    /// Attaches group `G` from the fields it already encoded, as
    /// [`with_headers`](Continued::with_headers) does, for an interceptor that
    /// set the same fields on the request, or encoded them once for every
    /// response.
    pub(crate) fn with_encoded<G: EncodeHeaders>(
        mut self,
        encoded: impl IntoIterator<Item = (crate::http::HeaderName, crate::http::HeaderValue)>,
    ) -> Continued<G> {
        crate::response::headers::write_encoded::<G>(self.response.headers_mut(), encoded);
        self.retag()
    }

    /// Attaches group `G` by having `write` insert its fields onto the
    /// response, for a group that cannot refuse and so needs no
    /// [`encode`](EncodeHeaders::encode)d list between the two.
    ///
    /// `write` must insert only fields `G::NAMES` declares; `VARIES` is merged
    /// here, as [`with_headers`](Continued::with_headers) merges it.
    // Gated on its one caller's feature, which an item of a shared type
    // cannot take from a module line.
    #[cfg(feature = "cache")]
    pub(crate) fn with_written<G: EncodeHeaders>(
        mut self,
        write: impl FnOnce(&mut crate::http::HeaderMap),
    ) -> Continued<G> {
        write(self.response.headers_mut());
        crate::http::vary_on(self.response.headers_mut(), G::VARIES);
        self.retag()
    }
}

// Construction, not a bound, keeps `H` a header group.
impl<H> Continued<H> {
    /// The status the chain produced.
    ///
    /// Read-only: a status an interceptor invents is one no type declared.
    #[must_use]
    pub fn status(&self) -> crate::http::StatusCode {
        self.response.status()
    }

    /// The headers the chain produced.
    ///
    /// Read-only: [`with_headers`](Continued::with_headers) is the only way to
    /// add one.
    #[must_use]
    pub fn headers(&self) -> &crate::http::HeaderMap {
        self.response.headers()
    }

    /// The extensions the chain produced.
    ///
    /// Read-only. A handler puts a value in and an interceptor that knows the
    /// type takes it out; an extension has no wire form, so nothing is
    /// described.
    #[must_use]
    pub fn extensions(&self) -> &crate::http::Extensions {
        self.response.extensions()
    }

    /// Takes the body out, leaving an empty one behind.
    ///
    /// Paired with [`set_body`](Continued::set_body) for anything that reads a
    /// response and hands the same bytes on. The status and headers are
    /// untouched by both halves.
    #[must_use = "the body is removed; put one back with `set_body`"]
    pub fn take_body(&mut self) -> crate::http::body::Body {
        std::mem::take(self.response.body_mut())
    }

    /// Puts a body back.
    ///
    /// An encoding a consumer has to know about is a header, so it still
    /// belongs in [`Adds`](Interceptor::Adds).
    pub fn set_body(&mut self, body: crate::http::body::Body) {
        *self.response.body_mut() = body;
    }

    /// Sets a response extension, for an interceptor that hands a value to
    /// whatever is outside it, observers included.
    ///
    /// Crate-private: an extension has no wire form and so needs no
    /// declaration, but each value set here is one the framework documents
    /// where it is set.
    pub(crate) fn insert_extension<T: Clone + Send + Sync + 'static>(&mut self, value: T) {
        self.response.extensions_mut().insert(value);
    }

    /// Removes a field the declared group `G` names.
    ///
    /// For a field the interceptor owns that has stopped being true, such as
    /// `Content-Length` over a streamed encode, or `Strict-Transport-Security`
    /// over plain transport.
    pub(crate) fn remove_declared<G: crate::extract::params::header::HeaderParams>(
        &mut self,
        name: &crate::http::HeaderName,
    ) {
        debug_assert!(
            G::NAMES
                .iter()
                .any(|declared| crate::http::header_name_eq(declared, name.as_str())),
            "`{}` removes `{}`, which its `NAMES` does not declare",
            std::any::type_name::<G>(),
            name.as_str(),
        );

        self.response.headers_mut().remove(name);
    }

    /// Unwraps into the response, for the machinery that writes it.
    pub(crate) fn into_response(self) -> Response {
        self.response
    }

    /// Hands a response on under group `G`, which it already carries.
    ///
    /// Only for fields an interceptor beneath wrote, of the group this one
    /// adds, which the collision check lets two interceptors share only
    /// where their [`Interceptor::__SHARES_REFUSAL`] agree.
    pub(crate) fn keeping<G: EncodeHeaders>(self) -> Continued<G> {
        self.retag()
    }

    /// Hands a response on under group `G` without writing it.
    ///
    /// Only for a request no operation matched ([`Next::route`] is `None`):
    /// nothing describes that response, so no declaration goes unkept.
    pub(crate) fn unrouted<G>(self) -> Continued<G> {
        self.retag()
    }

    /// The same response under group `G`, for a caller that has written the
    /// group or need not write one.
    fn retag<G>(self) -> Continued<G> {
        Continued {
            response: self.response,
            _headers: std::marker::PhantomData,
        }
    }
}

/// The remainder of the interceptor chain.
///
/// A cursor over a slice; reaching the end calls the endpoint.
pub struct Next<'a, C> {
    remaining: &'a [Arc<dyn ErasedInterceptor<C>>],
    terminal: &'a dyn ErasedTerminal<C>,
    context: &'a C,
    route: Option<Route<'a>>,
    /// The problem policy each refusal along the chain is rendered under.
    ///
    /// Eight bytes in every interceptor's future, which holds the `Next` it
    /// is handed until it runs it.
    problems: crate::__private::Refusing,
}

impl<C> std::fmt::Debug for Next<'_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Next")
            .field("remaining", &self.remaining.len())
            .field("route", &self.route)
            .finish_non_exhaustive()
    }
}

impl<'a, C: Sync + 'static> Next<'a, C> {
    /// Begins a chain.
    pub(crate) fn new(
        remaining: &'a [Arc<dyn ErasedInterceptor<C>>],
        terminal: &'a dyn ErasedTerminal<C>,
        context: &'a C,
        route: Option<Route<'a>>,
    ) -> Self {
        Self {
            remaining,
            terminal,
            context,
            route,
            problems: crate::__private::Refusing::default(),
        }
    }

    /// Renders each refusal along the chain under `problems`, the policy
    /// the router installed.
    pub(crate) fn with_problems(mut self, problems: Option<crate::error::members::Policy>) -> Self {
        self.problems = crate::__private::Refusing(problems);
        self
    }

    /// Runs the rest of the chain.
    ///
    /// The only source of a [`Continued`].
    ///
    /// `request` is handed to the next layer when this is called rather than
    /// when the returned future is first polled, so that the future holds the
    /// rest of the chain and no copy of the request. The next layer's own work
    /// still waits for that poll; only its header extraction, and whatever its
    /// `intercept` does before returning a future, runs at the call.
    ///
    /// That work therefore runs outside anything wrapped around the returned
    /// future: `.instrument(span)` and a task-local's `scope` do not cover it,
    /// so an inner `SetCookies` calls its `CookieSource` outside both. Enter the context
    /// around the call as well, as in `span.in_scope(|| next.run(request))`,
    /// or make the call inside an `async move` block that the wrapper takes,
    /// which keeps the request in that block until it is first polled. A
    /// timer such as `tokio::time::timeout` starts after that work, which,
    /// being synchronous, it could never have interrupted.
    pub fn run(self, request: Request) -> impl Future<Output = Continued<()>> + Send + 'a {
        // The policy rides in the interceptor's arm, the only one reading it.
        // It widens nothing here, the terminal arm's tag fitting in the
        // pointer's niche, but leaves no niche for an enum around this future.
        enum Rest<I, T> {
            Interceptor(I, crate::__private::Refusing),
            Terminal(T),
        }

        let problems = self.problems;
        let mut rest = match self.remaining.split_first() {
            Some((head, remaining)) => {
                let next = Self {
                    remaining,
                    terminal: self.terminal,
                    context: self.context,
                    route: self.route,
                    problems,
                };
                Rest::Interceptor((**head).intercept(request, self.context, next), problems)
            }
            None => Rest::Terminal(self.terminal.call(request, self.context)),
        };

        // Both arms are boxed, so polling them in place needs no pinning here.
        std::future::poll_fn(move |context| {
            match &mut rest {
                Rest::Interceptor(intercepted, problems) => {
                    intercepted.as_mut().poll_settle(context, *problems)
                }
                Rest::Terminal(terminal) => terminal.as_mut().poll(context),
            }
            .map(Continued::new)
        })
    }

    /// The operation this request matched.
    ///
    /// `None` when no operation did: a router's own interceptors also run
    /// around the 404, 308, 405 and 501 it answers then, which no operation
    /// produces and the description does not cover.
    #[must_use]
    pub fn route(&self) -> Option<Route<'a>> {
        self.route
    }
}

/// Middleware that observes without altering.
///
/// It contributes nothing to the description, so it needs no declaration and
/// can see everything.
///
/// Every hook is handed the router's context last, so state the application
/// already owns, such as a metrics registry, is read from it rather than
/// cloned into the observer. `route` is `None` when no operation matched.
///
/// Exactly one of [`on_response`](Observer::on_response) and
/// [`on_abandoned`](Observer::on_abandoned) follows each
/// [`on_request`](Observer::on_request), so a gauge one raises the other
/// lowers, and it never only climbs.
///
/// That holds only while no hook panics, since no hook call is guarded: a
/// hook is called on each observer in turn, and one that panics ends that
/// turn. A panicking `on_request` leaves the observers already told of the
/// request with neither ending, and a panicking `on_response` or
/// `on_abandoned` leaves the observers after it with neither. An
/// `on_abandoned` that panics while a panic nothing recovered is unwinding
/// aborts the process, as any panic in a drop does then. A hook should
/// record and return, never panic.
pub trait Observer<C>: Send + Sync + 'static {
    /// Called when a request arrives, before any interceptor.
    ///
    /// Does nothing unless implemented, so an observer that only reads
    /// responses implements [`on_response`](Observer::on_response) alone.
    // Its one mutant is an empty body, which is what this body amounts to; the
    // defaults below are skipped for the same reason.
    #[cfg_attr(test, mutants::skip)]
    fn on_request(&self, request: &Request, route: Option<Route<'_>>, context: &C) {
        let _ = (request, route, context);
    }

    /// Called when a response is about to be written.
    ///
    /// [`Exchange::elapsed`] measures producing the response head, not
    /// delivering the body; a streaming response is reported long before its
    /// last frame. Exactly one of [`on_complete`](Observer::on_complete), for
    /// a body that finished, and [`on_disconnect`](Observer::on_disconnect),
    /// for one that did not, follows.
    fn on_response(&self, exchange: &Exchange<'_>, context: &C);

    /// Called when a request is dropped before its response head was
    /// produced, in place of [`on_response`](Observer::on_response).
    ///
    /// The client left, or the connection closed, while an interceptor or the
    /// handler was still working. A panic that nothing recovers is reported
    /// the same way, since no response follows it either.
    ///
    /// Called from the drop of the request's future, on whatever task held
    /// it: record and return, never block or await.
    // Equivalent, as `on_request`'s is.
    #[cfg_attr(test, mutants::skip)]
    fn on_abandoned(&self, abandonment: &Abandonment<'_>, context: &C) {
        let _ = (abandonment, context);
    }

    /// Called when the response body [`on_response`](Observer::on_response)
    /// reported was read to its end.
    ///
    /// The last frame was handed to the connection, which may still be
    /// buffering it: this is the end of producing the body, not an
    /// acknowledgement from the peer. A body with nothing to send, such as a
    /// 204's or a HEAD response's, completes once the connection releases it.
    ///
    /// Called from whatever task reads or drops the body: record and return,
    /// never block or await.
    // Equivalent, as `on_request`'s is.
    #[cfg_attr(test, mutants::skip)]
    fn on_complete(&self, route: Option<Route<'_>>, completion: &Completion, context: &C) {
        let _ = (route, completion, context);
    }

    /// Called when a response body was dropped before its end.
    ///
    /// The peer did not receive the response
    /// [`on_response`](Observer::on_response) already reported: a download
    /// cancelled, a long poll abandoned, an event stream whose reader went
    /// away. A body that failed part-way is reported the same way.
    ///
    /// `elapsed` runs from the request arriving to the body being dropped.
    ///
    /// A client that leaves while the handler is still working has no body to
    /// drop yet; [`on_abandoned`](Observer::on_abandoned) reports it instead.
    ///
    /// Called once the body has been released, so whatever it owned is gone;
    /// a body whose own drop panics is still reported, once. Called from the
    /// drop on whatever task last held the body: record and return, never
    /// block or await.
    // Equivalent, as `on_request`'s is.
    #[cfg_attr(test, mutants::skip)]
    fn on_disconnect(&self, route: Option<Route<'_>>, elapsed: std::time::Duration, context: &C) {
        let _ = (route, elapsed, context);
    }

    /// Called when a panic was recovered, at whichever scope asked for
    /// recovery — the router, a group or one endpoint — before
    /// [`on_response`](Observer::on_response) sees the 500 it became.
    ///
    /// `route` names the operation the panic unwound out of, and is `None`
    /// only for one out of a router's own interceptor around a request no
    /// operation matched. A panic is reported once, by the innermost scope
    /// that recovered it.
    /// Not reported: a panic nothing recovers, which
    /// [`on_abandoned`](Observer::on_abandoned) reports as the request it
    /// cost, or one whose 500 an outer interceptor replaced with a short
    /// circuit of its own.
    // Equivalent, as `on_request`'s is.
    #[cfg_attr(test, mutants::skip)]
    fn on_panic(
        &self,
        payload: &(dyn std::any::Any + Send),
        route: Option<Route<'_>>,
        context: &C,
    ) {
        let _ = (payload, route, context);
    }
}

/// Forwards every hook to the shared observer, so one observer can be
/// installed on several routers.
///
/// This impl and the one for `Box<O>` cover every `Arc` and `Box` of an
/// observer, so an application cannot implement `Observer` for one of its
/// own: it installs the wrapper, and implements the trait on what it wraps.
///
/// ```
/// use std::sync::Arc;
///
/// use kynos::{Router, middleware::{Exchange, Observer}};
///
/// struct Metrics;
///
/// impl<C> Observer<C> for Metrics {
///     fn on_response(&self, exchange: &Exchange<'_>, _: &C) {
///         let _ = exchange.response.status();
///     }
/// }
///
/// let metrics = Arc::new(Metrics);
/// let public = Router::<()>::new().observe(Arc::clone(&metrics));
/// let operator = Router::<()>::new().observe(metrics);
/// # let _ = (public, operator);
/// ```
impl<C, O: Observer<C> + ?Sized> Observer<C> for Arc<O> {
    fn on_request(&self, request: &Request, route: Option<Route<'_>>, context: &C) {
        (**self).on_request(request, route, context);
    }

    fn on_response(&self, exchange: &Exchange<'_>, context: &C) {
        (**self).on_response(exchange, context);
    }

    fn on_abandoned(&self, abandonment: &Abandonment<'_>, context: &C) {
        (**self).on_abandoned(abandonment, context);
    }

    fn on_complete(&self, route: Option<Route<'_>>, completion: &Completion, context: &C) {
        (**self).on_complete(route, completion, context);
    }

    fn on_disconnect(&self, route: Option<Route<'_>>, elapsed: std::time::Duration, context: &C) {
        (**self).on_disconnect(route, elapsed, context);
    }

    fn on_panic(
        &self,
        payload: &(dyn std::any::Any + Send),
        route: Option<Route<'_>>,
        context: &C,
    ) {
        (**self).on_panic(payload, route, context);
    }
}

/// Forwards every hook to the boxed observer, so a `Box<dyn Observer<C>>`
/// chosen at runtime installs as one.
impl<C, O: Observer<C> + ?Sized> Observer<C> for Box<O> {
    fn on_request(&self, request: &Request, route: Option<Route<'_>>, context: &C) {
        (**self).on_request(request, route, context);
    }

    fn on_response(&self, exchange: &Exchange<'_>, context: &C) {
        (**self).on_response(exchange, context);
    }

    fn on_abandoned(&self, abandonment: &Abandonment<'_>, context: &C) {
        (**self).on_abandoned(abandonment, context);
    }

    fn on_complete(&self, route: Option<Route<'_>>, completion: &Completion, context: &C) {
        (**self).on_complete(route, completion, context);
    }

    fn on_disconnect(&self, route: Option<Route<'_>>, elapsed: std::time::Duration, context: &C) {
        (**self).on_disconnect(route, elapsed, context);
    }

    fn on_panic(
        &self,
        payload: &(dyn std::any::Any + Send),
        route: Option<Route<'_>>,
        context: &C,
    ) {
        (**self).on_panic(payload, route, context);
    }
}

/// A response head about to be written, as [`Observer::on_response`] reports
/// it.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Exchange<'a> {
    /// The request's method, as it arrived: `HEAD` for a `HEAD` that a `GET`
    /// answers, and whatever token the client sent where no operation matched.
    pub method: &'a crate::http::Method,
    /// The response, with a HEAD's content already shed, since that is what
    /// the peer will receive.
    pub response: &'a Response,
    /// The operation that answered; `None` for an answer the router gives
    /// itself, such as a 404 or a 405.
    pub route: Option<Route<'a>>,
    /// From the request arriving to the response head being ready.
    pub elapsed: std::time::Duration,
}

impl<'a> Exchange<'a> {
    /// Reports a response head.
    ///
    /// The router reports each one it writes; this is for a test that hands
    /// an observer an exchange directly, without serving a request. A field
    /// added later starts from a default and gets a setter of its own, so this
    /// signature stays as it is.
    ///
    /// ```
    /// use std::{sync::Mutex, time::Duration};
    ///
    /// use kynos::{
    ///     http::{Method, Response, StatusCode, body::Body},
    ///     middleware::{Exchange, Observer},
    ///     openapi::Method as Operation,
    ///     router::operation::Route,
    /// };
    ///
    /// /// Counts responses by operation and status.
    /// #[derive(Default)]
    /// struct Metrics(Mutex<Vec<(String, StatusCode)>>);
    ///
    /// impl<C> Observer<C> for Metrics {
    ///     fn on_response(&self, exchange: &Exchange<'_>, _: &C) {
    ///         let operation = exchange.route.map_or("unmatched", |route| route.operation_id());
    ///         let mut seen = self.0.lock().unwrap();
    ///         seen.push((operation.to_owned(), exchange.response.status()));
    ///     }
    /// }
    ///
    /// let metrics = Metrics::default();
    /// let mut response = Response::new(Body::empty());
    /// *response.status_mut() = StatusCode::NOT_FOUND;
    /// let route = Route::new("/pets/{id}", "getPet", Operation::Get);
    ///
    /// let exchange = Exchange::new(&Method::GET, &response, Some(route), Duration::ZERO);
    /// Observer::<()>::on_response(&metrics, &exchange, &());
    ///
    /// assert_eq!(
    ///     *metrics.0.lock().unwrap(),
    ///     [("getPet".to_owned(), StatusCode::NOT_FOUND)]
    /// );
    /// ```
    #[must_use]
    pub fn new(
        method: &'a crate::http::Method,
        response: &'a Response,
        route: Option<Route<'a>>,
        elapsed: std::time::Duration,
    ) -> Self {
        Self {
            method,
            response,
            route,
            elapsed,
        }
    }
}

/// A request dropped before its response head, as [`Observer::on_abandoned`]
/// reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Abandonment<'a> {
    /// The request's method, as it arrived.
    pub method: &'a crate::http::Method,
    /// The operation the request was routed to; `None` where none matched.
    pub route: Option<Route<'a>>,
    /// From the request arriving to its being dropped.
    pub elapsed: std::time::Duration,
}

impl<'a> Abandonment<'a> {
    /// Reports a request dropped before its response head.
    ///
    /// For a test handing an observer an abandonment directly, as
    /// [`Exchange::new`] is for a response; it stays as stable as that one.
    #[must_use]
    pub fn new(
        method: &'a crate::http::Method,
        route: Option<Route<'a>>,
        elapsed: std::time::Duration,
    ) -> Self {
        Self {
            method,
            route,
            elapsed,
        }
    }
}

/// A response body read to its end, as [`Observer::on_complete`] reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Completion {
    /// From the request arriving to the body's last frame being read.
    pub elapsed: std::time::Duration,
    /// The octets the body's data frames carried, as sent: after any content
    /// coding, and without the transfer framing or trailers around them.
    pub body_bytes: u64,
}

impl Completion {
    /// Reports a response body read to its end.
    ///
    /// For a test handing an observer a completion directly, as
    /// [`Exchange::new`] is for a response; it stays as stable as that one.
    #[must_use]
    pub fn new(elapsed: std::time::Duration, body_bytes: u64) -> Self {
        Self {
            elapsed,
            body_bytes,
        }
    }
}

#[cfg(test)]
mod tests;

/// Named as a test file, since it holds nothing but test fixtures.
#[cfg(test)]
#[path = "interrupted_tests.rs"]
pub(crate) mod testing;
