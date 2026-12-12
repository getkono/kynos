//! A rendered API reference, and the description it fetches.
//!
//! The description describes the routes that serve it, so both halves are
//! rendered when the router is built, never when
//! [`Router::docs`](crate::Router::docs) is called.
//!
//! ```no_run
//! use kynos::{Router, router::docs::Docs};
//!
//! let router = Router::<()>::new().docs(Docs::scalar());
//! # let _ = router;
//! ```
//!
//! A service no browser reads mounts [`Docs::description_only`] instead: the
//! description's route alone, rendered the same way, with no page, policy or
//! CDN.
//!
//! # Kynos ships the wiring, not the UI
//!
//! A renderer is a string: the two built-in pages are a script tag apiece
//! naming a CDN, and [`Docs::custom`] takes any other. No JavaScript is
//! compiled into this crate.
//!
//! **The browser fetches the bundle, not the process.** Both built-in pages
//! load from a CDN, so a client behind a proxy that blocks it sees an empty
//! page. Each pins one exact version with an integrity hash and is served
//! under a `Content-Security-Policy` admitting that bundle and its boot script
//! alone. An air-gapped deployment, or one that must not trust a CDN at all,
//! serves its own bundle with [`assets`](crate::router::assets)'s embedded set
//! and points a [`Docs::custom`] page at it.
//!
//! # Mounting a reference widens the published contract
//!
//! Each route is an ordinary described operation, so a deployment serving a
//! reference publishes `paths` keys a deployment without one does not -- two,
//! or one for a description alone -- and a client generated from the one
//! carries operations the other does not.
//!
//! Where the contract must not move, run a second `Router` and `Server` on an
//! internal port, and mount the reference there with [`Docs::serving`] the
//! public service's document: the public contract carries neither route, and
//! the internal one serves the public API's page and description.
//!
//! ```no_run
//! use kynos::{Router, router::docs::Docs};
//!
//! let public = Router::<()>::new().build(()).expect("a describable router");
//! let operator = Router::<()>::new()
//!     .docs(Docs::scalar().serving(public.openapi().clone()))
//!     .build(())
//!     .expect("a describable router");
//! # let _ = (public, operator);
//! ```
//!
//! # A built service's own edits reach the served bytes
//!
//! `Server::prepare` and `Service::into_tower_unchecked` edit a built
//! service's document, and each edit renders the reference again, so the bytes
//! served always equal what `Service::openapi` reports. A clone of the service
//! serves the same reference, so either edit is refused while one lives.
//!
//! A reference [`serving`](Docs::serving) another document is the exception:
//! it serves a snapshot, rendered once at build, which no edit of either
//! service reaches.

mod endpoint;
mod page;
pub(super) mod render;
pub(super) mod state;

#[cfg(test)]
mod tests;

use std::{borrow::Cow, marker::PhantomData, sync::Arc};

use kynos_openapi::{PathTemplate, validate::violation::Violation};

use crate::router::{
    docs::{
        endpoint::{Described, DocsEndpoint, Half, OperationId},
        state::{Role, State},
    },
    endpoint::{DynEndpoint, operation_id},
    error::RouterError,
    operation::{DeclaredTag, Tag},
};

/// An API reference, ready to mount.
///
/// `M` says whether a page is mounted beside the description: [`WithPage`] for
/// every page constructor, [`DescriptionOnly`] for [`Docs::description_only`].
/// Only the first has a page to place or title.
///
/// ```no_run
/// use kynos::{Router, router::docs::Docs};
///
/// let router = Router::<()>::new().docs(Docs::redoc().at("/reference"));
/// # let _ = router;
/// ```
#[derive(Clone, Debug)]
pub struct Docs<M = WithPage> {
    /// `Some` exactly when `M` is [`WithPage`]: only its constructors set it.
    page: Option<PageMount>,
    description_at: PathTemplate,
    operation_id_prefix: Cow<'static, str>,
    description_operation: DocsOperation,
    tags: Vec<DeclaredTag>,
    /// Set by [`Docs::serving`]; `None` serves the host router's own.
    served: Option<render::Served>,
    violations: Vec<Violation<RouterError>>,
    mode: PhantomData<fn() -> M>,
}

/// The mode of a [`Docs`] that mounts a reference page beside the description.
#[derive(Clone, Copy, Debug)]
pub enum WithPage {}

/// The mode of a [`Docs`] that mounts the description and nothing else.
#[derive(Clone, Copy, Debug)]
pub enum DescriptionOnly {}

/// Where a page is mounted, and what is rendered there.
#[derive(Clone, Debug)]
struct PageMount {
    at: PathTemplate,
    template: PageTemplate,
    operation: DocsOperation,
}

/// How one operation a reference mounts is described, in place of Kynos'
/// defaults.
///
/// Each field left unset keeps its default: the default `summary` and
/// `description`, and the `operationId` derived from
/// [`Docs::operation_id_prefix`] and the path. Handed to
/// [`Docs::describe_description`] or [`Docs::describe_page`].
#[derive(Clone, Debug, Default)]
pub struct DocsOperation {
    summary: Option<Cow<'static, str>>,
    description: Option<Cow<'static, str>>,
    operation_id: Option<Cow<'static, str>>,
}

impl DocsOperation {
    /// The operation's `summary`.
    #[must_use]
    pub fn summary(mut self, text: impl Into<Cow<'static, str>>) -> Self {
        self.summary = Some(text.into());
        self
    }

    /// The operation's `description`.
    #[must_use]
    pub fn description(mut self, text: impl Into<Cow<'static, str>>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// The operation's `operationId`, used as written: neither
    /// [`Docs::operation_id_prefix`] nor the router's
    /// [`OperationIdCase`](crate::router::operation::OperationIdCase) is
    /// applied to it.
    ///
    /// It is held unique across the document like any other, so one another
    /// operation also uses fails [`Router::validate`](crate::Router::validate).
    #[must_use]
    pub fn operation_id(mut self, id: impl Into<Cow<'static, str>>) -> Self {
        self.operation_id = Some(id.into());
        self
    }

    /// Fills every unset field from `half`'s defaults.
    fn resolve(self, half: Half, prefix: &str, path: &PathTemplate) -> Described {
        Described {
            operation_id: self.operation_id.map_or_else(
                || OperationId::Derived(operation_id(prefix, path.as_str())),
                OperationId::Written,
            ),
            summary: self
                .summary
                .unwrap_or(Cow::Borrowed(half.default_summary())),
            description: self
                .description
                .unwrap_or(Cow::Borrowed(half.default_description())),
        }
    }
}

/// What a page is rendered from: everything but its own path.
#[derive(Clone, Debug)]
pub(crate) struct PageTemplate {
    source: Cow<'static, str>,
    /// The `Content-Security-Policy` a shipped page is served under. `None`
    /// for a custom page, whose loads Kynos cannot know.
    policy: Option<&'static str>,
    title: Option<String>,
}

/// Read where only a page constructor's reference can be.
const WITH_PAGE: &str = "every `Docs<WithPage>` constructor sets a page";

impl Docs {
    /// The Scalar playground: a reference with a client built into it.
    ///
    /// The bundle is pinned and integrity-checked, and the page is served
    /// with a `Content-Security-Policy` admitting only that bundle and the
    /// script that boots it.
    #[must_use]
    pub fn scalar() -> Self {
        Self::shipped(&page::SCALAR)
    }

    /// Redoc: the same description, read-only, in three panels.
    ///
    /// Pinned and served under a policy, as [`scalar`](Self::scalar) is.
    #[must_use]
    pub fn redoc() -> Self {
        Self::shipped(&page::REDOC)
    }

    fn shipped(page: &page::Shipped) -> Self {
        let mut docs = Self::custom(page.template);
        docs.page_mut().template.policy = Some(page.policy);
        docs
    }

    /// Any other page.
    ///
    /// Two tokens are substituted, here as in the built-in pages:
    ///
    /// * `{{description_url}}` becomes a JSON string holding the URL the
    ///   description is served at, quotes included, and belongs either where a
    ///   script expects a string expression or as an unquoted attribute value
    ///   (`href={{description_url}}`), where the JSON quotes are the
    ///   attribute's;
    /// * `{{title}}` becomes the document's title as HTML text, and belongs in
    ///   element content.
    ///
    /// A page naming neither is served as written -- and cannot be nested,
    /// since the URL it hardcodes does not move when the router does.
    ///
    /// Served with no `Content-Security-Policy` and no
    /// `X-Content-Type-Options`: what a custom page loads is the application's
    /// to know, so its headers are the application's to set.
    #[must_use]
    pub fn custom(page: impl Into<Cow<'static, str>>) -> Self {
        let mut violations = Vec::new();
        let at = template("/docs", &mut violations);
        Self::configured(
            Some(PageMount {
                at,
                template: PageTemplate {
                    source: page.into(),
                    policy: None,
                    title: None,
                },
                operation: DocsOperation::default(),
            }),
            violations,
        )
    }

    /// Where the page is served. `/docs` by default.
    ///
    /// A path that is not a legal template is recorded as a violation and
    /// surfaces from [`Router::validate`](crate::router::Router::validate).
    #[must_use]
    pub fn at(mut self, path: &str) -> Self {
        let at = template(path, &mut self.violations);
        self.page_mut().at = at;
        self
    }

    /// The page's title. The document's own `info.title` by default.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.page_mut().template.title = Some(title.into());
        self
    }

    /// The page's `summary`, `description` and `operationId`, in place of
    /// Kynos' defaults. Each field `operation` leaves unset keeps its default,
    /// and a second call replaces the first.
    ///
    /// The description half is described by
    /// [`describe_description`](Self::describe_description). There is no page
    /// on a [`Docs::description_only`], so this does not compile there, where
    /// the same call on a page constructor does:
    ///
    /// ```compile_fail
    /// # use kynos::router::docs::{Docs, DocsOperation};
    /// let _ = Docs::description_only().describe_page(DocsOperation::default());
    /// ```
    ///
    /// ```
    /// # use kynos::router::docs::{Docs, DocsOperation};
    /// let _ = Docs::scalar().describe_page(DocsOperation::default());
    /// ```
    #[must_use]
    pub fn describe_page(mut self, operation: DocsOperation) -> Self {
        self.page_mut().operation = operation;
        self
    }

    fn page_mut(&mut self) -> &mut PageMount {
        self.page.as_mut().expect(WITH_PAGE)
    }
}

impl Docs<DescriptionOnly> {
    /// The description alone, with no page beside it.
    ///
    /// For a service no browser reads that still serves the document its
    /// router emits. Only the description's route is mounted and described,
    /// and nothing loads from a CDN, since there is no page to load it.
    ///
    /// ```no_run
    /// use kynos::{Router, router::docs::Docs};
    ///
    /// let docs = Docs::description_only().description_at("/v1/openapi.json");
    /// let router = Router::<()>::new().docs(docs);
    /// # let _ = router;
    /// ```
    ///
    /// There is no page to place, so placing one does not compile, where the
    /// same call on a page constructor does:
    ///
    /// ```compile_fail
    /// # use kynos::router::docs::Docs;
    /// let _ = Docs::description_only().at("/reference");
    /// ```
    ///
    /// ```
    /// # use kynos::router::docs::Docs;
    /// let _ = Docs::scalar().at("/reference");
    /// ```
    #[must_use]
    pub fn description_only() -> Self {
        Self::configured(None, Vec::new())
    }
}

impl<M> Docs<M> {
    /// A reference with every default but its page.
    fn configured(page: Option<PageMount>, mut violations: Vec<Violation<RouterError>>) -> Self {
        let description_at = template("/openapi.json", &mut violations);
        Self {
            page,
            description_at,
            operation_id_prefix: Cow::Borrowed("docs"),
            description_operation: DocsOperation::default(),
            tags: Vec::new(),
            served: None,
            violations,
            mode: PhantomData,
        }
    }

    /// Where the description is served. `/openapi.json` by default.
    ///
    /// A page is pointed at the *final* URL, with every enclosing prefix
    /// applied, so nesting a router that carries a reference moves both halves
    /// together.
    ///
    /// A path that is not a legal template is recorded as a violation and
    /// surfaces from [`Router::validate`](crate::router::Router::validate).
    #[must_use]
    pub fn description_at(mut self, path: &str) -> Self {
        self.description_at = template(path, &mut self.violations);
        self
    }

    /// The violations collected while this reference was configured.
    pub(crate) fn take_violations(&mut self) -> Vec<Violation<RouterError>> {
        std::mem::take(&mut self.violations)
    }

    /// The prefix each `operationId` takes. `docs` by default.
    ///
    /// Each identifier is derived from the unprefixed path it serves, so two
    /// references nested under different prefixes need different prefixes here.
    /// Being derived, it is recased by the router's
    /// [`OperationIdCase`](crate::router::operation::OperationIdCase), prefix
    /// included. An identifier set with [`DocsOperation::operation_id`] is
    /// used as written instead: neither prefixed nor recased.
    #[must_use]
    pub fn operation_id_prefix(mut self, prefix: impl Into<Cow<'static, str>>) -> Self {
        self.operation_id_prefix = prefix.into();
        self
    }

    /// The description's `summary`, `description` and `operationId`, in place
    /// of Kynos' defaults. Each field `operation` leaves unset keeps its
    /// default, and a second call replaces the first.
    ///
    /// For an API that writes every operation's text for its clients, or
    /// whose clients already call the description under an `operationId` of
    /// their own:
    ///
    /// ```no_run
    /// use kynos::{
    ///     Router,
    ///     router::docs::{Docs, DocsOperation},
    /// };
    ///
    /// let docs = Docs::description_only()
    ///     .description_at("/v1/openapi.json")
    ///     .describe_description(
    ///         DocsOperation::default()
    ///             .operation_id("get_openapi")
    ///             .summary("Fetch this API's OpenAPI document")
    ///             .description("Derived from the handlers and types this service runs."),
    ///     );
    /// let router = Router::<()>::new().docs(docs);
    /// # let _ = router;
    /// ```
    #[must_use]
    pub fn describe_description(mut self, operation: DocsOperation) -> Self {
        self.description_operation = operation;
        self
    }

    /// Tags every operation this reference mounts with `T`.
    ///
    /// Both halves where there is a page, and `T`'s metadata reaches the
    /// document's `tags` as any tag an operation names does. Each call adds
    /// one, in call order, ahead of whatever tags an enclosing router adds.
    /// Untagged by default.
    ///
    /// ```no_run
    /// use kynos::{
    ///     Router,
    ///     router::{docs::Docs, operation::Tag},
    /// };
    ///
    /// // `#[derive(kynos::Tag)]` writes this under the `macros` feature.
    /// struct Operations;
    ///
    /// impl Tag for Operations {
    ///     const NAME: &'static str = "operations";
    ///
    ///     fn metadata() -> kynos::openapi::Tag {
    ///         kynos::openapi::Tag::new(Self::NAME)
    ///     }
    /// }
    ///
    /// let docs = Docs::description_only()
    ///     .description_at("/v1/openapi.json")
    ///     .tag::<Operations>();
    /// let router = Router::<()>::new().docs(docs);
    /// # let _ = router;
    /// ```
    #[must_use]
    pub fn tag<T: Tag>(mut self) -> Self {
        self.tags.push(DeclaredTag::of::<T>());
        self
    }

    /// The description half, then the page half where there is a page, sharing
    /// one state, ready for the router to absorb.
    pub(super) fn into_halves<C: Send + Sync + 'static>(
        self,
    ) -> Vec<(Arc<dyn DynEndpoint<C>>, Role)> {
        let prefix = &*self.operation_id_prefix;
        let described =
            self.description_operation
                .resolve(Half::Description, prefix, &self.description_at);
        let (at, page) = self
            .page
            .map(
                |PageMount {
                     at,
                     template,
                     operation,
                 }| {
                    let described = operation.resolve(Half::Page, prefix, &at);
                    ((at, described), template)
                },
            )
            .unzip();

        let tags: Arc<[DeclaredTag]> = self.tags.into();

        let state = Arc::new(State::new(page));

        let mut halves: Vec<(Arc<dyn DynEndpoint<C>>, Role)> = vec![(
            Arc::new(DocsEndpoint::new(
                Half::Description,
                self.description_at,
                described,
                Arc::clone(&tags),
                Arc::clone(&state),
            )),
            Role::Description(Arc::clone(&state), self.served),
        )];

        if let Some((at, described)) = at {
            halves.push((
                Arc::new(DocsEndpoint::new(Half::Page, at, described, tags, state)),
                Role::Page,
            ));
        }

        halves
    }
}

/// Parses a mount-site path literal, recording a malformed one as a violation
/// (as `Group::new` does) so `Router::validate` reports it.
fn template(path: &str, violations: &mut Vec<Violation<RouterError>>) -> PathTemplate {
    super::install::parse_or_record(path, violations).unwrap_or_else(|| {
        // A placeholder; the violation fails the build.
        PathTemplate::parse("/").expect("a root path is always a legal template")
    })
}
