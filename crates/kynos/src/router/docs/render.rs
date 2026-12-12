//! Serializing the finished document into the bytes a reference serves, or
//! the fixed document [`Docs::serving`] names in its place.
//!
//! A file of its own because `docs/testing.md`'s off-path table allows a
//! `Document` per file: the request-serving endpoints hold only [`Bytes`].

use std::sync::Arc;

use bytes::Bytes;
use kynos_openapi::Document;

use crate::{
    error::Result,
    router::{
        Mounted,
        docs::{
            Docs, page,
            state::{Rendered, Role, State},
        },
    },
};

impl<M> Docs<M> {
    /// Serves `document` in place of the description of the router this
    /// reference is mounted on.
    ///
    /// For a reference on a listener other than the API it documents: an
    /// operator port serving the public API's page and description, so the
    /// public contract carries neither route. The page keeps its pin,
    /// integrity hash and policy, its title defaults to `document`'s own
    /// `info.title`, and it points at this reference's own description route.
    /// Both routes are still described in the host router's document, as any
    /// other reference's are; `document` gains neither.
    ///
    /// `document` is a snapshot, taken by value and rendered once when the host
    /// router is built. An edit either service makes to its own document after
    /// that -- `Server::prepare`'s or `Service::into_tower_unchecked`'s --
    /// reaches neither the bytes served nor the page, and a reference serving a
    /// snapshot never refuses the host's edits for sharing, since none
    /// re-renders it. Snapshot the public service once its own edits are made
    /// where the served bytes must carry them. Served as written: the host's
    /// `Router::validate` does not read it, which a document taken from a built
    /// service's [`openapi`](crate::router::service::Service::openapi) needs
    /// no more of.
    ///
    /// ```no_run
    /// use kynos::{Router, router::docs::Docs};
    ///
    /// let public = Router::<()>::new().build(()).expect("a describable router");
    /// let operator = Router::<()>::new()
    ///     .docs(Docs::scalar().serving(public.openapi().clone()))
    ///     .build(())
    ///     .expect("a describable router");
    /// # let _ = operator;
    /// ```
    #[must_use]
    pub fn serving(mut self, document: Document) -> Self {
        self.served = Some(Served(Arc::new(document)));
        self
    }
}

/// The document a reference serves in place of its host's, shared by the
/// clones of one unbuilt [`Docs`].
#[derive(Clone, Debug)]
pub(crate) struct Served(Arc<Document>);

/// Fills every mounted reference from the finished document, or from the one
/// it serves in its place, and returns the handle that fills the former again.
/// A page's URL is the description mount's fully prefixed path.
pub(crate) fn render<C>(mounted: &[Mounted<C>], document: &Document) -> Result<Published> {
    let mut references = Vec::new();
    for entry in mounted {
        if let Some(Role::Description(state, served)) = &entry.docs {
            // `set` cannot have run before: `build` consumes the router.
            let _ = state.description_path.set(entry.path.as_str().to_owned());
            match served {
                // Rendered once and never again, so `Published` keeps no
                // handle to it and no edit of the host's waits on it.
                Some(Served(served)) => fill(state, served, Bytes::from(served.to_json()?)),
                None => references.push(Arc::clone(state)),
            }
        }
    }

    let published = Published { references };
    published.publish(document)?;
    Ok(published)
}

/// Every reference one router mounted that serves its own document, kept by
/// the service so an edit to that document renders them again.
#[derive(Debug, Default)]
pub(crate) struct Published {
    /// One per such reference, from its description half.
    references: Vec<Arc<State>>,
}

impl Published {
    /// Whether the router mounted no reference, so an edit has nothing to
    /// render.
    pub(crate) fn is_empty(&self) -> bool {
        self.references.is_empty()
    }

    /// Renders every reference from `document`.
    pub(crate) fn publish(&self, document: &Document) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }

        // Once for all references: the document is the same.
        let description = Bytes::from(document.to_json()?);

        for state in &self.references {
            fill(state, document, description.clone());
        }

        Ok(())
    }
}

/// Renders one reference's page, where it has one, beside `description`, the
/// bytes of `document`.
fn fill(state: &State, document: &Document, description: Bytes) {
    // A description-only reference renders its description and nothing else.
    let page = state.page.as_ref().map(|page| {
        let url = state
            .description_path
            .get()
            .expect("`render` records every description's path before it publishes");
        let title = page.title.as_deref().unwrap_or(&document.info.title);
        Bytes::from(page::render(&page.source, url, title))
    });

    state.publish(Rendered { page, description });
}
