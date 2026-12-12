//! Describing one operation while the router is built.

use std::ops::Range;

use kynos_openapi::{
    ComponentName, Method, RefOr, Response, StatusPattern,
    model::body::mime_names::APPLICATION_PROBLEM_JSON,
};

use crate::{
    http::{describe_code, eq_ignore_ascii_case, media::split_essence},
    middleware::Placement,
    schema::registry::Registry,
};

/// The operation a request matched.
///
/// Handed to an interceptor or observer while a request is served, so that a metric label, a log field or a
/// rate-limit bucket can be keyed by the operation rather than by the raw path,
/// with bounded cardinality. [`path`](Route::path) is the `paths` key itself.
///
/// Borrowed and [`Copy`]: nothing here allocates on the request path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Route<'a> {
    path: &'a str,
    operation_id: &'a str,
    method: Method,
}

impl<'a> Route<'a> {
    /// Names an operation.
    ///
    /// The router builds one for each request it routes; this is for a test
    /// handing an interceptor or observer a route of its own choosing. Nothing
    /// checks that a router mounts it.
    #[must_use]
    pub fn new(path: &'a str, operation_id: &'a str, method: Method) -> Self {
        Self {
            path,
            operation_id,
            method,
        }
    }

    /// The `paths` key this request matched, exactly as the description spells
    /// it — with its `{}` expressions intact, never the request's own path.
    #[must_use]
    pub fn path(&self) -> &'a str {
        self.path
    }

    /// The operation identifier.
    #[must_use]
    pub fn operation_id(&self) -> &'a str {
        self.operation_id
    }

    /// The method.
    #[must_use]
    pub fn method(&self) -> Method {
        self.method
    }
}

/// The description of the operation currently being built.
///
/// Passed to [`Describe`](crate::extract::describe::Describe) implementations
/// so that each handler input can add its own parameters or request body, and
/// to [`Handler::describe`](crate::handler::Handler::describe), which assembles
/// the whole operation from them.
#[derive(Debug)]
pub struct OperationCx<'a> {
    registry: &'a mut Registry,
    operation: kynos_openapi::Operation,
    /// What the operation's `tags` names came from, in the order they landed,
    /// so the describe walk registers metadata for exactly the tags it carries.
    tags: Vec<DeclaredTag>,
    /// The operations a [`Link`](crate::extract::link::Link) argument points
    /// at, which the router checks it mounts.
    links: Vec<crate::extract::link::Target>,
    /// Response headers whose placement reads the finished set of responses,
    /// filed by [`finish`](Self::finish) in the order they were placed.
    placed: Vec<(Deferred, String, kynos_openapi::Header)>,
    /// Who answers the operation's 500, which [`finish`](Self::finish) reads
    /// to tell which placed headers ride it.
    recovered: Recovered,
    /// Whether [`read_request_body`](Self::read_request_body) set the request
    /// body, so a stall can answer it with `BodyRejection::Stalled`'s 408.
    #[cfg(feature = "server")]
    reads_body: bool,
    /// Whether an interceptor covering the operation sets the limit its body
    /// extractor reads under, as
    /// [`replace_body_limit`](Self::replace_body_limit) records.
    body_limit_replaced: bool,
    /// How [`set_derived_operation_id`](Self::set_derived_operation_id)
    /// spells what it is given: the describing router's.
    operation_id_case: OperationIdCase,
    /// The variables of the template the operation is declared at, before
    /// any prefix, which a lone path value is named after.
    path_variables: &'a [String],
}

impl<'a> OperationCx<'a> {
    /// Begins describing an operation against `registry`.
    #[must_use]
    pub fn new(registry: &'a mut Registry) -> Self {
        Self {
            registry,
            operation: kynos_openapi::Operation::default(),
            tags: Vec::new(),
            links: Vec::new(),
            placed: Vec::new(),
            recovered: Recovered::default(),
            #[cfg(feature = "server")]
            reads_body: false,
            body_limit_replaced: false,
            operation_id_case: OperationIdCase::AsWritten,
            path_variables: &[],
        }
    }

    /// Begins describing the operation a router mounts: declared at
    /// `template`, its own before any prefix, whose variables
    /// [`path_variables`](Self::path_variables) reads, and spelling every
    /// derived `operationId` in `case`.
    pub(crate) fn at(
        registry: &'a mut Registry,
        template: &'a kynos_openapi::PathTemplate,
        case: OperationIdCase,
    ) -> Self {
        Self {
            operation_id_case: case,
            path_variables: template.variables(),
            ..Self::new(registry)
        }
    }

    /// The variables the operation's own template declares, before any
    /// prefix: none for one described outside a router, which is how a
    /// [`Lone`](crate::extract::params::path::Lone) path value comes to refuse
    /// it.
    pub(crate) fn path_variables(&self) -> &'a [String] {
        self.path_variables
    }

    /// Finishes the operation being described.
    ///
    /// An interceptor's header placed on a response held as a `$ref` is left
    /// off it here: only a router, which sees the document the reference
    /// resolves in, files it.
    #[must_use]
    pub fn finish(self) -> kynos_openapi::Operation {
        self.finish_referred().0
    }

    /// [`finish`](Self::finish), plus each placed header that met a `$ref`,
    /// in the order placed, for the router to file once the document
    /// declares what the reference names.
    pub(crate) fn finish_referred(mut self) -> (kynos_openapi::Operation, Vec<Referred>) {
        let responses = &mut self.operation.responses.responses;
        let recovered = StatusPattern::Code(500).to_string();
        let mut referred = Vec::new();
        for (index, (placement, name, header)) in self.placed.iter().enumerate() {
            let keys: Vec<String> = responses
                .iter()
                .filter(|(_, response)| match response {
                    RefOr::Item(response) => placement.reaches(response),
                    RefOr::Ref(_) => true,
                })
                .map(|(key, _)| key.clone())
                .collect();
            for key in keys {
                let header = if key == recovered {
                    match self.recovered.carries(index) {
                        Carried::Always => header.clone(),
                        Carried::Sometimes => {
                            let mut optional = header.clone();
                            optional.required = None;
                            optional
                        }
                        Carried::Never => continue,
                    }
                } else {
                    header.clone()
                };
                match responses.get(&key) {
                    Some(RefOr::Ref(reference)) => referred.push(Referred {
                        status: key,
                        location: reference.location.clone(),
                        placement: *placement,
                        name: name.clone(),
                        header,
                    }),
                    _ => declare_header(responses, &key, name, &header),
                }
            }
        }
        (self.operation, referred)
    }

    /// Declares the 500 a panic recovery answers with, around every
    /// interceptor described so far and inside every one described after.
    ///
    /// A header placed so far never rides that 500, so [`finish`](Self::finish)
    /// leaves it off the operation's 500, or declares it optional where
    /// something else answering the 500 does carry it.
    pub(crate) fn add_recovered_responses(&mut self, responses: &kynos_openapi::Responses) {
        if self.recovered.answers.is_empty() {
            self.recovered.declared = self
                .operation
                .responses
                .responses
                .contains_key(&StatusPattern::Code(500).to_string());
        }
        self.recovered.answers.push(self.placed.len()..usize::MAX);
        self.add_responses(responses);
    }

    /// Declares that the operation's guard runs here, ahead of every
    /// interceptor described after, under the recovery the endpoint described
    /// first, where it described one.
    ///
    /// A panic in that guard is answered at this point, so its 500 carries a
    /// header placed since that recovery and before this call, and none
    /// placed inside the recovery or after.
    pub(crate) fn recover_guard_here(&mut self) {
        if let Some(endpoint) = self.recovered.answers.first() {
            let answer = endpoint.start..self.placed.len();
            self.recovered.answers.push(answer);
        }
    }
}

impl OperationCx<'_> {
    /// Adds a parameter to the operation.
    ///
    /// A parameter is identified by its name and location, and the first
    /// declaration of a given pair wins: two inputs describing the same query
    /// parameter contribute one entry, not a duplicate the specification
    /// forbids.
    ///
    /// A *header* name is compared case-insensitively (RFC 9110 section 5.1);
    /// every other location is compared as written.
    pub fn add_parameter(&mut self, parameter: kynos_openapi::Parameter) {
        let names_the_same_field = |existing: &kynos_openapi::Parameter| {
            if parameter.location == kynos_openapi::ParameterIn::Header {
                existing.name.eq_ignore_ascii_case(&parameter.name)
            } else {
                existing.name == parameter.name
            }
        };

        let declared = self.operation.parameters.iter().any(|existing| {
            matches!(
                existing,
                RefOr::Item(item)
                    if names_the_same_field(item) && item.location == parameter.location
            )
        });

        if !declared {
            self.operation.parameters.push(RefOr::Item(parameter));
        }
    }

    /// Sets the operation's request body.
    ///
    /// Declares no 408 for a stalled body. An extractor whose rejection
    /// carries a stall through as
    /// [`BodyRejection::Stalled`](crate::error::rejection::BodyRejection)'s
    /// 408 calls [`read_request_body`](Self::read_request_body) instead, or
    /// the 408 it sends goes undeclared.
    ///
    /// # Panics
    ///
    /// Panics if a request body was already set. The trait bounds make this
    /// unreachable from a handler — only one argument may implement
    /// [`FromRequest`](crate::extract::FromRequest) — so reaching it indicates
    /// a hand-written [`Describe`](crate::extract::describe::Describe)
    /// implementation that claims a body it does not consume.
    pub fn set_request_body(&mut self, body: kynos_openapi::RequestBody) {
        assert!(
            self.operation.request_body.is_none(),
            "the operation already declares a request body; only one handler argument may \
             implement `FromRequest`, so a second one comes from a hand-written `Describe`"
        );
        self.operation.request_body = Some(RefOr::Item(body));
    }

    /// Sets the operation's security: the whole list of alternatives, once.
    ///
    /// # Panics
    ///
    /// Panics if already set: a handler takes one [`Guard`](crate::security::Guard).
    pub fn set_security(&mut self, requirements: Vec<kynos_openapi::SecurityRequirement>) {
        let previous = self.operation.security.replace(requirements);
        assert!(previous.is_none(), "its security is already set");
    }

    /// Registers a security scheme under `components`.
    ///
    /// Idempotent for the same scheme under the same name. Two different
    /// schemes under one name are recorded and reported when the router is
    /// built, because a [`Describe`](crate::extract::describe::Describe)
    /// implementation has no way to return an error.
    pub fn add_security_scheme(
        &mut self,
        name: ComponentName,
        scheme: kynos_openapi::SecurityScheme,
    ) {
        self.registry.declare_security_scheme(name, scheme);
    }

    /// Merges responses a contributor to this operation can produce.
    ///
    /// A status the operation does not declare is taken from `responses`; one
    /// it does keeps its entry, unless both are problem documents narrowed to
    /// the types they publish, which
    /// [`union_from`](kynos_openapi::Responses::union_from) joins into a choice
    /// over both rather than letting contribution order decide. Either way the
    /// status declares every header either side sends there, `required` only
    /// where both require it.
    pub fn add_responses(&mut self, responses: &kynos_openapi::Responses) {
        crate::response::headers::union_from(&mut self.operation.responses, responses);
    }

    /// [`set_request_body`](Self::set_request_body), for a body whose stall
    /// this extractor answers with
    /// [`BodyRejection::Stalled`](crate::error::rejection::BodyRejection)'s 408,
    /// so the operation declares that 408 as
    /// [`Router::declare_body_stall`](crate::Router::declare_body_stall) says.
    ///
    /// Every built-in body extractor describes itself with it. A hand-written
    /// one whose rejection carries a stall through as that 408 — one reading
    /// through a built-in extractor's `from_request`, say — calls this rather
    /// than `set_request_body`, or the 408 it sends goes undeclared; one that
    /// answers a stall otherwise calls `set_request_body`.
    ///
    /// # Panics
    ///
    /// As [`set_request_body`](Self::set_request_body).
    pub fn read_request_body(&mut self, body: kynos_openapi::RequestBody) {
        self.set_request_body(body);
        #[cfg(feature = "server")]
        {
            self.reads_body = true;
        }
    }

    /// Records that an interceptor covering the operation sets the limit its
    /// body extractor reads under, and answers the 413 past it itself.
    ///
    /// Called before the handler's arguments are described, since a body
    /// argument whose every 413 is the body limit's then declares no 413 of
    /// its own: it is handed no body past the limit it reads under.
    pub(crate) fn replace_body_limit(&mut self) {
        self.body_limit_replaced = true;
    }

    /// What [`replace_body_limit`](Self::replace_body_limit) recorded.
    pub(crate) fn body_limit_replaced(&self) -> bool {
        self.body_limit_replaced
    }

    /// Declares the 408 a stalled body is answered with, where a Kynos body
    /// extractor reads the body and `router_declares` it, as
    /// [`Router::declare_body_stall`](crate::Router::declare_body_stall)
    /// sets. Called once every other contributor is described, so the order
    /// they were described in decides nothing.
    ///
    /// A 408 the operation already declares is the application's account of
    /// that status, so it keeps its description and its place, and only its
    /// schema and headers are unioned with the stall's, as
    /// [`add_responses`](Self::add_responses) unions them. Otherwise the 408
    /// is added after every other status.
    #[cfg(feature = "server")]
    pub(crate) fn declare_body_stall(&mut self, router_declares: bool) {
        if !(router_declares && self.reads_body) {
            return;
        }
        let stalled = crate::error::rejection::BodyRejection::stalled_responses(self.registry);
        let key = StatusPattern::Code(408).to_string();
        let written = match self.operation.responses.responses.get(&key) {
            Some(RefOr::Item(response)) => Some(response.description.clone()),
            _ => None,
        };

        self.add_responses(&stalled);

        if let (Some(description), Some(RefOr::Item(response))) =
            (written, self.operation.responses.responses.get_mut(&key))
        {
            response.description = description;
        }
    }

    /// Declares a header this input causes the operation to send.
    ///
    /// `WWW-Authenticate` on a 401 is the motivating case: the challenge is
    /// part of what a client must handle, and only the scheme knows it.
    ///
    /// The response filed under `status` gains the header, and is created with
    /// a generic description if the operation does not declare one yet. A
    /// header already declared under that name, in any case, is left alone, and
    /// a response held as a `$ref` is not reached into.
    ///
    /// A *range* pattern never mints its own entry. It reaches the responses
    /// the operation already declares within it, and contributes nothing when
    /// there are none, since a minted `2XX` would describe a response the
    /// service cannot produce.
    pub fn add_response_header(
        &mut self,
        status: StatusPattern,
        name: impl Into<String>,
        header: &kynos_openapi::Header,
    ) {
        let name = name.into();

        let StatusPattern::Code(code) = status else {
            let covered: Vec<String> = self
                .operation
                .responses
                .responses
                .keys()
                .filter(|key| {
                    key.parse::<StatusPattern>()
                        .is_ok_and(|declared| covered_by(status, declared))
                })
                .cloned()
                .collect();

            for key in covered {
                declare_header(&mut self.operation.responses.responses, &key, &name, header);
            }

            return;
        };

        let key = code.to_string();
        self.operation
            .responses
            .responses
            .entry(key.clone())
            .or_insert_with(|| RefOr::Item(Response::new(describe_code(code))));
        declare_header(&mut self.operation.responses.responses, &key, &name, header);
    }

    /// Declares an interceptor's response header on the responses `placement`
    /// names.
    ///
    /// [`Placement::Success`] files it now, on the successes declared so far.
    /// The others read every response the operation ends up declaring, so
    /// they are filed by [`finish`](Self::finish), after the last contributor.
    pub(crate) fn place_response_header(
        &mut self,
        placement: Placement,
        name: String,
        header: &kynos_openapi::Header,
    ) {
        let deferred = match placement {
            Placement::Success => {
                return self.add_response_header(StatusPattern::Success, name, header);
            }
            Placement::Every => Deferred::Every,
            Placement::Problems => Deferred::Problems,
        };
        self.placed.push((deferred, name, header.clone()));
    }

    /// Sets the operation identifier, exactly as written.
    pub fn set_operation_id(&mut self, id: impl Into<String>) {
        self.operation.operation_id = Some(id.into());
    }

    /// Sets an operation identifier the framework derived rather than was
    /// given, in the describing router's [`OperationIdCase`].
    pub(crate) fn set_derived_operation_id(&mut self, id: &str) {
        self.operation.operation_id = Some(self.operation_id_case.apply(id).into_owned());
    }

    /// The operation identifier set so far, empty when none is.
    pub(crate) fn operation_id(&self) -> &str {
        self.operation.operation_id.as_deref().unwrap_or_default()
    }

    /// Sets the summary.
    pub fn set_summary(&mut self, summary: impl Into<String>) {
        self.operation.summary = Some(summary.into());
    }

    /// Sets the description.
    pub fn set_description(&mut self, description: impl Into<String>) {
        self.operation.description = Some(description.into());
    }

    /// Marks the operation deprecated.
    ///
    /// `false` leaves the field out rather than stating the default, so a
    /// description never carries `deprecated: false`.
    pub fn set_deprecated(&mut self, deprecated: bool) {
        self.operation.deprecated = deprecated.then_some(true);
    }

    /// Adds a tag.
    ///
    /// Adding a tag the operation already carries is a no-op, so a tag named
    /// at two scopes keeps the slot of the *first* to name it.
    /// `docs/routing.md` carries the full order.
    ///
    /// A [`DeclaredTag`] rather than a name, so that the metadata documenting
    /// the tag arrives with it.
    pub fn add_tag(&mut self, tag: DeclaredTag) {
        if !self.operation.tags.iter().any(|name| name == tag.name()) {
            self.operation.tags.push(tag.name().to_owned());
            self.tags.push(tag);
        }
    }

    /// The tags that landed on this operation, for the document to document.
    pub(crate) fn declared_tags(&self) -> &[DeclaredTag] {
        &self.tags
    }

    /// Records that this operation links to `target`.
    pub(crate) fn require_link(&mut self, target: crate::extract::link::Target) {
        self.links.push(target);
    }

    /// The operations this one links to, for the router to resolve.
    pub(crate) fn links(&self) -> &[crate::extract::link::Target] {
        &self.links
    }

    /// The registry, for describing a schema this input needs.
    pub fn registry(&mut self) -> &mut Registry {
        self.registry
    }
}

/// Whether `declared` names responses `range` covers: a matching code, or the
/// identical range.
fn covered_by(range: StatusPattern, declared: StatusPattern) -> bool {
    match declared {
        StatusPattern::Code(code) => range.matches(code),
        other => other == range,
    }
}

/// A [`Placement`] that reads the finished operation, so
/// [`OperationCx::finish`] files it.
#[derive(Clone, Copy, Debug)]
enum Deferred {
    Every,
    Problems,
}

/// Who answers an operation's 500, as
/// [`OperationCx::add_recovered_responses`] records it.
#[derive(Debug, Default)]
struct Recovered {
    /// Whether the operation declared a 500 before any recovery did, which
    /// passes through every interceptor.
    declared: bool,
    /// For each point a recovered panic is answered at, in the order
    /// described, the indices of the placed headers whose interceptors the
    /// 500 it answers with passes through; it misses every other one.
    answers: Vec<Range<usize>>,
}

impl Recovered {
    /// Whether the header placed at `index` rides each 500 the operation
    /// answers with.
    fn carries(&self, index: usize) -> Carried {
        let missed = self.answers.iter().any(|answer| !answer.contains(&index));
        let ridden = self.declared || self.answers.iter().any(|answer| answer.contains(&index));
        match (ridden, missed) {
            (_, false) => Carried::Always,
            (true, true) => Carried::Sometimes,
            (false, true) => Carried::Never,
        }
    }
}

/// What [`Recovered::carries`] answers.
#[derive(Clone, Copy, Debug)]
enum Carried {
    Always,
    Sometimes,
    Never,
}

impl Deferred {
    /// Whether a header deferred under this placement lands on `response`.
    fn reaches(self, response: &Response) -> bool {
        match self {
            Self::Every => true,
            Self::Problems => response.content.keys().any(|media_type| {
                eq_ignore_ascii_case(
                    split_essence(media_type.as_bytes()).0,
                    APPLICATION_PROBLEM_JSON.as_bytes(),
                )
            }),
        }
    }
}

/// An interceptor's header placed on a response an operation holds as a
/// `$ref`, which [`OperationCx::finish_referred`] hands the router to file.
#[derive(Clone, Debug)]
pub(crate) struct Referred {
    /// The key the reference is declared at.
    pub(crate) status: String,
    /// The reference, as the operation was finished with it.
    pub(crate) location: String,
    placement: Deferred,
    /// The header's name.
    pub(crate) name: String,
    /// The header, already without `required` where the operation's 500
    /// does not always carry it.
    pub(crate) header: kynos_openapi::Header,
}

impl Referred {
    /// Whether the header lands on `response`, what the reference names.
    pub(crate) fn reaches(&self, response: &Response) -> bool {
        self.placement.reaches(response)
    }
}

/// Files `header` under `name` on the response at `key`, leaving a name already
/// declared, in any case, alone and never reaching into a `$ref`.
fn declare_header(
    responses: &mut kynos_openapi::Map<RefOr<kynos_openapi::Response>>,
    key: &str,
    name: &str,
    header: &kynos_openapi::Header,
) {
    if let Some(RefOr::Item(response)) = responses.get_mut(key) {
        if !crate::response::headers::declares(response, name) {
            response
                .headers
                .insert(name.to_owned(), RefOr::Item(header.clone()));
        }
    }
}

/// A tag, as a type.
///
/// Derived with `#[derive(Tag)]` on a unit struct, so a typo is a compile
/// error.
pub trait Tag {
    /// The tag name as it appears in the description.
    const NAME: &'static str;

    /// The tag's metadata.
    fn metadata() -> kynos_openapi::Tag;
}

/// A tag as a scope declared it: its name, and the thunk that documents it.
///
/// [`Copy`] and const-constructible, so a route attribute puts one in an
/// associated constant of
/// [`EndpointMeta`](crate::router::endpoint::meta::EndpointMeta).
#[derive(Clone, Copy, Debug)]
pub struct DeclaredTag {
    name: &'static str,
    metadata: fn() -> kynos_openapi::Tag,
}

impl DeclaredTag {
    /// The declaration of `T`.
    #[must_use]
    pub const fn of<T: Tag>() -> Self {
        Self {
            name: T::NAME,
            metadata: T::metadata,
        }
    }

    /// The name, as it appears in the operation's `tags`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The metadata, as it appears in the document's `tags`.
    #[must_use]
    pub fn metadata(&self) -> kynos_openapi::Tag {
        (self.metadata)()
    }
}

/// How the router spells each `operationId` it derived rather than was given,
/// which [`Router::operation_id_case`](crate::Router::operation_id_case) sets.
///
/// Derived: a route attribute's handler name, the `head_*` a bare `head`
/// derives from it, and an asset's or a docs page's `prefix_path`
/// identifier. Given: a route attribute's `operation_id` and
/// `head = "..."`, and whatever
/// [`EndpointBuilder::operation_id`](crate::router::endpoint::builder::EndpointBuilder::operation_id),
/// [`describe_head`](crate::router::endpoint::builder::EndpointBuilder::describe_head)
/// or [`OperationCx::set_operation_id`] set, each published exactly as
/// written.
///
/// Words are split at each `_`, and each keeps its letters after the first as
/// written. Every name a request, an observer, an interceptor or a
/// [`Link`](crate::extract::link::Link) sees is the recased one, and the
/// router checks the recased names for uniqueness: a derived `get_user`
/// recased beside a written `getUser` is a repeated `operationId`.
///
/// ```no_run
/// use kynos::router::operation::OperationIdCase;
///
/// // `#[kynos::get("/users/{id}")] async fn get_user(..)` is published as
/// // `getUser`.
/// let router = kynos::Router::<()>::new().operation_id_case(OperationIdCase::LowerCamel);
/// # let _ = router;
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OperationIdCase {
    /// As derived: `get_user`. The default, so an operation is named what the
    /// function serving it is.
    #[default]
    AsWritten,
    /// `getUser`.
    LowerCamel,
    /// `GetUser`.
    UpperCamel,
}

impl OperationIdCase {
    /// `id` in this case; `id` itself where it holds no word to recase.
    pub(crate) fn apply(self, id: &str) -> std::borrow::Cow<'_, str> {
        let capitalize_first = match self {
            Self::AsWritten => return id.into(),
            Self::LowerCamel => false,
            Self::UpperCamel => true,
        };
        let mut cased = String::with_capacity(id.len());
        for word in id.split('_').filter(|word| !word.is_empty()) {
            let mut characters = word.chars();
            let Some(first) = characters.next() else {
                continue;
            };
            if cased.is_empty() && !capitalize_first {
                cased.extend(first.to_lowercase());
            } else {
                cased.extend(first.to_uppercase());
            }
            cased.push_str(characters.as_str());
        }
        if cased.is_empty() {
            id.into()
        } else {
            cased.into()
        }
    }
}

#[cfg(test)]
mod tests;
