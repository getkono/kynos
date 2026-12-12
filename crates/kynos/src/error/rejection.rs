//! Every way a built-in extractor can fail — one type per extractor.
//!
//! Each type names only the statuses that extractor can actually produce, and
//! every extractor's rejection is bound by [`Responses`], so those statuses
//! reach the operation's `responses` without an author restating them — see
//! [Rejections describe themselves too](crate::extract#rejections-describe-themselves-too).
//!
//! Statuses an interceptor refuses with rather than an extractor are not here:
//! an interceptor declares them through its
//! [`Interceptor::Short`](crate::middleware::Interceptor::Short).
//!
//! # What a rejection says
//!
//! Everything a rejection carries reaches the client, so a variant holds only
//! what the request itself already determined: which parameter, which media
//! type, the limit it exceeded, where in the body a value went wrong (RFC 9457
//! §5: a problem is not a debugging channel). The exceptions are the problem
//! type on [`AuthRejection::Forbidden`], which the application's authorizer
//! supplies, and the problem on each `Schema` variant, which the decoded
//! value's type names through
//! [`Schema::CONSTRAINT_PROBLEM`](crate::schema::Schema::CONSTRAINT_PROBLEM).

use std::{borrow::Cow, collections::BTreeMap, time::Duration};

use kynos_openapi::Schema as OpenApiSchema;

use crate::{
    error::{
        members::{Head, ProblemOrigin, Rendered, declared_identity, served},
        problem::{
            Branch, IntoProblem, Member, PointerError, Problem, narrowed_response, problem_response,
        },
    },
    http::{HeaderValue, Parts, StatusCode, header, retry_after_header, set_retry_after},
    response::{IntoResponse, Responses},
    schema::{
        constraints::{ConstraintDetail, ConstraintProblem},
        registry::Registry,
    },
    security::SecurityScheme,
};

/// One response per declared status, each narrowing the shared [`Problem`]
/// component to `about:blank`, which every rejection described here writes
/// through [`Problem::new`]. [`AuthRejection`]'s 403 is the exception and
/// declares itself in [`auth_responses`].
///
/// `errors` names the status a schema failure answers with, if any, and
/// whether every response at it sends the [`pointer_errors`] member. `served`
/// declares what the problem policy the router installs renders a rejection
/// from `origin` with, which only a rejection the router serves carries.
fn problem_responses(
    registry: &mut Registry,
    origin: ProblemOrigin,
    statuses: &[StatusCode],
    errors: Option<(StatusCode, bool)>,
    served: bool,
) -> kynos_openapi::Responses {
    statuses
        .iter()
        .fold(kynos_openapi::Responses::new(), |responses, status| {
            let members: Vec<Member<'static>> = errors
                .filter(|(at, _)| at == status)
                .map(|(_, sent)| ("errors", pointer_errors_schema(registry), sent))
                .into_iter()
                .collect();

            responses.with(
                status.as_u16(),
                narrowed_problem(registry, origin, *status, &members, served),
            )
        })
}

/// The response one status declares: the shared component narrowed to
/// `about:blank` and sending `members`, with no summary beyond the reason
/// phrase; or, where `served`, to the identity and with the members the
/// problem policy the router installs gives a problem from `origin`.
fn narrowed_problem(
    registry: &mut Registry,
    origin: ProblemOrigin,
    status: StatusCode,
    members: &[Member<'static>],
    served: bool,
) -> kynos_openapi::Response {
    let problem = registry.resolve::<Problem>();
    let (uri, title) = declared_identity(registry, origin, status, served);
    let members = with_installed(registry, members, served);

    narrowed_response(&problem, status.as_u16(), &[(uri, title, &members)])
}

/// `own`, followed where `served` by each member the problem policy
/// [`Router::problems`](crate::router::Router::problems) installs declares on
/// every problem the router serves.
pub(crate) fn with_installed<'a>(
    registry: &'a Registry,
    own: &[Member<'static>],
    served: bool,
) -> Vec<Member<'a>> {
    let installed = registry
        .problem_members()
        .iter()
        .filter(|_| served)
        .map(|(name, schema, sent)| (name.as_str(), schema.clone(), *sent));

    own.iter().cloned().chain(installed).collect()
}

/// `problem`, answering the routed request whose head is `head`: with the
/// members the router installs, then whatever `finish` writes onto it. The
/// 500 that replaces it where those members cannot be sent gets nothing more.
fn served_response(
    problem: Problem,
    origin: ProblemOrigin,
    head: Head<'_>,
    finish: impl FnOnce(&mut crate::http::Response),
) -> crate::http::Response {
    match served(problem, origin, head) {
        Rendered::Kept(mut response) => {
            finish(&mut response);
            response
        }
        Rendered::Refused(refused) => refused,
    }
}

/// Emits the two implementations that are mechanical for every rejection: the
/// bridge to a response, and the description built from `statuses()`, each
/// with its served form carrying the members the router installs under
/// `origin`.
///
/// `errors: STATUS => SENT` declares the [`pointer_errors`] member under the
/// status a schema failure answers with, required where `SENT` says every
/// response at that status carries it. `declares: STATUSES` declares those
/// rather than every one of `statuses()`, for a status only an extractor whose
/// type opts in can send and so declares itself.
macro_rules! rejection_response {
    (@[$errors:expr] $rejection:ty, $origin:expr) => {
        rejection_response!(
            @[$errors] $rejection, $origin, <$rejection as IntoProblem>::statuses()
        );
    };
    (@[$errors:expr] $rejection:ty, $origin:expr, $declared:expr) => {
        impl IntoResponse for $rejection {
            fn into_response(self) -> crate::http::Response {
                IntoProblem::into_problem(self).into_response()
            }

            fn __into_response_for(self, request: &Parts) -> crate::http::Response {
                served_response(
                    IntoProblem::into_problem(self),
                    $origin,
                    Head::from(request),
                    |_| {},
                )
            }
        }

        impl Responses for $rejection {
            fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
                problem_responses(registry, $origin, $declared, $errors, false)
            }

            fn __served_responses(registry: &mut Registry) -> kynos_openapi::Responses {
                problem_responses(registry, $origin, $declared, $errors, true)
            }
        }
    };
    (
        $rejection:ty,
        $origin:expr,
        declares: $declared:expr,
        errors: $status:expr => $sent:expr
    ) => {
        rejection_response!(@[Some(($status, $sent))] $rejection, $origin, $declared);
    };
    ($rejection:ty, $origin:expr) => {
        rejection_response!(@[None] $rejection, $origin);
    };
}

/// Schema failures as RFC 9457's `errors` extension, one entry per pointer.
fn pointer_errors(failures: BTreeMap<String, String>) -> serde_json::Value {
    // Two strings serialize infallibly.
    serde_json::to_value(PointerError::from_failures(failures)).unwrap_or_default()
}

/// What [`pointer_errors`] sends, declared: an array of [`PointerError`]s.
fn pointer_errors_schema(registry: &mut Registry) -> OpenApiSchema {
    registry.resolve::<Vec<PointerError>>()
}

/// The problem a schema failure answers with at `status`: the one `named`
/// names, else `about:blank`, each sending `failures` as the
/// [`pointer_errors`] member.
///
/// `summary` is the rejection's sentence, and `subject` names the input it is
/// about, as [`ConstraintDetail::FirstFailure`] opens with it.
fn schema_problem(
    status: StatusCode,
    named: Option<ConstraintProblem>,
    summary: String,
    subject: &str,
    failures: BTreeMap<String, String>,
) -> Problem {
    let blank = Problem::new(status);
    let problem = match named {
        None => blank.with_detail(summary),
        Some(named) => {
            let detail = match named.detail {
                ConstraintDetail::Summary => summary,
                ConstraintDetail::FirstFailure => {
                    first_failure(subject, &failures).unwrap_or(summary)
                }
            };
            let title = named.title.map_or(blank.title, Cow::Borrowed);
            Problem::of_type(status, named.type_uri, title).with_detail(detail)
        }
    };
    problem.with_extension("errors", pointer_errors(failures))
}

/// [`ConstraintDetail::FirstFailure`]'s sentence: the failure at the pointer
/// sorting first, located in `subject`, and a count of the other locations.
/// `None` where nothing failed, which no extractor reports.
fn first_failure(subject: &str, failures: &BTreeMap<String, String>) -> Option<String> {
    let (pointer, detail) = failures.iter().next()?;
    let at = if pointer.is_empty() {
        String::new()
    } else {
        format!(" at `{pointer}`")
    };
    let more = match failures.len() - 1 {
        0 => String::new(),
        1 => " (and 1 more failure)".to_owned(),
        more => format!(" (and {more} more failures)"),
    };
    Some(format!("{subject}{at} {detail}{more}"))
}

/// Where a value holding bounds was read from, which decides the status a
/// broken one answers with.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Input {
    /// The request's content: 422 whatever the problem.
    Content,
    /// A parameter, part of the request's target: 400 unless the problem is
    /// [`unprocessable`](ConstraintProblem::unprocessable).
    Parameter,
}

impl Input {
    /// The status a broken bound on a value read from here answers with,
    /// under the problem its type names, if any.
    const fn status(self, named: Option<&ConstraintProblem>) -> StatusCode {
        match (self, named) {
            (Self::Content, _)
            | (
                Self::Parameter,
                Some(ConstraintProblem {
                    unprocessable: true,
                    ..
                }),
            ) => StatusCode::UNPROCESSABLE_ENTITY,
            (Self::Parameter, _) => StatusCode::BAD_REQUEST,
        }
    }
}

/// The responses a broken bound on a value read from `input` declares, for
/// each problem in `named` a type it decodes names: one branch per problem at
/// the status it answers with, under its title, each sending the
/// [`pointer_errors`] member. Nothing where `named` is empty.
///
/// What an extractor adds to its rejection's own declaration, which already
/// declares `about:blank` at the input's own status for every failure no
/// schema names a problem for; the two join into a choice there. A
/// parameter's 422, which only a named problem sends, is declared here alone.
/// `served` declares the members the router installs as well, as an
/// extractor's rejection carries them and an interceptor's does not.
pub(crate) fn constraint_responses(
    registry: &mut Registry,
    input: Input,
    named: &[ConstraintProblem],
    served: bool,
) -> kynos_openapi::Responses {
    if named.is_empty() {
        return kynos_openapi::Responses::new();
    }

    let errors: [Member<'static>; 1] = [("errors", pointer_errors_schema(registry), true)];
    let problem = registry.resolve::<Problem>();
    let members = with_installed(registry, &errors, served);

    [StatusCode::BAD_REQUEST, StatusCode::UNPROCESSABLE_ENTITY]
        .into_iter()
        .fold(kynos_openapi::Responses::new(), |responses, status| {
            let branches: Vec<Branch<'_>> = named
                .iter()
                .filter(|named| input.status(Some(named)) == status)
                .map(|named| (Some(named.type_uri), named.title, &members[..]))
                .collect();
            if branches.is_empty() {
                return responses;
            }
            responses.with(
                status.as_u16(),
                narrowed_response(&problem, status.as_u16(), &branches),
            )
        })
}

/// Declares a parameter rejection: an `Invalid` and a `Schema` variant, both
/// 400 unless a `Schema`'s problem asks for 422, over the `subject`
/// ("parameter", "header", ...) its field docs name. `noun` ("query
/// parameter", ...) names the input in a first-failure detail, as its
/// `Display` does.
///
/// A leading `#[cfg(...)]` gates the type and every implementation with it.
/// Each invocation spells its own derive, so a sweep reading declarations from
/// source finds every rejection by name.
macro_rules! parameter_rejection {
    (#[cfg($cfg:meta)] $($rest:tt)*) => {
        parameter_rejection!(@[$cfg] $($rest)*);
    };
    (
        @[$($cfg:meta)?]
        subject: $subject:literal,
        noun: $noun:literal,
        origin: $origin:expr,
        $(#[$meta:meta])*
        pub enum $name:ident {
            $(#[$invalid:meta])*
            Invalid,
            $(#[$schema:meta])*
            Schema $(,)?
        }
    ) => {
        $(#[cfg($cfg)])?
        $(#[$meta])*
        pub enum $name {
            $(#[$invalid])*
            Invalid {
                #[doc = concat!("The ", $subject, " that failed.")]
                name: String,
                /// What was wrong with it.
                detail: String,
            },

            $(#[$schema])*
            Schema {
                #[doc = concat!("The ", $subject, " that failed.")]
                name: String,
                #[doc = concat!(
                    "The failures, keyed by JSON Pointer into the decoded ",
                    $subject,
                    "."
                )]
                failures: BTreeMap<String, String>,
                /// The problem this rejection answers with, or an
                /// `about:blank` one when `None`: the
                /// [`CONSTRAINT_PROBLEM`](crate::schema::Schema::CONSTRAINT_PROBLEM)
                /// of the type whose bound was broken.
                problem: Option<ConstraintProblem>,
            },
        }

        $(#[cfg($cfg)])?
        impl $name {
            /// The status this rejection produces.
            #[must_use]
            pub fn status(&self) -> StatusCode {
                match self {
                    Self::Invalid { .. } => StatusCode::BAD_REQUEST,
                    Self::Schema { problem, .. } => Input::Parameter.status(problem.as_ref()),
                }
            }
        }

        $(#[cfg($cfg)])?
        impl IntoProblem for $name {
            fn into_problem(self) -> Problem {
                let status = self.status();
                let summary = self.to_string();

                match self {
                    Self::Invalid { detail, .. } => {
                        Problem::new(status).with_detail(format!("{summary}: {detail}"))
                    }
                    // Pointers are relative to the subject the detail names.
                    Self::Schema { name, failures, problem } => schema_problem(
                        status,
                        problem,
                        summary,
                        &format!(concat!($noun, " `{}`"), name),
                        failures,
                    ),
                }
            }

            /// The 400, and the 422 a `Schema` sends where its problem is
            /// [`unprocessable`](ConstraintProblem::unprocessable). This type's
            /// own [`Responses`] declares the 400 alone: the 422 is declared by
            /// the extractor whose type names such a problem, so an operation
            /// declares it only where it can be sent.
            fn statuses() -> &'static [StatusCode] {
                &[StatusCode::BAD_REQUEST, StatusCode::UNPROCESSABLE_ENTITY]
            }
        }

        $(#[cfg($cfg)])?
        rejection_response!(
            $name,
            $origin,
            declares: &[StatusCode::BAD_REQUEST],
            errors: StatusCode::BAD_REQUEST => false
        );
    };
    ($($rest:tt)*) => {
        parameter_rejection!(@[] $($rest)*);
    };
}

parameter_rejection! {
    subject: "parameter",
    noun: "path parameter",
    origin: ProblemOrigin::PathParameter,
    /// A path parameter did not match its declared schema.
    #[derive(Debug, thiserror::Error)]
    #[non_exhaustive]
    pub enum PathRejection {
        /// The parameter could not be decoded. Produces 400.
        #[error("path parameter `{name}` is not valid")]
        Invalid,

        /// The parameter decoded as a value that breaks a bound its schema
        /// declares. Produces 400, or 422 where its problem is
        /// [`unprocessable`](ConstraintProblem::unprocessable).
        ///
        /// Raised by a derived `PathParams` for a field's `#[schema(...)]` bound or
        /// its type's, and by one path value for its type's. 400 rather than 422
        /// by default, as for a query parameter: a
        /// path is part of the request's target, not its content.
        #[error("path parameter `{name}` does not satisfy its schema")]
        Schema,
    }
}

parameter_rejection! {
    subject: "parameter",
    noun: "query parameter",
    origin: ProblemOrigin::QueryParameter,
    /// A query parameter was missing or malformed.
    #[derive(Debug, thiserror::Error)]
    #[non_exhaustive]
    pub enum QueryRejection {
        /// The parameter was absent or could not be decoded. Produces 400.
        #[error("query parameter `{name}` is not valid")]
        Invalid,

        /// The parameter decoded as a value that breaks a bound its schema
        /// declares. Produces 400, or 422 where its problem is
        /// [`unprocessable`](ConstraintProblem::unprocessable).
        ///
        /// Raised by
        /// [`QueryString`](crate::extract::params::querystring::QueryString), and
        /// by [`Query`](crate::extract::params::query::Query) over a derived
        /// `QueryParams` for a field's `#[schema(...)]` bound or its type's.
        /// 400 rather than 422 by default, since RFC 9110's 422 is about the
        /// request's content and a query string is part of its target.
        #[error("query parameter `{name}` does not satisfy its schema")]
        Schema,
    }
}

parameter_rejection! {
    subject: "header",
    noun: "header",
    origin: ProblemOrigin::HeaderField,
    /// A header was missing or malformed.
    #[derive(Debug, thiserror::Error)]
    #[non_exhaustive]
    pub enum HeaderRejection {
        /// The header was absent or could not be decoded. Produces 400.
        #[error("header `{name}` is not valid")]
        Invalid,

        /// The header decoded as a value that breaks a bound its schema
        /// declares. Produces 400, or 422 where its problem is
        /// [`unprocessable`](ConstraintProblem::unprocessable).
        ///
        /// Raised by a derived `HeaderParams` for a field's `#[schema(...)]` bound
        /// or its type's. 400 rather than 422 by default, since RFC 9110's 422 is
        /// about the request's content and a header field is not part of it.
        #[error("header `{name}` does not satisfy its schema")]
        Schema,
    }
}

parameter_rejection! {
    #[cfg(feature = "cookie")]
    subject: "cookie",
    noun: "cookie",
    origin: ProblemOrigin::CookieValue,
    /// A cookie was missing or malformed.
    #[derive(Debug, thiserror::Error)]
    #[non_exhaustive]
    pub enum CookieRejection {
        /// The cookie was absent or could not be decoded. Produces 400.
        #[error("cookie `{name}` is not valid")]
        Invalid,

        /// The cookie decoded as a value that breaks a bound its schema
        /// declares. Produces 400, or 422 where its problem is
        /// [`unprocessable`](ConstraintProblem::unprocessable).
        ///
        /// Raised by a derived `CookieParams` for a field's `#[schema(...)]` bound
        /// or its type's. 400 rather than 422 by default, since a cookie travels in
        /// a header field rather than the request's content.
        #[error("cookie `{name}` does not satisfy its schema")]
        Schema,
    }
}

/// The request body could not be turned into the handler's argument.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BodyRejection {
    /// The body was syntactically invalid. Produces 400.
    #[error("the request body could not be parsed")]
    Syntax {
        /// What was wrong with it.
        detail: String,
    },

    /// The body parsed but violated its schema. Produces 422.
    ///
    /// Kept apart from [`Syntax`](BodyRejection::Syntax): only a syntax error
    /// indicates a bug in the client's serializer.
    #[error("the request body does not satisfy its schema")]
    Schema {
        /// The failures, keyed by JSON Pointer into the body.
        failures: BTreeMap<String, String>,

        /// The problem this rejection answers with, or an `about:blank` one
        /// when `None`.
        ///
        /// A bound the body's type declares and the decoded body broke carries
        /// that type's
        /// [`CONSTRAINT_PROBLEM`](crate::schema::Schema::CONSTRAINT_PROBLEM). A
        /// body that did not decode into the type at all carries `None`: no
        /// schema was consulted.
        problem: Option<ConstraintProblem>,
    },

    /// The `Content-Type` was absent or unsupported. Produces 415.
    #[error("unsupported media type")]
    UnsupportedMediaType {
        /// What the client sent, if anything.
        received: Option<String>,
    },

    /// The body is still under a content coding: `Content-Encoding` names one
    /// besides `identity`. Produces 415.
    ///
    /// `Decompression` removes the field once it decodes, so a coding a body
    /// extractor still sees is one nothing on its operation decoded (RFC 9110
    /// sections 8.4 and 15.5.16).
    #[error("the request body's content coding was not decoded")]
    UnsupportedCoding {
        /// The `Content-Encoding` the client sent, its fields joined by `, `.
        received: String,
    },

    /// The body exceeded the limit its operation reads it under. Produces 413.
    ///
    /// Every extractor that holds a body in memory caps it, at
    /// [`DEFAULT_LIMIT`](crate::extract::body::limit::DEFAULT_LIMIT) unless a
    /// [`BodySize`](crate::middleware::limits::body_size::BodySize) covering
    /// the operation names another.
    #[error("the request body is too large")]
    TooLarge {
        /// The limit it exceeded, in bytes.
        limit: u64,
    },

    /// The client stopped sending the body part-way: a read failed with
    /// [`BodyStalled`](crate::http::body::BodyStalled). Produces 408.
    ///
    /// Answered through the router like every other rejection, so it keeps
    /// what the interceptors add; the server then adds `Connection: close`
    /// over HTTP/1 (RFC 9110 §15.5.9). Exists only with the `server` feature,
    /// the one thing that makes a body stall. The router, not this type's
    /// [`Responses`], declares the 408, on each operation a body extractor
    /// reads, as [`Router::declare_body_stall`](crate::Router::declare_body_stall)
    /// says.
    #[cfg(feature = "server")]
    #[error("the request body stalled")]
    Stalled {
        /// How long the read waited for a frame.
        after: Duration,
    },
}

impl BodyRejection {
    /// The status this rejection produces.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            #[cfg(feature = "server")]
            Self::Stalled { .. } => StatusCode::REQUEST_TIMEOUT,
            Self::Syntax { .. } => StatusCode::BAD_REQUEST,
            Self::Schema { .. } => StatusCode::UNPROCESSABLE_ENTITY,
            Self::UnsupportedMediaType { .. } | Self::UnsupportedCoding { .. } => {
                StatusCode::UNSUPPORTED_MEDIA_TYPE
            }
            Self::TooLarge { .. } => StatusCode::PAYLOAD_TOO_LARGE,
        }
    }

    /// The 422 for one decoding failure, keyed at `pointer`; the empty pointer
    /// for a decoder that names no location. `about:blank`, since no bound
    /// was consulted.
    pub(crate) fn schema_at(pointer: String, detail: String) -> Self {
        Self::Schema {
            failures: BTreeMap::from([(pointer, detail)]),
            problem: None,
        }
    }

    /// What a body read that failed part-way rejects with: the 408 where the
    /// failure is a `BodyStalled`, however deep a reader wrapped it, and a
    /// 400 for any other transport failure.
    pub(crate) fn read_failed(error: &(dyn std::error::Error + 'static)) -> Self {
        #[cfg(feature = "server")]
        if let Some(stalled) = crate::http::body::BodyStalled::find(error) {
            return Self::Stalled {
                after: stalled.after,
            };
        }
        Self::Syntax {
            detail: error.to_string(),
        }
    }
}

impl IntoProblem for BodyRejection {
    fn into_problem(self) -> Problem {
        let problem = Problem::new(self.status());
        let summary = self.to_string();

        match self {
            Self::Syntax { detail } => problem.with_detail(format!("{summary}: {detail}")),

            Self::Schema {
                failures,
                problem: named,
            } => schema_problem(problem.status, named, summary, "the request body", failures),

            Self::UnsupportedMediaType { received } => problem.with_detail(received.map_or_else(
                || format!("{summary}: the request declared no `Content-Type`"),
                |received| format!("{summary}: `{received}`"),
            )),

            Self::UnsupportedCoding { received } => problem.with_detail(format!(
                "{summary}: `{received}`; send the body without a content coding"
            )),

            // Matches `BodySizeExceeded`, so both caps read as one refusal.
            Self::TooLarge { limit } => {
                problem.with_detail(format!("the request body exceeds {limit} bytes"))
            }

            #[cfg(feature = "server")]
            Self::Stalled { after } => {
                problem.with_detail(format!("the request body sent nothing for {after:?}"))
            }
        }
    }

    fn statuses() -> &'static [StatusCode] {
        &[
            StatusCode::BAD_REQUEST,
            #[cfg(feature = "server")]
            StatusCode::REQUEST_TIMEOUT,
            StatusCode::PAYLOAD_TOO_LARGE,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            StatusCode::UNPROCESSABLE_ENTITY,
        ]
    }
}

/// The problem, and on the 415 for a media type the marker a `QUERY`
/// operation's terminal reads to add the `Accept-Query` naming its types.
impl IntoResponse for BodyRejection {
    fn into_response(self) -> crate::http::Response {
        #[cfg(feature = "openapi32")]
        if matches!(self, Self::UnsupportedMediaType { .. }) {
            let mut response = IntoProblem::into_problem(self).into_response();
            response.extensions_mut().insert(MediaTypeRefused);
            return response;
        }

        IntoProblem::into_problem(self).into_response()
    }

    fn __into_response_for(self, request: &Parts) -> crate::http::Response {
        #[cfg(feature = "openapi32")]
        let refused = matches!(self, Self::UnsupportedMediaType { .. });

        served_response(
            IntoProblem::into_problem(self),
            ProblemOrigin::Content,
            Head::from(request),
            |response| {
                #[cfg(feature = "openapi32")]
                if refused {
                    response.extensions_mut().insert(MediaTypeRefused);
                }
                #[cfg(not(feature = "openapi32"))]
                let _ = response;
            },
        )
    }
}

impl BodyRejection {
    /// What its [`Responses`] declares: every status but
    /// [`Stalled`](Self::Stalled)'s 408, which the router declares once every
    /// other contributor to the operation is described.
    const DECLARED: &[StatusCode] = &[
        StatusCode::BAD_REQUEST,
        StatusCode::PAYLOAD_TOO_LARGE,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        StatusCode::UNPROCESSABLE_ENTITY,
    ];

    /// [`DECLARED`](Self::DECLARED) but the 413, where an interceptor setting
    /// the body limit answers it instead for an extractor whose every 413 is
    /// that limit's: it reads under the limit, and the interceptor hands on no
    /// body past it.
    const DECLARED_UNDER_LIMIT: &[StatusCode] = &[
        StatusCode::BAD_REQUEST,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        StatusCode::UNPROCESSABLE_ENTITY,
    ];

    /// The 408 a stalled body is answered with, as the router declares it on
    /// an operation a body extractor reads.
    #[cfg(feature = "server")]
    pub(crate) fn stalled_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        problem_responses(
            registry,
            ProblemOrigin::Content,
            &[StatusCode::REQUEST_TIMEOUT],
            None,
            true,
        )
    }
}

/// Every status [`IntoProblem::statuses`] lists but the 408: whether a body
/// can stall is the server's setting, so the router declares it, as
/// `Router::declare_body_stall` (with `server`) says.
impl Responses for BodyRejection {
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        problem_responses(
            registry,
            ProblemOrigin::Content,
            Self::DECLARED,
            Some((StatusCode::UNPROCESSABLE_ENTITY, true)),
            false,
        )
    }

    fn __served_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        problem_responses(
            registry,
            ProblemOrigin::Content,
            Self::DECLARED,
            Some((StatusCode::UNPROCESSABLE_ENTITY, true)),
            true,
        )
    }

    fn __served_responses_under_limit(registry: &mut Registry) -> kynos_openapi::Responses {
        problem_responses(
            registry,
            ProblemOrigin::Content,
            Self::DECLARED_UNDER_LIMIT,
            Some((StatusCode::UNPROCESSABLE_ENTITY, true)),
            true,
        )
    }
}

/// Marks the 415 a body extractor raises for a media type it does not read,
/// as against one for a content coding (RFC 9110 section 15.5.16), so only
/// the first gains `Accept-Query` (RFC 10008 section 2.1).
///
/// Taken off the response by the `QUERY` operation's terminal that reads it;
/// elsewhere it rides along unread.
#[cfg(feature = "openapi32")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct MediaTypeRefused;

/// No offered representation satisfied the request's `Accept`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NegotiationRejection {
    /// The `Accept` header could not be parsed. Produces 400.
    #[error("header `Accept` is not valid")]
    MalformedAccept {
        /// What was wrong with it.
        detail: String,
    },

    /// The header parsed, but nothing offered matched it. Produces 406.
    #[error("no acceptable representation")]
    NotAcceptable,
}

impl NegotiationRejection {
    /// The status this rejection produces.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::MalformedAccept { .. } => StatusCode::BAD_REQUEST,
            Self::NotAcceptable => StatusCode::NOT_ACCEPTABLE,
        }
    }
}

impl IntoProblem for NegotiationRejection {
    fn into_problem(self) -> Problem {
        let problem = Problem::new(self.status());
        let summary = self.to_string();

        match self {
            Self::MalformedAccept { detail } => problem.with_detail(format!("{summary}: {detail}")),
            Self::NotAcceptable => problem.with_detail(summary),
        }
    }

    fn statuses() -> &'static [StatusCode] {
        &[StatusCode::BAD_REQUEST, StatusCode::NOT_ACCEPTABLE]
    }
}

rejection_response!(NegotiationRejection, ProblemOrigin::Negotiation);

/// No requested byte range is satisfiable.
///
/// RFC 9110 section 14.2 answers every other unusable `Range` by ignoring it,
/// so [`Range<T>`](crate::response::range::Range) is an infallible extractor
/// and this is raised by [`Range::apply`](crate::response::range::Range::apply).
#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum RangeRejection {
    /// The field was understood and no spec in it is satisfiable. Produces 416.
    #[error("no requested range is satisfiable")]
    NotSatisfiable {
        /// The length of the selected representation, which RFC 9110 section
        /// 15.5.17 asks a 416 to state.
        complete_length: u64,
    },
}

impl RangeRejection {
    /// The status this rejection produces.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::NotSatisfiable { .. } => StatusCode::RANGE_NOT_SATISFIABLE,
        }
    }

    /// The `Content-Range` this rejection sends.
    #[must_use]
    pub fn content_range(&self) -> crate::response::range::headers::ContentRange {
        match *self {
            Self::NotSatisfiable { complete_length } => {
                crate::response::range::headers::ContentRange::Unsatisfied { complete_length }
            }
        }
    }
}

impl IntoProblem for RangeRejection {
    fn into_problem(self) -> Problem {
        // The complete length lives in `Content-Range` alone (RFC 9110), not
        // repeated in the body.
        Problem::new(self.status()).with_detail(self.to_string())
    }

    fn statuses() -> &'static [StatusCode] {
        &[StatusCode::RANGE_NOT_SATISFIABLE]
    }
}

/// Adds the `Content-Range` RFC 9110 section 15.5.17 asks a 416 to carry,
/// which `rejection_response!` cannot produce.
impl IntoResponse for RangeRejection {
    fn into_response(self) -> crate::http::Response {
        let field = self.content_range();
        let mut response = IntoProblem::into_problem(self).into_response();
        crate::response::headers::write_or_refuse(&mut response, &field);
        response
    }
}

#[cfg(feature = "assets")]
impl RangeRejection {
    /// The 416 an asset endpoint answers the request whose head is `head`
    /// with: carrying the members the router installs, and the
    /// `Content-Range` [`into_response`](IntoResponse::into_response) writes.
    ///
    /// Declared by [`served_responses`](Self::served_responses). A handler
    /// returns its rejection with no request in reach, so it renders through
    /// `into_response` and declares through `responses`.
    pub(crate) fn served_for(self, head: Head<'_>) -> crate::http::Response {
        let field = self.content_range();
        served_response(
            IntoProblem::into_problem(self),
            ProblemOrigin::ByteRange,
            head,
            |response| crate::response::headers::write_or_refuse(response, &field),
        )
    }

    /// The 416 [`served_for`](Self::served_for) answers with, declaring the
    /// members the router installs.
    pub(crate) fn served_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        range_responses(registry, true)
    }
}

/// The 416, carrying the field it sends.
///
/// Declared through the handler's return type rather than by `Range<T>`, so
/// only operations that call [`Range::apply`](crate::response::range::Range::apply)
/// advertise it.
impl Responses for RangeRejection {
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        range_responses(registry, false)
    }
}

/// [`RangeRejection`]'s 416 with its `Content-Range`, declaring the members the
/// router installs where `served`.
fn range_responses(registry: &mut Registry, served: bool) -> kynos_openapi::Responses {
    let mut responses = problem_responses(
        registry,
        ProblemOrigin::ByteRange,
        <RangeRejection as IntoProblem>::statuses(),
        None,
        served,
    );

    let unsatisfiable = StatusCode::RANGE_NOT_SATISFIABLE.as_u16().to_string();
    if let Some(kynos_openapi::RefOr::Item(response)) = responses.responses.get_mut(&unsatisfiable)
    {
        response.headers.insert(
            "Content-Range".to_owned(),
            kynos_openapi::RefOr::Item(
                crate::response::range::headers::ContentRange::unsatisfied_header(),
            ),
        );
    }

    responses
}

/// The connection has no IP peer for
/// [`ConnectInfo`](crate::extract::connection::ConnectInfo) to report.
///
/// A deployment fault rather than a client's: the handler assumed IP and was
/// served over another transport, such as a Unix domain socket. Read
/// [`Connection::peer`](crate::extract::connection::Connection::peer) where
/// either can arrive.
#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConnectInfoRejection {
    /// The connection arrived over a transport with no IP address. Produces
    /// 500.
    #[error("the connection has no IP peer address")]
    NotIp,
}

impl ConnectInfoRejection {
    /// The status this rejection produces.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::NotIp => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoProblem for ConnectInfoRejection {
    fn into_problem(self) -> Problem {
        Problem::new(self.status()).with_detail(self.to_string())
    }

    fn statuses() -> &'static [StatusCode] {
        &[StatusCode::INTERNAL_SERVER_ERROR]
    }
}

rejection_response!(ConnectInfoRejection, ProblemOrigin::Transport);

/// A credential was absent, invalid, or insufficient, or could not be checked.
///
/// The only rejection carrying 401 or 403, which is what keeps an endpoint with
/// no [`Auth`](crate::security::auth::Auth) argument from advertising a
/// challenge it will never send. Its 503 is declared only by a guard whose
/// scheme opts in through
/// [`SecurityScheme::MAY_BE_UNAVAILABLE`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AuthRejection {
    /// Credentials were absent or invalid. Produces 401.
    #[error("authentication is required")]
    Unauthenticated {
        /// The `WWW-Authenticate` challenge this 401 sends, if the scheme has
        /// one.
        ///
        /// An [`Authenticator`](crate::security::Authenticator) leaves this
        /// `None` — use [`AuthRejection::unauthenticated`] — and a guard sends
        /// [`SecurityScheme::challenge`] on every 401 it answers, whatever
        /// this holds, so the wire and the description carry the same string.
        challenge: Option<&'static str>,
    },

    /// Credentials were valid but insufficient. Produces 403.
    #[error("access is not permitted")]
    Forbidden {
        /// The problem `type` this 403 carries, or `about:blank` when `None`.
        ///
        /// Set it with [`AuthRejection::forbidden_as`] and leave it unset with
        /// [`AuthRejection::forbidden`].
        type_uri: Option<&'static str>,

        /// The `WWW-Authenticate` challenge this 403 sends, if it refused a
        /// scope and the scheme has a challenge for that.
        ///
        /// An [`Authenticator`](crate::security::Authenticator) leaves this
        /// `None`, as both constructors do, and a guard replaces what it
        /// sends: a refusal from
        /// [`Authorizer::authorize`](crate::security::Authorizer::authorize)
        /// carries [`SecurityScheme::insufficient_scope_challenge`], and one
        /// from
        /// [`Authenticator::authenticate`](crate::security::Authenticator::authenticate)
        /// carries none, so the wire and the description carry the same string.
        challenge: Option<&'static str>,
    },

    /// What a credential is checked against could not be reached. Produces
    /// 503.
    ///
    /// Says nothing about the credential, so a client keeps it and retries
    /// rather than discarding it as it would on a 401. Built only through
    /// [`AuthRejection::unavailable`], which a scheme that has not opted in
    /// through [`SecurityScheme::MAY_BE_UNAVAILABLE`]
    /// refuses at build time, so only an operation declaring the 503 can send
    /// it.
    #[error("authentication is temporarily unavailable")]
    #[non_exhaustive]
    Unavailable {
        /// How long the client should wait before retrying, sent as
        /// `Retry-After` in whole seconds, rounded up (RFC 9110 section
        /// 10.2.3). Set it with [`AuthRejection::with_retry_after`].
        retry_after: Option<Duration>,
    },
}

impl AuthRejection {
    /// A 401 whose challenge has not been filled in yet.
    ///
    /// What an [`Authenticator`](crate::security::Authenticator) returns: a
    /// verifier knows the credential was unacceptable, and the scheme knows
    /// what to ask for instead.
    #[must_use]
    pub const fn unauthenticated() -> Self {
        Self::Unauthenticated { challenge: None }
    }

    /// A 403 whose type is `about:blank`.
    ///
    /// What an [`Authenticator`](crate::security::Authenticator) returns when
    /// the refusal has no name of its own.
    #[must_use]
    pub const fn forbidden() -> Self {
        Self::Forbidden {
            type_uri: None,
            challenge: None,
        }
    }

    /// A 403 carrying the problem type the authorizer chose for it.
    ///
    /// The URI is the type RFC 9457 section 3.1.1 defines; the title stays the
    /// status code's reason phrase (an application wanting its own title has
    /// `#[derive(ApiError)]`).
    ///
    /// The description publishes the URI only when a
    /// [`Scoped<S, R>`](crate::security::auth::Scoped) argument's `R` names the
    /// same one as its
    /// [`FORBIDDEN_TYPE`](crate::security::auth::Scopes::FORBIDDEN_TYPE).
    /// Anywhere else — an `R` naming none, or an
    /// [`Auth<S>`](crate::security::auth::Auth) or
    /// [`MaybeAuth<S>`](crate::security::auth::MaybeAuth) argument — the
    /// declared 403 stays the shared `Problem` component.
    ///
    /// The URI is not validated and reaches the client verbatim, so it should
    /// name a class of refusal rather than a fact about the caller, and be
    /// absolute (RFC 9457 section 3.1.1). `&'static str` keeps a URI assembled
    /// from the request out; a `const` refusal is the ordinary case.
    ///
    /// ```
    /// use kynos::{error::rejection::AuthRejection, http::StatusCode};
    ///
    /// const SUSPENDED: AuthRejection =
    ///     AuthRejection::forbidden_as("https://errors.example.com/account-suspended");
    ///
    /// assert_eq!(SUSPENDED.status(), StatusCode::FORBIDDEN);
    /// ```
    #[must_use]
    pub const fn forbidden_as(type_uri: &'static str) -> Self {
        Self::Forbidden {
            type_uri: Some(type_uri),
            challenge: None,
        }
    }

    /// A 503: the credential store scheme `S` checks against is unreachable.
    ///
    /// What an [`Authenticator`](crate::security::Authenticator) returns when
    /// it cannot tell whether the credential is valid — a session table whose
    /// database is down, an introspection endpoint timing out. Answering 401
    /// instead would tell a browser to sign its user out over a transient
    /// outage.
    ///
    /// `S` is the scheme the authenticator checks, and it must opt in with
    /// [`SecurityScheme::MAY_BE_UNAVAILABLE`]
    /// (`#[security(unavailable)]` on a derived one), which is what declares
    /// the 503 on every operation it guards. The 503 is declared only there:
    /// returned from a handler or custom guard on an operation no guard over
    /// `S` covers, it is a status the description does not name. Naming a
    /// scheme that has not opted in fails the build:
    ///
    /// ```
    /// # #[cfg(feature = "macros")]
    /// # {
    /// use kynos::{SecurityScheme, error::rejection::AuthRejection, http::StatusCode};
    ///
    /// #[derive(SecurityScheme)]
    /// #[security(api_key(in = "cookie", name = "session"), unavailable)]
    /// struct Session;
    ///
    /// let down = AuthRejection::unavailable::<Session>()
    ///     .with_retry_after(std::time::Duration::from_secs(5));
    /// assert_eq!(down.status(), StatusCode::SERVICE_UNAVAILABLE);
    /// # }
    /// ```
    ///
    /// ```compile_fail,E0080
    /// use kynos::{error::rejection::AuthRejection, security::schemes::Bearer};
    ///
    /// let _ = AuthRejection::unavailable::<Bearer>();
    /// ```
    #[must_use]
    pub const fn unavailable<S: SecurityScheme>() -> Self {
        const {
            assert!(
                S::MAY_BE_UNAVAILABLE,
                "this scheme does not declare a 503: set `SecurityScheme::MAY_BE_UNAVAILABLE`, \
                 or `#[security(unavailable)]` on a derived scheme"
            );
        }
        Self::Unavailable { retry_after: None }
    }

    /// Sets the `Retry-After` a 503 sends, leaving a 401 or a 403 alone.
    ///
    /// RFC 9110 section 10.2.3 lets a 503 say how long the outage is expected
    /// to last; the delay is sent in whole seconds, rounded up, so a
    /// sub-second wait is never sent as `0`.
    #[must_use]
    pub const fn with_retry_after(self, delay: Duration) -> Self {
        match self {
            Self::Unavailable { .. } => Self::Unavailable {
                retry_after: Some(delay),
            },
            other => other,
        }
    }

    /// The `Retry-After` delay a 503 sends, if any; `None` on a 401 or a 403.
    #[must_use]
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Unavailable { retry_after } => *retry_after,
            Self::Unauthenticated { .. } | Self::Forbidden { .. } => None,
        }
    }

    /// The status this rejection produces.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Unauthenticated { .. } => StatusCode::UNAUTHORIZED,
            Self::Forbidden { .. } => StatusCode::FORBIDDEN,
            Self::Unavailable { .. } => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    /// The `WWW-Authenticate` challenge this rejection sends, if any.
    ///
    /// A 401's is the scheme's
    /// [`challenge`](crate::security::SecurityScheme::challenge), which RFC
    /// 9110 section 11.6.1 requires. A 403's is `None` unless it refused a
    /// scope under a scheme with an
    /// [`insufficient_scope_challenge`](crate::security::SecurityScheme::insufficient_scope_challenge):
    /// RFC 6750 section 3 asks a bearer token's resource server for one when
    /// the token does not enable access, and section 3.1 names
    /// `insufficient_scope` for exactly this 403. Any other 403 sends none,
    /// since repeating an already-valid credential would not change the answer.
    #[must_use]
    pub fn challenge(&self) -> Option<&'static str> {
        match self {
            Self::Unauthenticated { challenge } | Self::Forbidden { challenge, .. } => *challenge,
            // An outage asks nothing of the credential.
            Self::Unavailable { .. } => None,
        }
    }

    /// Sets the challenge a 401 carries, leaving a 403 or a 503 alone.
    ///
    /// Replaces any challenge already set. For a hand-written extractor
    /// refusing with this type; a guard writes its scheme's challenge onto the
    /// response instead, whatever this holds.
    #[must_use]
    pub fn with_challenge(self, challenge: Option<&'static str>) -> Self {
        match self {
            Self::Unauthenticated { .. } => Self::Unauthenticated { challenge },
            other @ (Self::Forbidden { .. } | Self::Unavailable { .. }) => other,
        }
    }
}

impl IntoProblem for AuthRejection {
    fn into_problem(self) -> Problem {
        // Never say which check refused; the challenge travels in a header.
        let status = self.status();
        let detail = self.to_string();

        match self {
            // The title is the reason phrase `Problem::new` would give.
            Self::Forbidden {
                type_uri: Some(type_uri),
                ..
            } => Problem::of_type(status, type_uri, "Forbidden"),
            Self::Forbidden { type_uri: None, .. }
            | Self::Unauthenticated { .. }
            | Self::Unavailable { .. } => Problem::new(status),
        }
        .with_detail(detail)
    }

    fn statuses() -> &'static [StatusCode] {
        &[
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::SERVICE_UNAVAILABLE,
        ]
    }
}

/// Adds the `WWW-Authenticate` field RFC 9110 section 15.5.2 requires on a
/// 401, and RFC 6750 section 3.1 asks of a bearer token's scope refusal, from
/// the challenge the rejection carries; and a 503's `Retry-After`.
impl IntoResponse for AuthRejection {
    fn into_response(self) -> crate::http::Response {
        let fields = AuthFields::of(&self);
        let mut response = IntoProblem::into_problem(self).into_response();
        fields.write(&mut response);
        response
    }

    fn __into_response_for(self, request: &Parts) -> crate::http::Response {
        let fields = AuthFields::of(&self);
        served_response(
            IntoProblem::into_problem(self),
            ProblemOrigin::Authentication,
            Head::from(request),
            |response| fields.write(response),
        )
    }
}

/// What an application's
/// [`Authenticator::Error`](crate::security::Authenticator::Error) holds in a
/// transparent variant, so `?` carries a guard's 401 into it. Held by name, as
/// it has no `ShortCircuit`: no interceptor answers a challenge.
///
/// Its statuses are the ones its `Responses` declares, the 401 and the 403;
/// the 503 is declared by the guard whose scheme opts in to it.
///
/// Under a guard it declares what the guard declares for it, its 403 narrowed
/// to the scope set's [`Scopes::FORBIDDEN_TYPE`](crate::security::auth::Scopes::FORBIDDEN_TYPE)
/// or left out where no scheme forbids: the wide 403 of its own `Responses`
/// would win the union and erase that narrowing.
impl crate::__private::problem::HeldError for AuthRejection {
    const STATUSES: &'static [u16] = &[401, 403];

    #[inline]
    fn into_problem(self) -> Problem {
        IntoProblem::into_problem(self)
    }

    #[inline]
    fn into_response(self) -> crate::http::Response {
        IntoResponse::into_response(self)
    }

    #[inline]
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        match registry.held_auth() {
            Some(declared) => declared.clone(),
            None => <Self as Responses>::responses(registry),
        }
    }
}

/// The fields an [`AuthRejection`] sends beside its problem.
struct AuthFields {
    challenge: Option<&'static str>,
    retry_after: Option<Duration>,
}

impl AuthFields {
    fn of(rejection: &AuthRejection) -> Self {
        Self {
            challenge: rejection.challenge(),
            retry_after: rejection.retry_after(),
        }
    }

    fn write(self, response: &mut crate::http::Response) {
        if let Some(delay) = self.retry_after {
            set_retry_after(response, delay);
        }

        // `from_str` refuses a challenge that would splice a header; it is then
        // dropped rather than panicking, as `Auth`'s description also does.
        if let Some(value) = self
            .challenge
            .and_then(|challenge| HeaderValue::from_str(challenge).ok())
        {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
    }
}

/// [`AuthRejection`]'s statuses: the 401 narrowed to `about:blank`, the 403 to
/// `named` (from [`Scopes::FORBIDDEN_TYPE`](crate::security::auth::Scopes::FORBIDDEN_TYPE))
/// as well, or left wide when `None`, and only where `forbids`,
/// [`SecurityScheme::FORBIDS`] of a scheme the guard names, says one can be
/// sent; and the 503 only where `unavailable`,
/// [`SecurityScheme::MAY_BE_UNAVAILABLE`] of a scheme the guard names, says
/// one can be sent. `served` declares the members the router installs on each
/// narrowed one, as a guard's or an argument's refusal carries them.
pub(crate) fn auth_responses(
    registry: &mut Registry,
    named: Option<&'static str>,
    forbids: bool,
    unavailable: bool,
    served: bool,
) -> kynos_openapi::Responses {
    <AuthRejection as IntoProblem>::statuses().iter().fold(
        kynos_openapi::Responses::new(),
        |responses, status| {
            let declared = match *status {
                StatusCode::FORBIDDEN if !forbids => return responses,
                StatusCode::FORBIDDEN => forbidden(registry, *status, named, served),
                StatusCode::SERVICE_UNAVAILABLE if !unavailable => return responses,
                StatusCode::SERVICE_UNAVAILABLE => narrowed_problem(
                    registry,
                    ProblemOrigin::Authentication,
                    *status,
                    &[],
                    served,
                )
                .with_header("Retry-After", retry_after_header()),
                _ => narrowed_problem(
                    registry,
                    ProblemOrigin::Authentication,
                    *status,
                    &[],
                    served,
                ),
            };

            responses.with(status.as_u16(), declared)
        },
    )
}

/// The 403 a guard declares: a choice of two types where the scope set named
/// one, and the shared component where it did not.
///
/// Never the named URI alone: [`AuthRejection::forbidden`] stays available to
/// every authorizer, so both bodies are observable. Naming none leaves the
/// shared component, since the authorizer may then send any URI. The wide
/// component already admits whatever members the router installs, so only a
/// narrowed 403 declares them.
fn forbidden(
    registry: &mut Registry,
    status: StatusCode,
    named: Option<&'static str>,
    served: bool,
) -> kynos_openapi::Response {
    let Some(named) = named else {
        return problem_response(registry, crate::http::describe_code(status.as_u16()));
    };

    let problem = registry.resolve::<Problem>();
    // The policy names the type of the `about:blank` branch, never the one
    // the scope set names.
    let (uri, title) = declared_identity(registry, ProblemOrigin::Authentication, status, served);
    let members = with_installed(registry, &[], served);

    narrowed_response(
        &problem,
        status.as_u16(),
        &[(uri, title, &members), (Some(named), None, &members)],
    )
}

/// How a guard refused: the error its authenticator or authorizer failed
/// with, or the 401 the guard answers itself, together with the
/// `WWW-Authenticate` challenge the guard owes on it.
///
/// `E` is the [`Authenticator::Error`](crate::security::Authenticator::Error)
/// of the schemes the guard names: [`AuthRejection`], unless the application
/// chose its own. It renders as `E` does, with the guard's challenge written
/// over whatever `E` sent: [`SecurityScheme::challenge`] on every 401, as RFC
/// 9110 section 15.5.2 requires, and on a 403 the scheme's
/// [`insufficient_scope_challenge`](SecurityScheme::insufficient_scope_challenge)
/// where [`Authorizer::authorize`](crate::security::Authorizer::authorize)
/// refused a scope, or none where the credential itself was declined. Every
/// other status is left as `E` wrote it. Only a guard constructs one.
#[derive(Debug)]
pub struct GuardRejection<E = AuthRejection> {
    error: E,
    /// What a 401 sends.
    challenge: Option<&'static str>,
    /// What a 403 sends.
    scope_challenge: Option<&'static str>,
}

impl<E> GuardRejection<E> {
    /// A refusal with `error`, owing no challenge yet.
    pub(crate) const fn new(error: E) -> Self {
        Self {
            error,
            challenge: None,
            scope_challenge: None,
        }
    }

    /// Sets the challenge a 401 sends, replacing any already set.
    #[must_use]
    pub(crate) fn with_challenge(mut self, challenge: Option<&'static str>) -> Self {
        self.challenge = challenge;
        self
    }

    /// Sets the challenge a 403 sends, replacing any already set.
    #[must_use]
    pub(crate) fn with_scope_challenge(mut self, challenge: Option<&'static str>) -> Self {
        self.scope_challenge = challenge;
        self
    }

    /// The error the guard refused with.
    #[must_use]
    pub const fn error(&self) -> &E {
        &self.error
    }

    /// The error the guard refused with, without the challenge it owes.
    #[must_use]
    pub fn into_inner(self) -> E {
        self.error
    }
}

impl<E: From<AuthRejection>> GuardRejection<E> {
    /// The guard's own 401, for a credential it found absent, as `E` renders
    /// one.
    pub(crate) fn unauthenticated() -> Self {
        Self::new(E::from(AuthRejection::unauthenticated()))
    }
}

/// Writes the challenge `response`'s status owes, replacing any its error
/// wrote: `challenge` on a 401, `scope_challenge` on a 403, and nothing on any
/// other status.
fn owe_challenge(
    response: &mut crate::http::Response,
    challenge: Option<&'static str>,
    scope_challenge: Option<&'static str>,
) {
    let owed = match response.status() {
        StatusCode::UNAUTHORIZED => challenge,
        StatusCode::FORBIDDEN => scope_challenge,
        _ => return,
    };

    let headers = response.headers_mut();
    // `from_str` refuses a challenge that would splice a header, as
    // `AuthFields::write` does. `insert` already drops every value the error
    // wrote, so only a status owing none, or owing one `from_str` refuses,
    // removes them, saving the 401 a probe.
    match owed.and_then(|challenge| HeaderValue::from_str(challenge).ok()) {
        Some(value) => {
            headers.insert(header::WWW_AUTHENTICATE, value);
        }
        None => {
            headers.remove(header::WWW_AUTHENTICATE);
        }
    }
}

impl<E: std::fmt::Display> std::fmt::Display for GuardRejection<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.error, f)
    }
}

/// No `source`: `Display` is already the wrapped error's sentence.
impl<E: std::error::Error> std::error::Error for GuardRejection<E> {}

/// `E`'s response, carrying the challenge the guard owes on its status.
impl<E: IntoResponse> IntoResponse for GuardRejection<E> {
    fn into_response(self) -> crate::http::Response {
        let mut response = self.error.into_response();
        owe_challenge(&mut response, self.challenge, self.scope_challenge);
        response
    }

    fn __into_response_for(self, request: &Parts) -> crate::http::Response {
        let mut response = self.error.__into_response_for(request);
        owe_challenge(&mut response, self.challenge, self.scope_challenge);
        response
    }
}

/// `E`'s, as `E` declares them. A guard declares its refusals from its schemes
/// instead, joining `E`'s where `E` is the application's own.
impl<E: Responses> Responses for GuardRejection<E> {
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        E::responses(registry)
    }

    fn __served_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        E::__served_responses(registry)
    }
}

/// What a guard whose schemes fail with `E` declares beside `refusals`, its
/// own [`auth_responses`]: nothing for [`AuthRejection`], whose statuses
/// `refusals` declares as far as the schemes allow, and every response `E`
/// declares for the application's own error, whose statuses no scheme
/// constrains.
///
/// An `AuthRejection` `E` holds declares `refusals` there, so the guard's
/// narrowing survives the union rather than losing to its wide 403.
pub(crate) fn guard_error_responses<E: Responses + 'static>(
    registry: &mut Registry,
    refusals: &kynos_openapi::Responses,
) -> kynos_openapi::Responses {
    if std::any::TypeId::of::<E>() == std::any::TypeId::of::<AuthRejection>() {
        return kynos_openapi::Responses::new();
    }
    let outer = registry.hold_auth(Some(refusals.clone()));
    let responses = E::__served_responses(registry);
    registry.hold_auth(outer);
    responses
}

/// The 401 and the 403 left wide: what a hand-written extractor erroring with
/// this type declares.
///
/// A guard declares its own instead, from its schemes: no 403 where none sets
/// [`SecurityScheme::FORBIDS`], and the 503 only where one opts in through
/// [`SecurityScheme::MAY_BE_UNAVAILABLE`]. This type knows no scheme, so it
/// keeps the 403 and declares no 503.
impl Responses for AuthRejection {
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        auth_responses(registry, None, true, false, false)
    }

    fn __served_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        auth_responses(registry, None, true, false, true)
    }
}

#[cfg(test)]
mod tests;
