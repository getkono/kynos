//! Routing, grouping, and the path from code to description.
//!
//! [`Router`] is the root and lives here. [`endpoint`] holds one declared
//! operation and the builder a route attribute expands into, [`group`] a set of
//! operations sharing a prefix, [`operation`] the description being assembled,
//! [`policy`] the application-wide fallbacks, [`sealed`] a finished router a
//! function can name, [`service`] the built result, [`error`] what a router
//! reports wrong with itself, and, behind features of
//! the same names, `assets` the files a router serves and `docs` the API
//! reference page it publishes.

mod admitted;
mod build;
mod collisions;
mod describe;
mod head;
mod hoist;
mod install;
mod map;
mod referred;

use error::RouterError;
use install::{catches, error_at, path_location, unroutable};

#[cfg(feature = "assets")]
pub mod assets;
#[cfg(feature = "docs")]
pub mod docs;
pub mod endpoint;
pub mod error;
pub mod group;
pub mod operation;
pub mod policy;
pub mod sealed;
pub mod service;

// The runtime match table and what one request does to it; nothing in it is
// user-nameable.
pub(crate) mod dispatch;

use std::{collections::HashMap, marker::PhantomData, sync::Arc};

use kynos_openapi::{
    Document, ExternalDocumentation, Info, Paths, Severity, SpecError, SpecVersion, Violation,
    model::paths::item::PathItem,
};

use crate::{
    error::{Error, Result},
    middleware::{
        Interceptor, Observer,
        catch_panic::{Catch, PanicPolicy, Propagate},
        erased::ErasedInterceptor,
        stack::{self, CompatibleStack, CompatibleWith, Cons, Flatten},
    },
    router::{
        dispatch::{Dispatch, EndpointTerminal, PathEntry},
        endpoint::{DynEndpoint, set::IntoEndpoints},
        group::Group,
        group::short_circuit_mismatch,
        operation::{DeclaredTag, OperationCx, Tag},
        policy::{FallbackPolicy, TrailingSlashPolicy},
        service::Service,
    },
    schema::registry::Registry,
    security::SecurityScheme,
};

/// An application's edit to the assembled description.
pub(crate) type DocumentEdit = Box<dyn Fn(&mut Document) + Send + Sync>;

/// A `ShortCircuit`'s two halves, compared once the registry exists.
pub(crate) type ShortCircuitCheck = fn(&mut Registry) -> Option<RouterError>;

/// One endpoint, plus what the scopes it passed through contributed to it.
pub(crate) struct Mounted<C> {
    endpoint: Arc<dyn DynEndpoint<C>>,
    /// The `paths` key, with every enclosing prefix already applied.
    path: kynos_openapi::PathTemplate,
    /// Group- and nested-router interceptors, outermost first. The router's own
    /// are held separately, because `intercept` may be called after `mount`.
    interceptors: Vec<Arc<dyn ErasedInterceptor<C>>>,
    /// Group interceptors `intercept_when` scoped to methods this operation is
    /// not declared with: never run on it, but compared against what it holds,
    /// as the compile-time check compares them.
    scoped_away: Vec<Arc<dyn ErasedInterceptor<C>>>,
    /// Where in `interceptors` the endpoint's guard runs, where an enclosing
    /// scope asked for `guard_first`: the number of them outside it.
    guard_at: Option<usize>,
    tags: Vec<DeclaredTag>,
    catch_panics: bool,
    /// Whether the group this was mounted in holds an operation taking a
    /// guard, which holds this one to taking one too or being declared
    /// public.
    group_guarded: bool,
    /// Undescribed layers an enclosing scope wrapped this operation in,
    /// outermost first. `pub(crate)` because `unchecked` reads it back.
    #[cfg(feature = "unchecked")]
    pub(crate) unchecked_layers: Vec<Arc<dyn crate::unchecked::ErasedLayer>>,
    /// Which half of a reference this is, when it is one. Kept per entry so a
    /// violation that drops the entry drops its half with it.
    #[cfg(feature = "docs")]
    pub(crate) docs: Option<docs::state::Role>,
}

impl<C: 'static> Mounted<C> {
    /// What of `router`'s interceptors and the enclosing scopes' covers this
    /// operation, outermost first, as [`covered`] keeps them: what `describe`
    /// declares and `build` runs. `guard`, the endpoint's guard as an
    /// interceptor, stands where `router_guard` or an enclosing scope's
    /// `guard_first` runs it, if either does.
    fn covered_by(
        &self,
        router: &[Arc<dyn ErasedInterceptor<C>>],
        router_guard: Option<usize>,
        guard: Option<Arc<dyn ErasedInterceptor<C>>>,
    ) -> Vec<Arc<dyn ErasedInterceptor<C>>> {
        let mut chain = router.to_vec();
        chain.extend(self.interceptors.iter().cloned());

        // The guard's point counts every interceptor, so it is placed first.
        if let (Some(at), Some(guard)) = (
            guard_point(router_guard, router.len(), self.guard_at),
            guard,
        ) {
            chain.insert(at, guard);
        }

        covered(chain, self.endpoint.reads_body())
    }

    /// Describes the endpoint itself on `operation`, first recording whether
    /// an interceptor of `router`'s or the enclosing scopes' that covers it
    /// sets the limit its body extractor reads under, since each argument's
    /// description reads that.
    fn describe_endpoint(
        &self,
        router: &[Arc<dyn ErasedInterceptor<C>>],
        router_guard: Option<usize>,
        operation: &mut OperationCx<'_>,
    ) {
        let guard = Arc::clone(&self.endpoint).guard_ahead();
        if self
            .covered_by(router, router_guard, guard)
            .iter()
            .any(|interceptor| interceptor.sets_body_limit())
        {
            operation.replace_body_limit();
        }
        self.endpoint.describe(operation);
    }

    /// Describes on `operation` every interceptor [`covered_by`] runs,
    /// outermost first, marking where the endpoint's guard runs among them,
    /// since a panic the endpoint's recovery catches there is answered at that
    /// point.
    ///
    /// [`covered_by`]: Self::covered_by
    fn describe_covered(
        &self,
        router: &[Arc<dyn ErasedInterceptor<C>>],
        router_guard: Option<usize>,
        operation: &mut OperationCx<'_>,
    ) {
        let guard = Arc::clone(&self.endpoint).guard_ahead();
        for interceptor in self.covered_by(router, router_guard, guard.clone()) {
            if guard
                .as_ref()
                .is_some_and(|guard| Arc::ptr_eq(guard, &interceptor))
            {
                operation.recover_guard_here();
            } else {
                interceptor.describe(operation);
            }
        }
    }
}

/// The interceptors of `chain`, outermost first, that cover an operation whose
/// handler reads its body where `handler_reads`.
///
/// Walked from the handler outwards, since whether an interceptor's
/// [`Covers`](crate::middleware::Covers) reaches the operation depends on
/// whether anything it keeps beneath it reads the body: the handler, or an
/// interceptor it runs over whose
/// [`READS_BODY`](crate::middleware::Interceptor::READS_BODY) says it may.
fn covered<C: 'static, T: AsRef<dyn ErasedInterceptor<C>>>(
    chain: Vec<T>,
    handler_reads: bool,
) -> Vec<T> {
    let mut read = handler_reads;
    let mut kept = Vec::with_capacity(chain.len());
    for interceptor in chain.into_iter().rev() {
        let erased = interceptor.as_ref();
        if erased.covers().reaches(read) {
            read |= erased.reads_body();
            kept.push(interceptor);
        }
    }
    kept.reverse();
    kept
}

/// The root of an API.
///
/// `C` is the application context type: the application's own struct, which
/// every handler resolves its state from. It is a type rather than a
/// container — nothing is registered into it and nothing is looked up — so a
/// handler asking for something the context does not provide is a compile
/// error rather than a runtime panic.
///
/// # Responses operations share
///
/// A response two or more operations declare under the same status key, alike
/// up to the key order of a nested free-form object such as an example, is
/// written once under
/// `components/responses`, as the first of them declares it, and named by a
/// bare `$ref` from each, so a description grows with the shapes an API
/// answers with rather than with its operations, and a generator sees one
/// named response rather than many anonymous copies. A response declared once
/// stays inline, and one already given by `$ref` is left as written.
///
/// The name says what the response carries: the problem type it alone
/// publishes other than `about:blank`, then the schema component its first
/// media type names, then the key, as in `OutOfStockProblemStatus409`,
/// `ProblemStatus500`, `ReadingStatus200`, `Status204` or `Default`, so
/// adding an operation or a response renames nothing already shared unless
/// it derives the very same name. Where two different responses would take
/// one name, each appends a fingerprint of its content instead,
/// `ProblemStatus500_1f0c9a2e`, so a new response deriving a name already
/// shared renames that one too. The fingerprint hashes the content with every
/// object's keys sorted, and the response's own media types, headers and links
/// in declared order, so it is never a position, and no name depends on the
/// order operations were mounted in or on a `serde_json` feature. A response
/// differing anywhere — a description, a header, a link, the order it offers
/// its media types in, which decides the one negotiation sends by default —
/// is a different response, so sharing changes nothing an operation says but
/// the key order of a nested free-form object, which neither OpenAPI version
/// gives a meaning.
///
/// It happens after every [`map_openapi`](Router::map_openapi) edit, so an
/// edit reads every response inline, and after the description is
/// validated, so a violation inside a shared response is reported at each
/// operation declaring it. A response component an edit declares is never
/// overwritten: a minted name passes over its name, and over any name a
/// response `$ref` already gives, and a response alike to it up to that order
/// refers to it instead of minting another.
///
/// # Returning one from a function
///
/// `P`, `I` and `S` change with every `catch_panics`, `intercept`, `group`,
/// `nest` and `merge`, so a function returning a finished router returns it
/// [`seal`](Router::seal)ed, as a [`Sealed`](sealed::Sealed) whose type names
/// only the context:
///
/// ```no_run
/// use kynos::{Router, middleware::limits::body_size::BodySize, router::sealed::Sealed};
///
/// fn api(body_limit: &u64) -> Sealed<()> {
///     Router::<()>::new().catch_panics().intercept(BodySize::new(*body_limit)).seal()
/// }
///
/// # fn main() -> kynos::Result<()> {
/// let router = api(&(64 * 1024));
/// let document = router.openapi()?;
/// let service = router.build(())?;
/// # let _ = (document, service);
/// # Ok(())
/// # }
/// ```
///
/// Writing `-> Router<(), impl PanicPolicy, impl Sized, impl Sized>` instead
/// compiles, but under edition 2024 each `impl Sized` captures the lifetime of
/// every reference argument, so the router returned borrows `body_limit` and a
/// call on a temporary fails with E0716. `impl Sized + use<>` opts out; a
/// `Sealed` has nothing to capture.
///
/// ```compile_fail,E0716
/// use kynos::{Router, middleware::{catch_panic::PanicPolicy, limits::body_size::BodySize}};
///
/// fn api(body_limit: &u64) -> Router<(), impl PanicPolicy, impl Sized, impl Sized> {
///     Router::<()>::new().catch_panics().intercept(BodySize::new(*body_limit))
/// }
///
/// let router = api(&u64::from(std::process::id()));
/// let _ = router.openapi();
/// ```
///
/// Return a router that is still being composed with all four parameters
/// named; [`stack!`](crate::stack!) writes `I` in the order its interceptors
/// were mounted. Neither a `Sealed` nor a router whose `I` or `S` is opaque can
/// be checked against another interceptor, so neither `intercept` on one nor
/// `nest` or `merge` of it into another compiles.
///
/// ```compile_fail
/// use kynos::{Router, middleware::{catch_panic::PanicPolicy, limits::body_size::BodySize}};
///
/// fn api() -> Router<(), impl PanicPolicy, impl Sized, impl Sized> {
///     Router::<()>::new().catch_panics()
/// }
///
/// let router = api().intercept(BodySize::new(64 * 1024));
/// ```
pub struct Router<C, P = Propagate, I = (), S = ()> {
    pub(crate) mounted: Vec<Mounted<C>>,
    pub(crate) interceptors: Vec<Arc<dyn ErasedInterceptor<C>>>,
    /// Where in `interceptors` each operation's guard runs, once
    /// [`guard_first`](Router::guard_first) asked: the number of them outside
    /// it.
    pub(crate) guard_first: Option<usize>,
    pub(crate) short_circuit_checks: Vec<ShortCircuitCheck>,
    pub(crate) observers: Vec<Arc<dyn Observer<C>>>,
    pub(crate) info: Option<Info>,
    pub(crate) external_docs: Option<ExternalDocumentation>,
    pub(crate) servers: Vec<kynos_openapi::Server>,
    pub(crate) tags: Vec<DeclaredTag>,
    /// Tag metadata declared at this router's own scope; separate from `tags`
    /// because a router that mounts nothing still documents its tags.
    pub(crate) tag_metadata: Vec<kynos_openapi::Tag>,
    pub(crate) security_schemes: Vec<(&'static str, kynos_openapi::SecurityScheme)>,
    /// Each [`NamedInstantiation`](crate::schema::NamedInstantiation) declared,
    /// as the registration it makes before anything is described.
    pub(crate) instantiation_names: Vec<fn(&mut crate::schema::registry::Registry)>,
    /// Problems found while mounting, which the fluent methods cannot return.
    pub(crate) violations: Vec<Violation<RouterError>>,
    /// The four application-wide policies, `None` until set, so a router
    /// absorbing this one can tell a setting from a default.
    pub(crate) not_found: Option<FallbackPolicy>,
    pub(crate) method_not_allowed: Option<FallbackPolicy>,
    pub(crate) trailing_slashes: Option<TrailingSlashPolicy>,
    pub(crate) trusted_proxies: Option<crate::http::forwarded::TrustedProxies>,
    /// What [`operation_id_case`](Router::operation_id_case) set.
    pub(crate) operation_id_case: Option<operation::OperationIdCase>,
    /// What [`problems`](Router::problems) installed.
    pub(crate) problems: Option<crate::error::members::Hook>,
    /// What [`declare_body_stall`](Router::declare_body_stall) set; declared
    /// until it is.
    #[cfg(feature = "server")]
    pub(crate) body_stall: Option<bool>,
    pub(crate) deny_unchecked_schemas: bool,
    /// Each [`map_openapi`](Router::map_openapi) edit, in call order.
    pub(crate) document_edits: Vec<DocumentEdit>,
    /// The waivers taken here: routes no template expresses, and layers whose
    /// effect nothing declares.
    #[cfg(feature = "unchecked")]
    pub(crate) unchecked: crate::unchecked::Unchecked<C>,

    // `fn() -> _` keeps auto traits independent of `C`. `I` and `S`: see
    // docs/middleware.md, "Two lists, not one".
    #[allow(clippy::type_complexity)]
    _private: PhantomData<fn() -> (C, P, I, S)>,
}

impl<C, P, I, S> std::fmt::Debug for Router<C, P, I, S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Router")
            .field("operations", &self.mounted.len())
            .field("interceptors", &self.interceptors.len())
            .field("observers", &self.observers.len())
            .finish_non_exhaustive()
    }
}

impl<C> Default for Router<C, Propagate, ()> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> Router<C, Propagate, ()> {
    /// Creates an empty router.
    #[must_use]
    pub fn new() -> Self {
        Self::empty()
    }
}

impl<C, P, I, S> Router<C, P, I, S> {
    /// The empty router at any parameterization.
    fn empty() -> Self {
        Self {
            mounted: Vec::new(),
            interceptors: Vec::new(),
            guard_first: None,
            short_circuit_checks: Vec::new(),
            observers: Vec::new(),
            info: None,
            external_docs: None,
            servers: Vec::new(),
            tags: Vec::new(),
            tag_metadata: Vec::new(),
            security_schemes: Vec::new(),
            instantiation_names: Vec::new(),
            violations: Vec::new(),
            not_found: None,
            method_not_allowed: None,
            trailing_slashes: None,
            trusted_proxies: None,
            operation_id_case: None,
            problems: None,
            #[cfg(feature = "server")]
            body_stall: None,
            deny_unchecked_schemas: false,
            document_edits: Vec::new(),
            #[cfg(feature = "unchecked")]
            unchecked: crate::unchecked::Unchecked::default(),
            _private: PhantomData,
        }
    }

    /// Carries every field across a change of type parameter.
    ///
    /// `catch_panics` and `intercept` change what the type says without
    /// changing what the value holds, so this is a field-by-field move rather
    /// than a new router.
    fn retype<Q, J, T>(self) -> Router<C, Q, J, T> {
        Router {
            mounted: self.mounted,
            interceptors: self.interceptors,
            guard_first: self.guard_first,
            short_circuit_checks: self.short_circuit_checks,
            observers: self.observers,
            info: self.info,
            external_docs: self.external_docs,
            servers: self.servers,
            tags: self.tags,
            tag_metadata: self.tag_metadata,
            security_schemes: self.security_schemes,
            instantiation_names: self.instantiation_names,
            violations: self.violations,
            not_found: self.not_found,
            method_not_allowed: self.method_not_allowed,
            trailing_slashes: self.trailing_slashes,
            trusted_proxies: self.trusted_proxies,
            operation_id_case: self.operation_id_case,
            problems: self.problems,
            #[cfg(feature = "server")]
            body_stall: self.body_stall,
            deny_unchecked_schemas: self.deny_unchecked_schemas,
            document_edits: self.document_edits,
            #[cfg(feature = "unchecked")]
            unchecked: self.unchecked,
            _private: PhantomData,
        }
    }

    /// `path` under `prefix`, or `None` once the violation refusing it is
    /// recorded: a prefixed template that does not parse, or one the match
    /// table cannot route.
    fn prefixed(
        &mut self,
        path: &kynos_openapi::PathTemplate,
        prefix: &str,
    ) -> Option<kynos_openapi::PathTemplate> {
        let prefixed = match path.with_prefix(prefix) {
            Ok(prefixed) => prefixed,
            Err(reason) => {
                let template = path.as_str().to_owned();
                self.violations.push(error_at(
                    path_location(&template),
                    SpecError::InvalidPathTemplate { template, reason },
                ));
                return None;
            }
        };

        if let Some(error) = unroutable(&prefixed) {
            self.violations
                .push(error_at(path_location(prefixed.as_str()), error));
            return None;
        }

        Some(prefixed)
    }

    /// Takes in a set of endpoints under `prefix`, recording what the enclosing
    /// scope contributes to each.
    fn absorb(
        &mut self,
        endpoints: Vec<Arc<dyn DynEndpoint<C>>>,
        prefix: &str,
        tags: &[DeclaredTag],
        interceptors: &[Arc<dyn ErasedInterceptor<C>>],
        guard_at: Option<usize>,
        catch_panics: bool,
    ) where
        C: 'static,
    {
        for endpoint in endpoints {
            let Some(path) = self.prefixed(endpoint.path(), prefix) else {
                continue;
            };

            self.mounted.push(Mounted {
                endpoint,
                path,
                interceptors: interceptors.to_vec(),
                scoped_away: Vec::new(),
                guard_at,
                tags: tags.to_vec(),
                catch_panics,
                group_guarded: false,
                #[cfg(feature = "unchecked")]
                unchecked_layers: Vec::new(),
                #[cfg(feature = "docs")]
                docs: None,
            });
        }
    }

    /// Takes in everything another router holds, under `prefix`.
    fn absorb_router<Q, J, T>(
        &mut self,
        other: Router<C, Q, J, T>,
        prefix: &str,
        catch_panics: bool,
    ) where
        C: 'static,
    {
        for mut mounted in other.mounted {
            let Some(path) = self.prefixed(&mounted.path, prefix) else {
                continue;
            };
            mounted.path = path;

            // The absorbed router's interceptors and tags covered only these
            // operations, so each carries them, outermost first.
            prepend(&mut mounted.interceptors, &other.interceptors);
            mounted.guard_at = guard_point(
                other.guard_first,
                other.interceptors.len(),
                mounted.guard_at,
            );
            prepend(&mut mounted.tags, &other.tags);
            #[cfg(feature = "unchecked")]
            prepend(&mut mounted.unchecked_layers, &other.unchecked.layers);

            mounted.catch_panics |= catch_panics;
            self.mounted.push(mounted);
        }

        // An observer sees whole requests rather than operations, so an
        // absorbed one widens to this router rather than being dropped.
        self.observers.extend(other.observers);
        self.short_circuit_checks.extend(other.short_circuit_checks);
        self.servers.extend(other.servers);
        self.tag_metadata.extend(other.tag_metadata);
        self.security_schemes.extend(other.security_schemes);
        // A component name is document-wide, so an absorbed router's applies
        // to every operation, as its security schemes do.
        self.instantiation_names.extend(other.instantiation_names);
        self.violations.extend(other.violations);
        // Only the root router answers what no operation does and reads
        // forwarding fields, so an absorbed router's policy would be dropped.
        for (set, policy) in [
            (other.not_found.is_some(), "not_found"),
            (other.method_not_allowed.is_some(), "method_not_allowed"),
            (other.trailing_slashes.is_some(), "trailing_slashes"),
            (other.trusted_proxies.is_some(), "trusted_proxies"),
            // Every `operationId` is one document's, which only the root names.
            (other.operation_id_case.is_some(), "operation_id_case"),
            (other.problems.is_some(), "problems"),
            // The server's timer is one per service, so its declaration is too.
            #[cfg(feature = "server")]
            (other.body_stall.is_some(), "declare_body_stall"),
            // An edit sees the whole document, which only the root assembles.
            (!other.document_edits.is_empty(), "map_openapi"),
        ] {
            if set {
                self.violations
                    .push(error_at("#", RouterError::NestedRouterPolicy { policy }));
            }
        }
        self.deny_unchecked_schemas |= other.deny_unchecked_schemas;
        #[cfg(feature = "unchecked")]
        self.unchecked
            .absorb(other.unchecked, prefix, &other.interceptors, catch_panics);
        if self.info.is_none() {
            self.info = other.info;
        }
        if self.external_docs.is_none() {
            self.external_docs = other.external_docs;
        }
    }
}

impl<C, P: PanicPolicy, I, S> Router<C, P, I, S> {
    /// Converts panics from covered operations into documented 500 responses.
    ///
    /// The policy is carried in the router's type and resolved when the service
    /// is built. No recovery branch is installed when this method is not
    /// called.
    ///
    /// # Compile-time requirement
    ///
    /// The final binary must use `panic = "unwind"`. Selecting this policy in
    /// a `panic = "abort"` build is a compile-time error.
    ///
    /// ```no_run
    /// let router = kynos::Router::<()>::new().catch_panics();
    /// # let _ = router;
    /// ```
    #[must_use]
    pub fn catch_panics(self) -> Router<C, Catch, I, S> {
        const { install::require_unwind() }
        self.retype()
    }

    /// Sets the description's `info` block.
    #[must_use]
    pub fn info(mut self, info: Info) -> Self {
        self.info = Some(info);
        self
    }

    /// Sets the description's document-level `externalDocs`.
    ///
    /// Like [`info`](Router::info), a later call replaces an earlier one, and a
    /// router that `nest`s or `merge`s another publishes its own value when it
    /// sets one, and otherwise the first absorbed router's.
    #[must_use]
    pub fn external_docs(mut self, external_docs: ExternalDocumentation) -> Self {
        self.external_docs = Some(external_docs);
        self
    }

    /// Declares a server providing this API.
    ///
    /// Never inferred from the bind address: the description states the public
    /// URL clients use, which is usually not the socket the process listens on.
    #[must_use]
    pub fn server(mut self, server: kynos_openapi::Server) -> Self {
        self.servers.push(server);
        self
    }

    /// Mounts operations at the router's root.
    ///
    /// What the endpoints carry is checked against this router's own
    /// interceptors and then remembered, so a later [`intercept`] sees it.
    /// Mounting operations that carry none leaves this type unchanged, so
    /// re-assignment and a conditional mount compile.
    ///
    /// # Panics
    ///
    /// Panics when `endpoints` contains, directly or inside a tuple, array or
    /// `Vec`, an `assets` feature `AssetSet` holding an asset whose path is not
    /// a legal path template, which only a hand-built `Asset` can carry.
    ///
    /// [`intercept`]: Router::intercept
    #[must_use]
    pub fn mount<E: IntoEndpoints<C>>(
        mut self,
        endpoints: E,
    ) -> Router<C, P, I, <E::Stacks as Flatten<S>>::Out>
    where
        C: 'static,
        E::Stacks: CompatibleStack<I, C> + Flatten<S>,
    {
        let () = <E::Stacks as CompatibleStack<I, C>>::CHECK;

        let mut sink = endpoint::set::Endpoints::new();
        endpoints.into_endpoints(&mut sink);
        self.absorb(sink.into_inner(), "", &[], &[], None, false);
        self.retype()
    }

    /// Mounts an API reference: the page a human opens, and the description it
    /// fetches -- or, from [`Docs::description_only`](docs::Docs::description_only),
    /// the description alone.
    ///
    /// Each is an ordinary described operation, so the document gains a
    /// `paths` key per route and says so. See [`router::docs`](docs) for what
    /// that costs.
    ///
    /// The description is serialized while this router is built, and a page
    /// points at the path the description actually got, so nesting moves both
    /// halves together.
    ///
    /// This returns `Self`, so both arms of a conditional agree:
    ///
    /// ```no_run
    /// use kynos::{Router, router::docs::Docs};
    ///
    /// let router = Router::<()>::new();
    /// let router = if std::env::var("DOCS").is_ok() {
    ///     router.docs(Docs::scalar())
    /// } else {
    ///     router
    /// };
    /// # let _ = router;
    /// ```
    #[cfg(feature = "docs")]
    #[must_use]
    pub fn docs<M>(mut self, mut docs: docs::Docs<M>) -> Self
    where
        C: Send + Sync + 'static,
    {
        // Unparsable `Docs` paths surface through `validate`, not a panic here.
        self.violations.extend(docs.take_violations());

        // One half at a time, so the role stays unambiguous when a violation
        // drops the entry.
        for (endpoint, role) in docs.into_halves() {
            let first = self.mounted.len();
            self.absorb(vec![endpoint], "", &[], &[], None, false);
            for mounted in &mut self.mounted[first..] {
                mounted.docs = Some(role.clone());
            }
        }

        self
    }

    /// Mounts a group.
    ///
    /// The group's own interceptors are checked against this router's at
    /// compile time, then remembered, so a later [`intercept`] is checked
    /// against them too. What the operations inside it hold is not in the
    /// group's type, and is checked against both when this router is built.
    ///
    /// Neither is checked against an earlier sibling `group`: no request
    /// reaches both, so sharing an interceptor is not a collision.
    ///
    /// Where some of the group's operations take a guard, describing the
    /// router refuses each of the others that is not declared public; see
    /// [the rule](group::Group#a-guard-is-taken-by-all-or-declared-absent).
    ///
    /// [`intercept`]: Router::intercept
    #[must_use]
    pub fn group<GP: PanicPolicy, GI>(
        mut self,
        group: Group<C, GP, GI>,
    ) -> Router<C, P, I, <GI as Flatten<S>>::Out>
    where
        C: 'static,
        GI: CompatibleStack<I, C> + Flatten<S>,
    {
        let () = <GI as CompatibleStack<I, C>>::CHECK;

        let Group {
            prefix,
            endpoints,
            interceptors,
            short_circuit_checks,
            guard_first,
            tags,
            tag_metadata,
            violations,
            #[cfg(feature = "unchecked")]
            unchecked_layers,
            _private: _,
        } = group;
        self.violations.extend(violations);
        self.tag_metadata.extend(tag_metadata);
        self.short_circuit_checks.extend(short_circuit_checks);

        let first = self.mounted.len();

        // Each operation takes only the interceptors its method is covered by,
        // which is also what keeps the others off its description.
        for endpoint in endpoints {
            let method = endpoint.method();
            let (covering, guard_at) = group::covering(&interceptors, guard_first, method);
            let absorbed = self.mounted.len();
            self.absorb(
                vec![endpoint],
                &prefix,
                &tags,
                &covering,
                guard_at,
                catches::<GP>(),
            );
            // Empty where a violation refused the endpoint's path.
            for mounted in &mut self.mounted[absorbed..] {
                mounted.scoped_away = group::scoped_away(&interceptors, method);
            }
        }

        // Read per operation by `describe`, at the path it ends up mounted at.
        let group_guarded = self.mounted[first..]
            .iter()
            .any(|mounted| mounted.endpoint.guarded());
        for mounted in &mut self.mounted[first..] {
            mounted.group_guarded = group_guarded;
        }

        // A group's layers cover only its operations, so they land per endpoint.
        #[cfg(feature = "unchecked")]
        for mounted in &mut self.mounted[first..] {
            mounted.unchecked_layers.clone_from(&unchecked_layers);
        }

        self.retype()
    }

    /// Mounts another router beneath a path prefix.
    ///
    /// Both of the nested router's stacks are checked and remembered, as for
    /// [`group`](Router::group).
    #[must_use]
    pub fn nest<NP: PanicPolicy, NI, NS>(
        mut self,
        prefix: &str,
        router: Router<C, NP, NI, NS>,
    ) -> Router<C, P, I, <NI as Flatten<<NS as Flatten<S>>::Out>>::Out>
    where
        C: 'static,
        NS: CompatibleStack<I, C> + Flatten<S>,
        NI: CompatibleStack<I, C> + Flatten<<NS as Flatten<S>>::Out>,
    {
        let () = <NI as CompatibleStack<I, C>>::CHECK;
        let () = <NS as CompatibleStack<I, C>>::CHECK;

        self.absorb_router(router, prefix, catches::<NP>());
        self.retype()
    }

    /// Merges another router at the same level.
    ///
    /// The same two checks [`nest`](Router::nest) makes, at the same level
    /// rather than beneath a prefix.
    #[must_use]
    pub fn merge<OP: PanicPolicy, OI, OS>(
        mut self,
        router: Router<C, OP, OI, OS>,
    ) -> Router<C, P, I, <OI as Flatten<<OS as Flatten<S>>::Out>>::Out>
    where
        C: 'static,
        OS: CompatibleStack<I, C> + Flatten<S>,
        OI: CompatibleStack<I, C> + Flatten<<OS as Flatten<S>>::Out>,
    {
        let () = <OI as CompatibleStack<I, C>>::CHECK;
        let () = <OS as CompatibleStack<I, C>>::CHECK;

        self.absorb_router(router, "", catches::<OP>());
        self.retype()
    }

    /// Declares a security scheme the API can use.
    #[must_use]
    pub fn security_scheme<Scheme: SecurityScheme>(mut self) -> Self {
        self.security_schemes
            .push((Scheme::NAME, Scheme::describe()));
        self
    }

    /// Publishes one generic instantiation under the component name
    /// `kynos::name_instantiation!` gave it, in place of the mangled one.
    ///
    /// Applies to the whole document, operations mounted before the call
    /// included, and to a router this one is nested or merged into. A refused
    /// name fails [`validate`](Router::validate), [`openapi`](Router::openapi)
    /// and [`build`](Router::build) with
    /// [`crate::Error::InstantiationName`]; see
    /// [`NamedInstantiation`] for when.
    ///
    /// [`NamedInstantiation`]: crate::schema::NamedInstantiation
    #[must_use]
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "the method's path names `Registry` by value, which containment allows only \
                  where a registry is minted"
    )]
    pub fn name_instantiation<A: crate::schema::NamedInstantiation>(mut self) -> Self {
        self.instantiation_names
            .push(|registry| registry.name_instantiation::<A>());
        self
    }

    /// Registers tag metadata.
    #[must_use]
    pub fn tag<T: Tag>(mut self) -> Self {
        self.tags.push(DeclaredTag::of::<T>());
        self.tag_metadata.push(T::metadata());
        self
    }

    /// Applies an interceptor to every operation in the router.
    ///
    /// On the root router it also runs around the 404, 308, 405 and 501 the
    /// router answers when no operation does, where
    /// [`Next::route`](crate::middleware::Next::route) is `None`; the
    /// description is unchanged, since a fallback has no `paths` entry. One
    /// covering [`Covers::BodyReading`](crate::middleware::Covers::BodyReading)
    /// covers a fallback only while a root router interceptor running beneath
    /// it may read the body
    /// ([`READS_BODY`](crate::middleware::Interceptor::READS_BODY)), since no
    /// handler reads that one. On a
    /// router that is nested or merged into another it covers that router's
    /// operations alone, as a group's interceptor does.
    ///
    /// The first call is the outermost interceptor; see
    /// [the module's ordering rule](crate::middleware#the-order-a-chain-runs-in).
    #[must_use]
    pub fn intercept<N: Interceptor<C>>(self, interceptor: N) -> Router<C, P, Cons<N, I>, S>
    where
        C: Sync + 'static,
        I: CompatibleWith<N, C>,
        S: CompatibleWith<N, C>,
    {
        // Forcing the consts puts a collision error on this call; `S` because
        // this also covers every scope already mounted.
        let () = <I as CompatibleWith<N, C>>::CHECK;
        let () = <S as CompatibleWith<N, C>>::CHECK;
        const { stack::unscoped::<C, N>() };

        let mut router: Router<C, P, Cons<N, I>, S> = self.retype();
        router.interceptors.push(Arc::new(interceptor));
        router
            .short_circuit_checks
            .push(short_circuit_mismatch::<N::Short>);
        router
    }

    /// Runs each operation's guard at this point of the router's chain, from
    /// the request head: inside the interceptors applied before this call, and
    /// outside those applied after it.
    ///
    /// [`Group::guard_first`] at router scope, covering every operation this
    /// router mounts, groups and nested routers included; a fallback has no
    /// guard to run. Where an enclosing router also called it, the outermost
    /// point wins; a second call here keeps the first.
    ///
    /// ```no_run
    /// use kynos::{
    ///     Router,
    ///     middleware::{limits::body_size::BodySize, request_id::RequestId},
    /// };
    ///
    /// // Every refusal carries a request ID, and none waits on a body.
    /// let router = Router::<()>::new()
    ///     .intercept(RequestId::new())
    ///     .guard_first()
    ///     .intercept(BodySize::new(1 << 20));
    /// # let _ = router;
    /// ```
    #[must_use]
    pub fn guard_first(mut self) -> Self {
        self.guard_first.get_or_insert(self.interceptors.len());
        self
    }

    /// Installs an observer.
    ///
    /// Observers see everything and change nothing, so they contribute nothing
    /// to the description. This is where request logging belongs.
    #[must_use]
    pub fn observe<O: Observer<C>>(mut self, observer: O) -> Self {
        self.observers.push(Arc::new(observer));
        self
    }

    /// Sets what happens when no route matches.
    ///
    /// Not a route: an unmatched path is outside the description entirely, and
    /// contributes no `paths` entry.
    ///
    /// Set on the root router: on a router that is then nested or merged, it
    /// is a [`NestedRouterPolicy`](RouterError::NestedRouterPolicy) violation.
    #[must_use]
    pub fn not_found(mut self, policy: FallbackPolicy) -> Self {
        self.not_found = Some(policy);
        self
    }

    /// Sets what happens when a path matches but the method does not, or when
    /// no operation anywhere implements the method.
    ///
    /// The first is a 405, whose `Allow` header is derived from the operations
    /// actually declared on that path, plus the `HEAD` each `GET` answers, so it
    /// cannot disagree with the description. The second is a 501 with no
    /// `Allow`, decided before the 404 or 308 on an unmatched path and instead
    /// of the 405 on a matched one. The policy chooses the body shape of both,
    /// never the status.
    ///
    /// A CORS preflight is the exception: it is answered by the preflight
    /// synthesized for a covered path, even where no operation implements
    /// `OPTIONS`. See `docs/middleware.md`.
    ///
    /// Set on the root router: on a router that is then nested or merged, it
    /// is a [`NestedRouterPolicy`](RouterError::NestedRouterPolicy) violation.
    #[must_use]
    pub fn method_not_allowed(mut self, policy: FallbackPolicy) -> Self {
        self.method_not_allowed = Some(policy);
        self
    }

    /// Sets the application-wide trailing-slash policy.
    ///
    /// Redirect mode only adds or removes the final slash to reach an exactly
    /// declared path. It never changes path casing or normalizes individual
    /// routes, and uses 308 so the request method and body are preserved.
    ///
    /// Set on the root router: on a router that is then nested or merged, it
    /// is a [`NestedRouterPolicy`](RouterError::NestedRouterPolicy) violation.
    #[must_use]
    pub fn trailing_slashes(mut self, policy: TrailingSlashPolicy) -> Self {
        self.trailing_slashes = Some(policy);
        self
    }

    /// Names the proxies whose forwarding fields may be believed.
    ///
    /// One application-level policy, like
    /// [`trailing_slashes`](Self::trailing_slashes), so it too is set on the
    /// root router: on a router that is then nested or merged, it is a
    /// [`NestedRouterPolicy`](RouterError::NestedRouterPolicy) violation.
    ///
    /// Unset, nothing is believed: RFC 7239 section 8.1 notes the field may be
    /// modified by every node on the way, including the client, so trusting it
    /// by default would let any client choose the address it is limited by.
    ///
    /// ```no_run
    /// use kynos::{
    ///     Router,
    ///     http::forwarded::{ProxyHeader, TrustedProxies},
    /// };
    ///
    /// let router =
    ///     Router::<()>::new().trusted_proxies(TrustedProxies::hops(ProxyHeader::XForwarded, 1));
    /// # let _ = router;
    /// ```
    #[must_use]
    pub fn trusted_proxies(mut self, trusted: crate::http::forwarded::TrustedProxies) -> Self {
        self.trusted_proxies = Some(trusted);
        self
    }

    /// Spells every `operationId` the framework derived in `case`: a route
    /// attribute's handler name, the HEAD a bare `head` names after it, and an
    /// asset's or a docs page's. One given explicitly is published exactly as
    /// written; see [`OperationIdCase`](operation::OperationIdCase).
    ///
    /// The description, every interceptor and observer, and each
    /// [`Link`](crate::extract::link::Link) read the recased name, and
    /// validation checks the recased names for uniqueness.
    ///
    /// ```no_run
    /// use kynos::{Router, router::operation::OperationIdCase};
    ///
    /// // Published as `listUsers`, since no `operation_id = "..."` names it.
    /// #[kynos::get("/users")]
    /// async fn list_users() -> kynos::response::status::NoContent {
    ///     kynos::response::status::NoContent
    /// }
    ///
    /// let router = Router::<()>::new()
    ///     .operation_id_case(OperationIdCase::LowerCamel)
    ///     .mount(kynos::routes![list_users]);
    /// # let _ = router;
    /// ```
    ///
    /// One document holds every `operationId`, so this is set on the root
    /// router: on a router that is then nested or merged, it is a
    /// [`NestedRouterPolicy`](RouterError::NestedRouterPolicy) violation.
    #[must_use]
    pub fn operation_id_case(mut self, case: operation::OperationIdCase) -> Self {
        self.operation_id_case = Some(case);
        self
    }

    /// The case every derived `operationId` is published in.
    fn id_case(&self) -> operation::OperationIdCase {
        self.operation_id_case.unwrap_or_default()
    }

    /// Sets whether each operation a Kynos body extractor reads declares the
    /// `408 Request Timeout` a stalled body is answered with,
    /// [`BodyRejection::Stalled`].
    ///
    /// An extractor says it reads one through
    /// [`OperationCx::read_request_body`](crate::router::operation::OperationCx::read_request_body),
    /// which every built-in body extractor calls, and which a hand-written one
    /// whose rejection carries a stall through as that 408 calls too.
    ///
    /// On by default, as
    /// [`Server::request_body_idle_timeout`](crate::server::Server::request_body_idle_timeout)
    /// is, and the two must agree: a server refuses to serve a service whose
    /// router declares the 408 its timer never sends, or omits the one it
    /// does. A server with no idle timer pairs with `declare_body_stall(false)`.
    ///
    /// The 408 is declared after every other contributor to the operation. A
    /// 408 the operation already declares, from its error type or an
    /// interceptor, keeps its description and its place, and only gains the
    /// stall's `about:blank` among the problem types its schema publishes.
    ///
    /// One application-level policy, as the server's timer is one per
    /// service, so it is set on the root router: on a router that is then
    /// nested or merged, it is a
    /// [`NestedRouterPolicy`](RouterError::NestedRouterPolicy) violation.
    ///
    /// ```no_run
    /// # async fn run() -> Result<(), kynos::Error> {
    /// use kynos::{Router, server::Server};
    ///
    /// // Each body bounded by deadlines of the application's own.
    /// let service = Router::<()>::new().declare_body_stall(false).build(())?;
    /// Server::new(service)
    ///     .request_body_idle_timeout(None)
    ///     .bind(("0.0.0.0", 3000))
    ///     .serve()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// [`BodyRejection::Stalled`]: crate::error::rejection::BodyRejection::Stalled
    #[cfg(feature = "server")]
    #[must_use]
    pub fn declare_body_stall(mut self, declare: bool) -> Self {
        self.body_stall = Some(declare);
        self
    }

    /// Renders every problem Kynos renders itself under `Q`: the type and
    /// title `Q` names in place of `about:blank`, and `Q`'s extension
    /// members, each declared on every response describing one.
    ///
    /// Reaches each rejection a handler's argument or guard raises, the 400
    /// an interceptor's `Reads` answers with, an asset endpoint's 416, the
    /// 404, 405 and 501 under [`FallbackPolicy::Problem`], a CORS preflight's
    /// 405 and 501, the 400 a `QUERY` naming no media type gets, the refusal
    /// of every interceptor Kynos ships (as [`ProblemOrigin::Refusal`]) at
    /// whichever scope it is mounted, and a recovered panic's 500 (as
    /// [`ProblemOrigin::Panic`]) at whichever scope recovers it. An
    /// application's own `#[derive(ApiError)]` type names its own type, title
    /// and members; a rejection or `Delivery` a handler returns, and a `Short`
    /// an application's own interceptor writes, are left as they are. See
    /// [`ProblemPolicy`] for what `Q` names.
    ///
    /// One application-level policy, so it is set on the root router: on a
    /// router that is then nested or merged, it is a
    /// [`NestedRouterPolicy`](RouterError::NestedRouterPolicy) violation.
    /// Calling it twice keeps the second.
    ///
    /// [`ProblemPolicy`]: crate::error::members::ProblemPolicy
    /// [`ProblemOrigin::Refusal`]: crate::error::members::ProblemOrigin::Refusal
    /// [`ProblemOrigin::Panic`]: crate::error::members::ProblemOrigin::Panic
    #[must_use]
    pub fn problems<Q: crate::error::members::ProblemPolicy>(mut self) -> Self {
        self.problems = Some(crate::error::members::Hook::of::<Q>());
        self
    }

    /// Turns unconstrained-schema warnings into build errors.
    ///
    /// [`Unchecked`](crate::schema::unchecked::Unchecked) is honest but weak.
    /// The setting reaches an `Unchecked` wherever the description nests it: a
    /// body's own schema, a field of a derived type whether inlined or
    /// registered as a component, the items of a `Vec`, or the value of an
    /// `Option`. A component is refused once, where it is defined, however many
    /// operations name it.
    #[must_use]
    pub fn deny_unchecked_schemas(mut self) -> Self {
        self.deny_unchecked_schemas = true;
        self
    }

    /// Edits the description after it is assembled and before it is checked,
    /// wherever it is produced: [`validate`](Router::validate),
    /// [`openapi`](Router::openapi), [`openapi_as`](Router::openapi_as) and
    /// [`build`](Router::build) alike.
    ///
    /// So the document a built [`Service`] serves, validates responses against
    /// and publishes through [`docs`](Router::docs) is the one the application
    /// publishes, and an edit that breaks it fails the build with every
    /// violation it caused. Each call adds an edit, and edits run in call
    /// order.
    ///
    /// An edit may describe an operation differently, but the operations
    /// themselves are the router's: adding, removing or moving one, changing
    /// its `operationId`, adding or removing its security requirement,
    /// changing the media types its `QUERY` body accepts, or removing an
    /// `x-kynos-opaque` marker is a [`MappedOperation`](RouterError::MappedOperation) violation. The
    /// version the document claims is chosen after the edit, from what it
    /// uses, so the `openapi` field an edit writes is not kept.
    ///
    /// An edit reads every response inline: the responses operations share
    /// are [moved](Router#responses-operations-share) under
    /// `components/responses` only after the last edit, so a response edited
    /// at one operation stops being shared there rather than changing at the
    /// others.
    ///
    /// Set on the root router: an edit sees the whole document, so on a
    /// router that is then nested or merged it is a
    /// [`NestedRouterPolicy`](RouterError::NestedRouterPolicy) violation.
    ///
    /// ```no_run
    /// let router = kynos::Router::<()>::new().map_openapi(|document| {
    ///     document.info.summary = Some("Every pet, every owner".to_owned());
    /// });
    /// # let _ = router;
    /// ```
    #[must_use]
    pub fn map_openapi(mut self, edit: impl Fn(&mut Document) + Send + Sync + 'static) -> Self {
        self.document_edits.push(Box::new(edit));
        self
    }
}

/// Puts what an enclosing scope contributed ahead of `inner`'s own.
fn prepend<T: Clone>(inner: &mut Vec<T>, outer: &[T]) {
    inner.splice(0..0, outer.iter().cloned());
}

/// Where an operation's guard runs once an enclosing scope's `outer_len`
/// interceptors are put ahead of the ones it ran at `inner_at` among; that
/// scope's own `outer_at` wins, being the outermost point asked for.
fn guard_point(
    outer_at: Option<usize>,
    outer_len: usize,
    inner_at: Option<usize>,
) -> Option<usize> {
    outer_at.or_else(|| inner_at.map(|at| at + outer_len))
}

#[cfg(test)]
mod tests;
