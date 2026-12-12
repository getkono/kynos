//! Turning an assembled router into a description.
//!
//! The other half of [`Router`](super::Router): everything in `mod.rs` puts a
//! router together, and everything here reads the result. `validate` and
//! `openapi` describe it, `build` (in `build.rs`) turns it into something that
//! serves, and `describe` is the one walk both go through.

#[cfg(feature = "unchecked")]
use std::collections::HashSet;

use super::build::TrialTable;
use super::install::{
    catches, cors_conflict, error_at, highest_version, invalid, lift, lowest_expressing,
    path_location, placeholder_info, refuse_registry_conflicts, refused_examples, unique_tags,
};
use super::{
    DeclaredTag, Document, Error, OperationCx, PanicPolicy, PathItem, Paths, Registry, Result,
    Router, RouterError, Severity, SpecError, SpecVersion, Violation, dispatch,
};
use super::{head::Heads, referred::Placed};
use crate::error::members::Hook;

impl<C, P: PanicPolicy, I, S> Router<C, P, I, S> {
    /// Checks the router without building it.
    ///
    /// Returns every violation, including warnings. Worth an integration test:
    /// it catches the mistakes that only show up across a whole API — a
    /// duplicated `operationId`, two paths that differ only in variable name, a
    /// security requirement naming a scheme nobody declared.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if the router cannot be described at all.
    ///
    /// Before any of that, returns what
    /// [describing a router refuses first](Error#what-describing-a-router-refuses-first).
    pub fn validate(&self) -> Result<Vec<Violation<RouterError>>>
    where
        C: 'static,
    {
        let described = self.describe()?;
        Ok(described.violations)
    }

    /// Produces the OpenAPI description, at the lowest version that expresses
    /// this API without loss.
    ///
    /// 3.1 for an API using no 3.2-only construct, and 3.2 for one that does —
    /// a `QUERY` operation, an item stream such as `Sse`, an `in: querystring`
    /// parameter. The `openapi32` feature does not decide it, since Cargo
    /// unifies features across the dependency graph. A response several
    /// operations declare alike is [shared](Router#responses-operations-share).
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] when validation finds an error-level
    /// violation, so a misleading description is never emitted. Also returns
    /// it, in every build, for a key without the `x-` prefix in any object's
    /// `extensions`, such as the `Info` given to [`info`](Router::info).
    ///
    /// Before any of that, returns what
    /// [describing a router refuses first](Error#what-describing-a-router-refuses-first).
    pub fn openapi(&self) -> Result<Document>
    where
        C: 'static,
    {
        self.describe()?.into_document()
    }

    /// Produces the description targeting a specific specification version.
    ///
    /// Targets, never downgrades: a version that cannot express this API is an
    /// error listing what blocks it. Reach for this when a consumer's toolchain
    /// pins a version, and let [`openapi`](Router::openapi) decide otherwise.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] on a validation error, or if the API uses a
    /// construct `version` cannot express — a Server-Sent Events response
    /// requested as 3.1, say.
    ///
    /// Before any of that, returns what
    /// [describing a router refuses first](Error#what-describing-a-router-refuses-first).
    pub fn openapi_as(&self, version: SpecVersion) -> Result<Document>
    where
        C: 'static,
    {
        let described = self.describe()?;
        described.errors()?;
        described.document.emit(version).map_err(invalid)
    }

    /// Registers every declared security scheme under `components`; an illegal
    /// name is a violation rather than a failure.
    fn declare_security_schemes(
        &self,
        registry: &mut Registry,
        violations: &mut Vec<Violation<RouterError>>,
    ) {
        for (name, scheme) in &self.security_schemes {
            match kynos_openapi::ComponentName::new(*name) {
                Ok(name) => registry.declare_security_scheme(name, scheme.clone()),
                Err(_) => violations.push(error_at(
                    "#/components/securitySchemes",
                    SpecError::InvalidComponentName {
                        name: (*name).to_owned(),
                    },
                )),
            }
        }
    }

    /// Registers every instantiation name before an operation resolves one.
    fn name_instantiations(&self, registry: &mut Registry) {
        for name_instantiation in &self.instantiation_names {
            name_instantiation(registry);
        }
    }

    /// Reports every pattern the match table would refuse, and every unchecked
    /// route repeating a declared operation, so `validate` sees what `build`
    /// would be refused.
    fn try_match_table(&self, violations: &mut Vec<Violation<RouterError>>)
    where
        C: 'static,
    {
        let mut table = TrialTable::default();
        for mounted in &self.mounted {
            if let Some(error) = table.insert_template(&mounted.path) {
                violations.push(error_at(path_location(mounted.path.as_str()), error));
            }
        }

        // An unchecked pattern has no `paths` key to be located at.
        #[cfg(feature = "unchecked")]
        for route in &self.unchecked.routes {
            if let Some(error) = table.insert(&route.pattern) {
                violations.push(error_at("#", error));
            }
        }

        #[cfg(feature = "unchecked")]
        self.refuse_repeated_unchecked(violations);
    }

    /// Reports every unchecked method and pattern already declared, by a
    /// described operation or an earlier unchecked route: dispatch serves the
    /// first operation for a method, so the repeat is never reached.
    #[cfg(feature = "unchecked")]
    fn refuse_repeated_unchecked(&self, violations: &mut Vec<Violation<RouterError>>)
    where
        C: 'static,
    {
        let described = super::head::described_operations(&self.mounted);
        let mut declared: HashSet<_> = described.iter().copied().collect();

        for route in &self.unchecked.routes {
            for method in &route.methods {
                if declared.insert((route.pattern.as_str(), *method)) {
                    continue;
                }
                let described = described.contains(&(route.pattern.as_str(), *method));
                // A repeat of a described operation is located at it; an
                // unchecked pattern alone has no `paths` key.
                let location = if described {
                    format!(
                        "{}/{}",
                        path_location(&route.pattern),
                        method.as_wire_str().to_lowercase()
                    )
                } else {
                    "#".to_owned()
                };
                violations.push(error_at(
                    location,
                    RouterError::DuplicateOperation {
                        method: *method,
                        path: route.pattern.clone(),
                    },
                ));
            }
        }
    }

    /// Refuses an interceptor configured with a combination it cannot honour;
    /// today only `Cors` (see [`cors_conflict`]). Covers every interceptor
    /// that serves a request: the root's, those each operation and unchecked
    /// route was nested under, and those an operation holds itself.
    fn refuse_unhonourable_interceptors(&self) -> Result<()>
    where
        C: 'static,
    {
        let nested = self
            .mounted
            .iter()
            .flat_map(|mounted| &mounted.interceptors);
        #[cfg(feature = "unchecked")]
        let nested = nested.chain(
            self.unchecked
                .routes
                .iter()
                .flat_map(|route| &route.interceptors),
        );

        for interceptor in self.interceptors.iter().chain(nested) {
            if let Some(conflict) = cors_conflict(interceptor) {
                return Err(Error::Middleware(conflict));
            }
        }

        // An endpoint's own interceptors stay inside it, so it reports them.
        for mounted in &self.mounted {
            if let Some(conflict) = mounted.endpoint.unhonourable_interceptor() {
                return Err(Error::Middleware(conflict));
            }
        }

        Ok(())
    }

    /// Assembles the description, plus every violation found on the way.
    pub(super) fn describe(&self) -> Result<Described>
    where
        C: 'static,
    {
        let mut registry = Registry::new();
        let mut violations = self.violations.clone();

        self.refuse_unhonourable_interceptors()?;

        self.declare_security_schemes(&mut registry, &mut violations);
        self.name_instantiations(&mut registry);
        // Before any operation describes a problem carrying them.
        if let Some(error) = Hook::declare(self.problems, &mut registry) {
            violations.push(error_at("#", error));
        }

        // Scope-declared metadata first, so the document lists it in
        // declaration order and a tag covering no operation is still
        // documented.
        let mut tag_metadata = self.tag_metadata.clone();

        let mut links = crate::extract::link::Resolver::default();

        // `HEAD`s wait for every operation, headers placed on a `$ref` for edits.
        let (mut paths, mut heads, mut referred) = <(Paths, Heads, Placed)>::default();
        for mounted in &self.mounted {
            let key = mounted.path.as_str().to_owned();
            let location = path_location(&key);
            let method = mounted.endpoint.method();

            let mut cx = OperationCx::at(&mut registry, mounted.endpoint.path(), self.id_case());
            mounted.describe_endpoint(&self.interceptors, self.guard_first, &mut cx);

            links.record(cx.operation_id(), method, &mounted.path, cx.links());

            // Router's interceptors outermost, then the enclosing scopes'; the
            // endpoint described itself first, so its responses win.
            mounted.describe_covered(&self.interceptors, self.guard_first, &mut cx);

            for tag in self.tags.iter().chain(&mounted.tags) {
                cx.add_tag(*tag);
            }

            if mounted.catch_panics || catches::<P>() {
                dispatch::recovery::describe(&mut cx);
            }
            #[cfg(feature = "server")]
            cx.declare_body_stall(self.body_stall != Some(false));

            // The one place that sees every scope's tags, the endpoint's own included.
            tag_metadata.extend(cx.declared_tags().iter().map(DeclaredTag::metadata));

            let operation = referred.finish(&key, method, cx);
            #[cfg(feature = "openapi32")]
            let operation = super::install::declare_accept_query(method, operation);

            // Under an undeclared-effect layer, the operation is marked opaque.
            #[cfg(feature = "unchecked")]
            let operation = {
                let mut operation = operation;
                if !self.unchecked.layers.is_empty() || !mounted.unchecked_layers.is_empty() {
                    // Fails only on a pre-existing marker, which this cannot carry.
                    let _ = kynos_openapi::Opaque::new(kynos_openapi::OpaqueReason::UntypedLayer)
                        .apply_to(&mut operation);
                }
                operation
            };
            violations.extend(self.guard_refusals(mounted).chain(self.collisions(mounted)));
            violations.extend(super::install::refused_params(&mut registry, &key, method));

            heads.defer(mounted, method, &operation, self.id_case(), &mut violations);

            let item: &mut PathItem = paths.items.entry(key.clone()).or_default();
            if item.set_operation(method, operation).is_some() {
                violations.push(error_at(
                    format!("{location}/{}", method.as_wire_str().to_lowercase()),
                    RouterError::DuplicateOperation { method, path: key },
                ));
            }
        }

        let linked = links.resolve(self.id_case()).map_err(Box::new)?;

        self.try_match_table(&mut violations);

        for check in &self.short_circuit_checks {
            if let Some(error) = check(&mut registry) {
                let violation = error_at("#", error);
                if !violations.contains(&violation) {
                    violations.push(violation);
                }
            }
        }

        violations.extend(refused_examples(&registry));
        refuse_registry_conflicts(&registry)?;

        let mut document = Document::new(
            highest_version(),
            self.info.clone().unwrap_or_else(placeholder_info),
        );
        document.servers.clone_from(&self.servers);
        document.external_docs.clone_from(&self.external_docs);
        document.paths = paths;
        document.tags = unique_tags(&tag_metadata);
        document.components = registry.into_components();
        let derived = heads.describe(&mut document.paths, &document.components, &mut violations);

        // Before the version is chosen and the document validated, so both
        // read what the application publishes.
        super::map::apply(&self.document_edits, &mut document, &mut violations);
        referred.file(&mut document, derived);

        // From what the document uses, never from a (unified) cargo feature.
        let mut document = lowest_expressing(&document)?;

        // Before validation, which rejects an unstamped opaque document.
        #[cfg(feature = "unchecked")]
        self.unchecked.annotate(&mut document);

        violations.extend(
            kynos_openapi::validate::Validator::new(document.spec_version().unwrap_or_default())
                .validate(&document)
                .into_iter()
                .map(lift),
        );
        // After validation, so a violation inside a response several
        // operations share is reported at each, where it was written; sharing
        // changes what no operation says, so it adds none.
        super::hoist::shared_responses(&mut document.paths, &mut document.components);

        if self.deny_unchecked_schemas {
            for violation in &mut violations {
                if violation.error == RouterError::Spec(SpecError::UncheckedSchema) {
                    violation.severity = Severity::Error;
                }
            }
        }

        Ok(Described {
            document,
            violations,
            linked,
        })
    }
}

/// A described router: the document it produces, and everything wrong with it.
pub(super) struct Described {
    document: Document,
    violations: Vec<Violation<RouterError>>,
    /// Where each operation a `Link` names is mounted; empty where none
    /// links, so the service records nothing.
    pub(super) linked: crate::extract::link::Targets,
}

impl Described {
    /// Fails when any violation is error-level, so a misleading description is
    /// never emitted.
    fn errors(&self) -> Result<()> {
        let errors: Vec<Violation<RouterError>> = self
            .violations
            .iter()
            .filter(|violation| violation.severity == Severity::Error)
            .cloned()
            .collect();

        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid { violations: errors })
        }
    }

    pub(super) fn into_document(self) -> Result<Document> {
        self.errors()?;
        Ok(self.document)
    }
}
