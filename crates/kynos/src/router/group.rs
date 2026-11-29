//! A set of operations sharing a prefix, tags, and interceptors.

use std::{marker::PhantomData, sync::Arc};

use kynos_openapi::{Method, Violation};

use crate::{
    middleware::{
        Interceptor,
        catch_panic::{Catch, PanicPolicy, Propagate},
        erased::ErasedInterceptor,
        stack::{self, CompatibleStack, CompatibleWith, Cons, InterceptorList, When},
    },
    response::ShortCircuit,
    router::error::RouterError,
    router::{
        ShortCircuitCheck,
        endpoint::{DynEndpoint, set::IntoEndpoints},
        install,
        operation::{DeclaredTag, Tag},
    },
    schema::registry::Registry,
};

/// A set of operations sharing a path prefix, tags, and interceptors.
///
/// This is the recommended unit of API structure: one group per resource. The
/// prefix becomes part of each path, every tag the group names is applied to
/// each operation, and
/// each interceptor's contribution is merged into each operation's description
/// — so attaching authentication to a group documents it on every operation
/// underneath.
///
/// The type names what the group itself applies — its context, its panic
/// policy and its own interceptors — and nothing its operations hold, so
/// changing one operation's limit inside `routes!` leaves the signature of a
/// function returning the group alone:
///
/// ```no_run
/// use kynos::{middleware::limits::body_size::BodySize, router::group::Group};
///
/// #[kynos::post("/imports")]
/// async fn create_import() {}
///
/// fn imports() -> Group<()> {
///     Group::new("/").mount(kynos::routes![
///         create_import.intercept(BodySize::new(96 << 20))
///     ])
/// }
/// # let _ = imports();
/// ```
///
/// What an operation holds is still checked against every interceptor
/// covering it: against the group's own when it is [mounted](Group::mount), at
/// compile time, and against everything else — a later
/// [`intercept`](Group::intercept), and the routers it ends up under — when
/// the router is built, as
/// [`RouterError::InterceptorsCollide`].
///
/// # A guard is taken by all or declared absent
///
/// A guard is each handler's argument rather than the group's, so the
/// operations of a group may differ in what they require. Where some take a
/// guard, building the router refuses each one that takes none with
/// [`RouterError::UnguardedOperation`], unless it is declared public with
/// `#[kynos::public]` or
/// [`EndpointBuilder::public`](crate::router::endpoint::builder::EndpointBuilder::public):
/// a handler that forgot its guard argument compiles, and is served to
/// anyone. A group in which no operation takes a guard is not checked.
pub struct Group<C, P = Propagate, I = ()> {
    // `pub(super)`: the router mounting a group destructures it.
    pub(super) prefix: String,
    pub(super) endpoints: Vec<Arc<dyn DynEndpoint<C>>>,
    /// Each interceptor beside the methods of the operations it covers,
    /// outermost first; resolved per operation by [`covering`].
    pub(super) interceptors: Vec<(Methods, Arc<dyn ErasedInterceptor<C>>)>,
    pub(super) short_circuit_checks: Vec<ShortCircuitCheck>,
    /// Where in `interceptors` each covered operation's guard runs, once
    /// [`guard_first`](Group::guard_first) asked: the number of them outside
    /// it.
    pub(super) guard_first: Option<usize>,
    pub(super) tags: Vec<DeclaredTag>,
    /// Kept beside `tags`, as on `Router`, so a tag covering nothing is still
    /// documented.
    pub(super) tag_metadata: Vec<kynos_openapi::Tag>,
    /// Problems found while the group was assembled, which the fluent methods
    /// cannot return.
    pub(super) violations: Vec<Violation<RouterError>>,
    /// Layers of undeclared effect covering this group's operations, outermost
    /// first. `pub(crate)` because `unchecked` mounts them.
    #[cfg(feature = "unchecked")]
    pub(crate) unchecked_layers: Vec<Arc<dyn crate::unchecked::ErasedLayer>>,

    // As on `Router`, `I` is this group's interceptor list. What its endpoints
    // hold is not in the type: see docs/middleware.md, "Two lists, not one".
    #[allow(clippy::type_complexity)]
    pub(super) _private: PhantomData<fn() -> (C, P, I)>,
}

impl<C, P, I> std::fmt::Debug for Group<C, P, I> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Group")
            .field("prefix", &self.prefix)
            .field("operations", &self.endpoints.len())
            .field("interceptors", &self.interceptors.len())
            .finish_non_exhaustive()
    }
}

impl<C> Group<C, Propagate, ()> {
    /// Creates a group mounted at `prefix`.
    #[must_use]
    pub fn new(prefix: &str) -> Self {
        // A malformed prefix is recorded as a violation rather than returned.
        let mut violations = Vec::new();
        let prefix = install::parse_or_record(prefix, &mut violations)
            .map(|template| template.as_str().to_owned())
            .unwrap_or_default();

        Self {
            prefix,
            endpoints: Vec::new(),
            interceptors: Vec::new(),
            short_circuit_checks: Vec::new(),
            guard_first: None,
            tags: Vec::new(),
            tag_metadata: Vec::new(),
            violations,
            #[cfg(feature = "unchecked")]
            unchecked_layers: Vec::new(),
            _private: PhantomData,
        }
    }
}

impl<C, P, I> Group<C, P, I> {
    /// Carries every field across a change of type parameter.
    fn retype<Q, J>(self) -> Group<C, Q, J> {
        Group {
            prefix: self.prefix,
            endpoints: self.endpoints,
            interceptors: self.interceptors,
            short_circuit_checks: self.short_circuit_checks,
            guard_first: self.guard_first,
            tags: self.tags,
            tag_metadata: self.tag_metadata,
            violations: self.violations,
            #[cfg(feature = "unchecked")]
            unchecked_layers: self.unchecked_layers,
            _private: PhantomData,
        }
    }
}

impl<C, P: PanicPolicy, I> Group<C, P, I> {
    /// Converts panics from covered operations into documented 500 responses.
    ///
    /// The policy is carried in the group's type and resolved when the group is
    /// added to a router by [`Router::group`](crate::router::Router::group).
    /// No recovery branch is installed when this method
    /// is not called.
    ///
    /// # Compile-time requirement
    ///
    /// The final binary must use `panic = "unwind"`. Selecting this policy in
    /// a `panic = "abort"` build is a compile-time error.
    ///
    /// ```no_run
    /// let users = kynos::router::group::Group::<()>::new("/users").catch_panics();
    /// # let _ = users;
    /// ```
    #[must_use]
    pub fn catch_panics(self) -> Group<C, Catch, I> {
        const { install::require_unwind() }
        self.retype()
    }

    /// Tags every operation in this group.
    #[must_use]
    pub fn tag<T: Tag>(mut self) -> Self {
        self.tags.push(DeclaredTag::of::<T>());
        self.tag_metadata.push(T::metadata());
        self
    }

    /// Applies an interceptor to every operation in this group.
    ///
    /// The first call is the outermost of the group's own, and every one of
    /// them sits inside whatever the enclosing router applied; see
    /// [the module's ordering rule](crate::middleware#the-order-a-chain-runs-in).
    ///
    /// Checked against the group's own interceptors at compile time. It covers
    /// the operations already mounted here too, and what they hold is checked
    /// against it when the router is built, since the group's type does not
    /// carry it.
    #[must_use]
    pub fn intercept<N: Interceptor<C>>(self, interceptor: N) -> Group<C, P, Cons<N, I>>
    where
        C: Sync + 'static,
        I: CompatibleWith<N, C>,
    {
        let () = <I as CompatibleWith<N, C>>::CHECK;

        self.scoped(Methods::EVERY, interceptor)
    }

    /// Applies an interceptor to the operations in this group whose method is
    /// in the set `M` names, and to no other.
    ///
    /// Which operations it covers is settled when the group is mounted, from
    /// each operation's declared method, so a request pays no method check.
    /// An operation it does not cover neither runs it nor declares it: its
    /// `Short` statuses, the headers it `Reads` and the headers it `Adds` stay
    /// off that operation's description. A `HEAD` the group does not declare
    /// is answered by the `GET` operation, so it is covered exactly when `GET`
    /// is.
    ///
    /// Otherwise it is [`intercept`](Group::intercept): the same place in the
    /// chain, and the same compile-time check, made only against the
    /// interceptors whose methods overlap `M`'s. The set is part of the type,
    /// as [`When`] shows, so that check can read it.
    ///
    /// A body limit scoped to writes leaves the `413` off every `GET` and
    /// `HEAD` in the group:
    ///
    /// ```no_run
    /// use kynos::{
    ///     middleware::limits::body_size::BodySize,
    ///     router::group::{Group, UnsafeMethods},
    /// };
    ///
    /// let users = Group::<()>::new("/users").intercept_when(UnsafeMethods, BodySize::new(1 << 20));
    /// # let _ = users;
    /// ```
    ///
    /// Two that would collide compose where their methods are disjoint, since
    /// no operation runs both:
    ///
    /// ```no_run
    /// use kynos::{
    ///     middleware::request_id::RequestId,
    ///     router::group::{Group, SafeMethods, UnsafeMethods},
    /// };
    ///
    /// let _ = Group::<()>::new("/a")
    ///     .intercept_when(SafeMethods, RequestId::new())
    ///     .intercept_when(UnsafeMethods, RequestId::new());
    /// ```
    ///
    /// and fail to compile where some method is in both:
    ///
    /// ```compile_fail,E0080
    /// use kynos::{
    ///     middleware::request_id::RequestId,
    ///     router::group::{Group, SafeMethods},
    /// };
    ///
    /// let _ = Group::<()>::new("/a")
    ///     .intercept_when(SafeMethods, RequestId::new())
    ///     .intercept_when(SafeMethods, RequestId::new());
    /// ```
    #[must_use]
    // `methods` names `M` at the call site, as a value reads; it holds nothing.
    #[allow(clippy::needless_pass_by_value)]
    pub fn intercept_when<M: MethodSet, N: Interceptor<C>>(
        self,
        methods: M,
        interceptor: N,
    ) -> Group<C, P, Cons<When<M, N>, I>>
    where
        C: Sync + 'static,
        I: CompatibleWith<When<M, N>, C>,
    {
        let () = <I as CompatibleWith<When<M, N>, C>>::CHECK;

        let _ = methods;
        self.scoped(M::METHODS, interceptor)
    }

    /// Pushes `interceptor`, covering the operations whose method is in
    /// `methods`, under whichever stack type the caller checked.
    fn scoped<N: Interceptor<C>, J>(self, methods: Methods, interceptor: N) -> Group<C, P, J>
    where
        C: Sync + 'static,
    {
        const { stack::unscoped::<C, N>() };

        let mut group: Group<C, P, J> = self.retype();
        // `N` itself rather than a wrapper, so the router still recognises a
        // `Cors` by identity.
        group.interceptors.push((methods, Arc::new(interceptor)));
        group
            .short_circuit_checks
            .push(short_circuit_mismatch::<N::Short>);
        group
    }

    /// Applies each interceptor in `chain` to every operation in this group,
    /// first element outermost.
    ///
    /// Exactly [`intercept`](Group::intercept) once per element, in order, and
    /// checked as those calls are: each element against the group's stack and
    /// the elements before it, and the endpoints already mounted against each
    /// element when the router is built. What it adds is
    /// that a chain is one value, so a function can hand it out, and that the
    /// group it returns is named with [`stack!`](crate::stack!) in the same
    /// order the tuple is written.
    ///
    /// ```no_run
    /// use kynos::{
    ///     middleware::{catch_panic::Propagate, limits::body_size::BodySize, request_id::RequestId},
    ///     router::group::Group,
    /// };
    ///
    /// fn uploads() -> Group<(), Propagate, kynos::stack![RequestId, BodySize]> {
    ///     Group::new("/uploads").intercept_all((RequestId::new(), BodySize::new(1 << 20)))
    /// }
    /// # let _ = uploads();
    /// ```
    ///
    /// Two elements that collide fail to compile, as two `intercept` calls do:
    ///
    /// ```compile_fail,E0080
    /// use kynos::{middleware::request_id::RequestId, router::group::Group};
    ///
    /// let _ = Group::<()>::new("/a").intercept_all((RequestId::new(), RequestId::new()));
    /// ```
    #[must_use]
    pub fn intercept_all<L: InterceptorList<C, I>>(self, chain: L) -> Group<C, P, L::Stack> {
        crate::middleware::stack::sealed::Apply::apply(chain, self)
    }

    /// Runs each covered operation's guard at this point of the group's chain,
    /// from the request head: inside the interceptors applied before this
    /// call, and outside those applied after it.
    ///
    /// So an anonymous caller is refused before a byte of its body is read:
    /// called before a [`BodySize`](crate::middleware::limits::body_size::BodySize),
    /// the guard's 401 is answered without buffering what that limit allows.
    /// The handler's guard argument then receives the credential already
    /// checked, so nothing is checked twice.
    ///
    /// Only *when* the guard runs moves. It is declared by the handler's
    /// argument exactly as before, so the description is unchanged, and an
    /// operation taking no guard is left as it was. One exception: under the
    /// endpoint's own `catch_panics`, a panic in the guard is answered here,
    /// outside every interceptor applied after this call, so a header one of
    /// them places on the operation's 500 is declared without `required`. A CORS preflight runs no
    /// interceptor and so no guard; a `Cors` meant to cover the guard's
    /// refusal is applied before this call.
    ///
    /// A guard runs once. Where an enclosing scope also called this —
    /// [`Router::guard_first`](crate::router::Router::guard_first), or a
    /// router this group's is nested in — the outermost point wins; a second
    /// call here keeps the first.
    ///
    /// ```no_run
    /// use kynos::{middleware::limits::body_size::BodySize, router::group::Group};
    ///
    /// let uploads = Group::<()>::new("/uploads")
    ///     .guard_first()
    ///     .intercept(BodySize::new(96 << 20));
    /// # let _ = uploads;
    /// ```
    #[must_use]
    pub fn guard_first(mut self) -> Self {
        self.guard_first.get_or_insert(self.interceptors.len());
        self
    }

    /// Mounts operations into this group.
    ///
    /// What the endpoints hold is checked against the group's own interceptors
    /// at compile time, and then left out of the group's type, which this
    /// returns unchanged: an operation's own limit is that operation's
    /// business, not a signature's. A later [`intercept`], and every scope the
    /// group is mounted under, is compared against it when the router is
    /// built instead. It is *not* checked against an earlier `mount`, since no
    /// request reaches two operations.
    ///
    /// # Panics
    ///
    /// Panics when `endpoints` contains, directly or inside a tuple, array or
    /// `Vec`, an `assets` feature `AssetSet` holding an asset whose path is not
    /// a legal path template, which only a hand-built `Asset` can carry.
    ///
    /// [`intercept`]: Group::intercept
    #[must_use]
    pub fn mount<E: IntoEndpoints<C>>(mut self, endpoints: E) -> Self
    where
        E::Stacks: CompatibleStack<I, C>,
    {
        let () = <E::Stacks as CompatibleStack<I, C>>::CHECK;

        let mut sink = crate::router::endpoint::set::Endpoints::new();
        endpoints.into_endpoints(&mut sink);
        self.endpoints.extend(sink.into_inner());
        self
    }
}

/// A set of HTTP methods: what a [`MethodSet`] names, and so which operations
/// an interceptor mounted with [`Group::intercept_when`] covers.
///
/// ```
/// use kynos::{
///     openapi::Method,
///     router::group::{MethodSet, Methods, SafeMethods},
/// };
///
/// let writes = Methods::only(&[Method::Post, Method::Put]);
/// assert!(writes.contains(Method::Put));
/// assert!(!writes.contains(Method::Get));
/// assert!(SafeMethods::METHODS.contains(Method::Head));
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Methods {
    /// Bit `method as u16` for each method in the set.
    bits: u16,
}

impl Methods {
    /// What [`SafeMethods`] names.
    pub(crate) const SAFE: Self = {
        let safe = Self::only(&[Method::Get, Method::Head, Method::Options, Method::Trace]);
        #[cfg(feature = "openapi32")]
        let safe = Self {
            bits: safe.bits | Self::bit(Method::Query),
        };
        safe
    };

    /// What [`UnsafeMethods`] names.
    pub(crate) const UNSAFE: Self =
        Self::only(&[Method::Put, Method::Post, Method::Delete, Method::Patch]);

    /// Every method: what [`Group::intercept`] covers, and what every
    /// interceptor but a [`When`] declares it covers.
    pub(crate) const EVERY: Self = Self { bits: u16::MAX };

    /// Exactly the methods in `methods`; none, where it is empty.
    #[must_use]
    pub const fn only(methods: &[Method]) -> Self {
        let mut bits = 0;
        let mut at = 0;
        while at < methods.len() {
            bits |= Self::bit(methods[at]);
            at += 1;
        }

        Self { bits }
    }

    /// Whether `method` is in this set.
    #[must_use]
    pub const fn contains(self, method: Method) -> bool {
        self.bits & Self::bit(method) != 0
    }

    /// Whether some method is in both sets.
    #[must_use]
    pub(crate) const fn overlaps(self, other: Self) -> bool {
        self.bits & other.bits != 0
    }

    /// Whether this is [`EVERY`](Methods::EVERY).
    #[must_use]
    pub(crate) const fn is_every(self) -> bool {
        self.bits == Self::EVERY.bits
    }

    const fn bit(method: Method) -> u16 {
        1 << method as u16
    }
}

/// A type naming a set of methods, which [`Group::intercept_when`] carries in
/// the group's type.
///
/// The set is a type rather than a [`Methods`] value so that the compile-time
/// collision check can read it: two interceptors scoped to sets sharing no
/// method cover no operation in common, and are not compared. Kynos names the
/// two sets RFC 9110 defines, [`SafeMethods`] and [`UnsafeMethods`]; any other
/// is a type of the application's own.
///
/// ```no_run
/// use kynos::{
///     middleware::limits::body_size::BodySize,
///     openapi::Method,
///     router::group::{Group, MethodSet, Methods},
/// };
///
/// /// The methods that create or replace a resource.
/// struct Writes;
///
/// impl MethodSet for Writes {
///     const METHODS: Methods = Methods::only(&[Method::Post, Method::Put]);
/// }
///
/// let users = Group::<()>::new("/users").intercept_when(Writes, BodySize::new(1 << 20));
/// # let _ = users;
/// ```
pub trait MethodSet: 'static {
    /// The methods this type names.
    const METHODS: Methods;
}

/// The methods RFC 9110 section 9.2.1 defines as safe — `GET`, `HEAD`,
/// `OPTIONS` and `TRACE` — and, under `openapi32`, `QUERY`, which RFC 10008
/// defines as safe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SafeMethods;

impl MethodSet for SafeMethods {
    const METHODS: Methods = Methods::SAFE;
}

/// Every method an operation can be declared with that is not one of
/// [`SafeMethods`]: `PUT`, `POST`, `DELETE` and `PATCH`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct UnsafeMethods;

impl MethodSet for UnsafeMethods {
    const METHODS: Methods = Methods::UNSAFE;
}

impl std::fmt::Debug for Methods {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_set()
            .entries(
                Method::all()
                    .iter()
                    .filter(|method| self.contains(**method))
                    .map(|method| method.as_wire_str()),
            )
            .finish()
    }
}

/// What of a group's `interceptors` covers an operation declared with
/// `method`, outermost first, and where among those its guard runs: the
/// number of them outside the group's `guard_first` point.
#[must_use]
pub(super) fn covering<T: Clone>(
    interceptors: &[(Methods, T)],
    guard_first: Option<usize>,
    method: Method,
) -> (Vec<T>, Option<usize>) {
    let covers = |(methods, _): &&(Methods, T)| methods.contains(method);

    let covering = interceptors
        .iter()
        .filter(covers)
        .map(|(_, interceptor)| interceptor.clone())
        .collect();
    let guard_at = guard_first.map(|at| interceptors[..at].iter().filter(covers).count());

    (covering, guard_at)
}

/// What of a group's `interceptors` does not cover an operation declared with
/// `method`: the ones [`covering`] leaves out, which never run on it but which
/// the collision rule still compares against what it holds, as
/// [`CompatibleWith`] compares them while their types are in one list.
#[must_use]
pub(super) fn scoped_away<T: Clone>(interceptors: &[(Methods, T)], method: Method) -> Vec<T> {
    interceptors
        .iter()
        .filter(|(methods, _)| !methods.contains(method))
        .map(|(_, interceptor)| interceptor.clone())
        .collect()
}

/// The refusal of `mounted` where its group holds a guarded operation and it
/// neither takes a guard nor is declared public, located at the operation.
#[must_use]
pub(super) fn unguarded<C: 'static>(mounted: &super::Mounted<C>) -> Option<Violation<RouterError>> {
    let endpoint = &mounted.endpoint;
    if !mounted.group_guarded || endpoint.guarded() || endpoint.public() {
        return None;
    }

    let method = endpoint.method();
    let path = mounted.path.as_str();
    Some(install::error_at(
        format!(
            "{}/{}",
            install::path_location(path),
            method.as_wire_str().to_lowercase()
        ),
        RouterError::UnguardedOperation {
            method,
            path: path.to_owned(),
        },
    ))
}

/// The statuses a [`kynos_openapi::Responses`] value declares as exact codes.
///
/// Wildcard patterns and `default` are skipped: they name no one status.
#[must_use]
fn described_statuses(responses: &kynos_openapi::Responses) -> Vec<u16> {
    responses
        .responses
        .keys()
        .filter_map(|key| key.parse::<u16>().ok())
        .collect()
}

/// Checks that a [`ShortCircuit`]'s const and its responses agree.
///
/// Returns the violation when they do not. Called while a router or a group
/// is built, where a [`Registry`] exists, for each interceptor either takes.
#[must_use]
pub(crate) fn short_circuit_mismatch<S: ShortCircuit>(
    registry: &mut Registry,
) -> Option<RouterError> {
    mismatch_between(
        std::any::type_name::<S>(),
        S::STATUSES,
        &S::responses(registry),
    )
}

/// The comparison itself, without the type parameter, for testing.
fn mismatch_between(
    name: &str,
    statuses: &[u16],
    responses: &kynos_openapi::Responses,
) -> Option<RouterError> {
    let normalize = |mut codes: Vec<u16>| {
        codes.sort_unstable();
        codes.dedup();
        codes
    };

    let declared = normalize(statuses.to_vec());
    let described = normalize(described_statuses(responses));

    if declared == described {
        return None;
    }

    Some(RouterError::ShortCircuitMismatch {
        name: name.to_owned(),
        declared,
        described,
    })
}

#[cfg(test)]
mod tests;
