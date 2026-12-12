//! Request-body decompression.
//!
//! The other direction from [`compression`](super::compression). A client's
//! request coding is announced in `Content-Encoding` (RFC 9110 section 8.4),
//! not negotiated: the server either decodes it or refuses it.
//!
//! Content coding is out-of-document, but the refusals are declared.

use std::{io, marker::PhantomData};

use async_compression::tokio::bufread::{BrotliDecoder, GzipDecoder, ZstdDecoder};
use bytes::Bytes;
use kynos_openapi::model::schema::types::SchemaType;
use tokio::io::AsyncRead;

use crate::{
    __private::Refusing,
    error::{
        members::refused,
        problem::{IntoProblem, Problem, ProblemType, refusal_problem, served_refusal_response},
    },
    extract::body::limit::{BodyLimit, Capped, collect_capped},
    http::{self, body::Body},
    middleware::{
        Continued, Covers, Interceptor, Next,
        compression::codec::{
            Coding, DrainError, YIELD_ABOVE, decoded_capacity, drain, zstd_decoder_window,
        },
    },
    response::{IntoResponse, Responses, ShortCircuit},
    schema::registry::Registry,
};

/// What this server decodes, most preferred first: the `Accept-Encoding` a 415
/// for an unsupported coding ought to carry (RFC 9110 section 15.5.16).
const ACCEPTED: &str = "zstd, br, gzip";

/// The longest chain of codings that will be decoded; each costs a full pass.
const MAX_CODINGS: usize = 4;

/// The markers a decoding refusal and its interceptor carry, in one phantom.
type Markers<U, M, L> = PhantomData<fn() -> (U, M, L)>;

/// Why [`Decompression`] would not hand a body on.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The body named a content coding this server cannot decode, or stacked
    /// more than four codings. Produces 415.
    UnsupportedCoding,
    /// The body did not decode as the coding it claimed. Produces 400.
    Malformed,
    /// The decoded body passed the configured bound. Produces 413.
    TooLarge {
        /// The bound it passed, in bytes.
        limit: u64,
    },
}

/// What [`Decompression`] answers with when it will not hand a body on.
///
/// # Three markers, not one
///
/// A 400, a 413 and a 415 are three problems, and a [`ProblemType`] names one,
/// so each refusal takes its own marker, set by its own builder on
/// [`Decompression`].
pub struct Undecodable<U = (), M = (), L = ()> {
    /// Why the body was refused, and with it which status this answers.
    pub reason: Reason,
    /// The three markers; `fn() -> _` keeps a refusal `Send` and `Sync`.
    problem_type: Markers<U, M, L>,
}

impl<U, M, L> Undecodable<U, M, L> {
    /// A refusal for a coding this server cannot decode.
    #[must_use]
    pub fn unsupported_coding() -> Self {
        Self::of(Reason::UnsupportedCoding)
    }

    /// A refusal for a body that did not decode as the coding it declared.
    #[must_use]
    pub fn malformed() -> Self {
        Self::of(Reason::Malformed)
    }

    /// A refusal for a body that decoded past `limit`.
    #[must_use]
    pub fn too_large(limit: u64) -> Self {
        Self::of(Reason::TooLarge { limit })
    }

    /// The one constructor the three above go through.
    fn of(reason: Reason) -> Self {
        Self {
            reason,
            problem_type: PhantomData,
        }
    }
}

impl<U, M, L> IntoResponse for Undecodable<U, M, L>
where
    U: ProblemType,
    M: ProblemType,
    L: ProblemType,
{
    fn into_response(self) -> http::Response {
        self.__refused(Refusing::default())
    }
}

/// The problem alone: the 415's `Accept-Encoding` is a header, so only
/// [`into_response`](IntoResponse::into_response) writes it.
impl<U, M, L> IntoProblem for Undecodable<U, M, L>
where
    U: ProblemType,
    M: ProblemType,
    L: ProblemType,
{
    fn into_problem(self) -> Problem {
        match self.reason {
            Reason::UnsupportedCoding => {
                refusal_problem::<U>(http::StatusCode::UNSUPPORTED_MEDIA_TYPE).with_detail(format!(
                    "the request body's content coding is not one this server decodes; \
                     it accepts {ACCEPTED}"
                ))
            }
            Reason::Malformed => refusal_problem::<M>(http::StatusCode::BAD_REQUEST)
                .with_detail("the request body did not decode as the coding it declared"),
            Reason::TooLarge { limit } => refusal_problem::<L>(http::StatusCode::PAYLOAD_TOO_LARGE)
                .with_detail(format!(
                    "the request body exceeds {limit} bytes once decoded"
                )),
        }
    }

    fn statuses() -> &'static [http::StatusCode] {
        &[
            http::StatusCode::BAD_REQUEST,
            http::StatusCode::PAYLOAD_TOO_LARGE,
            http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ]
    }
}

impl<U, M, L> ShortCircuit for Undecodable<U, M, L>
where
    U: ProblemType,
    M: ProblemType,
    L: ProblemType,
{
    const STATUSES: &'static [u16] = &[400, 413, 415];

    fn __refused(self, problems: Refusing) -> http::Response {
        let reason = self.reason;
        refused(self.into_problem(), problems.0, |response| {
            // Only on this 415: on a media-type 415 it would misread as a
            // coding complaint (section 15.5.16).
            if reason == Reason::UnsupportedCoding {
                response.headers_mut().insert(
                    http::header::ACCEPT_ENCODING,
                    http::HeaderValue::from_static(ACCEPTED),
                );
            }
        })
    }

    fn __refusal_responses(registry: &mut Registry) -> kynos_openapi::Responses {
        undecodable_responses::<U, M, L>(registry, true)
    }
}

impl<U, M, L> Responses for Undecodable<U, M, L>
where
    U: ProblemType,
    M: ProblemType,
    L: ProblemType,
{
    fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
        undecodable_responses::<U, M, L>(registry, false)
    }
}

/// [`Undecodable`]'s 400, 413 and 415, under the problem policy where
/// `served`.
fn undecodable_responses<U, M, L>(registry: &mut Registry, served: bool) -> kynos_openapi::Responses
where
    U: ProblemType,
    M: ProblemType,
    L: ProblemType,
{
    kynos_openapi::Responses::new()
        .with(
            400,
            served_refusal_response::<M>(
                registry,
                http::StatusCode::BAD_REQUEST,
                "the request body did not decode as the coding it declared",
                served,
            ),
        )
        .with(
            413,
            served_refusal_response::<L>(
                registry,
                http::StatusCode::PAYLOAD_TOO_LARGE,
                "the request body exceeds the configured limit",
                served,
            ),
        )
        .with(
            415,
            served_refusal_response::<U>(
                registry,
                http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "the request body's content coding is not one this server decodes",
                served,
            )
            .with_header("Accept-Encoding", accepted_encoding_header()),
        )
}

// Written out: `#[derive]` would bound each on all three markers.
marker_traits!(Undecodable<U, M, L> { problem_type: _, reason }: Copy, Debug, PartialEq);

/// Describes the `Accept-Encoding` that rides on the 415.
fn accepted_encoding_header() -> kynos_openapi::Header {
    kynos_openapi::Header::new(kynos_openapi::Schema::of_type(SchemaType::String))
        .with_description("The content codings this server decodes")
}

/// Reads `decoder` to its end, producing no more than `limit` bytes.
///
/// The output is presized from the `arrived` octets the decoder reads, and
/// past [`YIELD_ABOVE`] octets of it each further read yields first.
async fn drain_capped<R: AsyncRead + Unpin>(
    decoder: R,
    arrived: usize,
    limit: u64,
) -> Result<Bytes, Reason> {
    drain(
        decoder,
        Some(limit),
        decoded_capacity(arrived, limit),
        YIELD_ABOVE,
    )
    .await
    .map_err(|error| match error {
        DrainError::Read(_) => Reason::Malformed,
        DrainError::PastCap => Reason::TooLarge { limit },
    })
}

/// Removes `coding` from `bytes`, producing no more than `limit` bytes.
///
/// Gzip is a series of members (RFC 1952 section 2.2) and zstd one or more
/// frames (RFC 8878 section 3.1), so each is read to the end of its input;
/// brotli is one stream (RFC 7932). Any input left after the stream is
/// [`Reason::Malformed`].
async fn decode(coding: Coding, bytes: Bytes, limit: u64) -> Result<Bytes, Reason> {
    let arrived = bytes.len();
    let input = io::Cursor::new(bytes);

    let (decoded, rest) = match coding {
        Coding::Zstd => {
            let mut decoder = ZstdDecoder::with_params(input, &zstd_decoder_window());
            decoder.multiple_members(true);
            (
                drain_capped(&mut decoder, arrived, limit).await?,
                decoder.into_inner(),
            )
        }
        // Boxed: brotli's state is kilobytes, held for the whole exchange.
        Coding::Brotli => {
            let mut decoder = Box::new(BrotliDecoder::new(input));
            (
                drain_capped(&mut decoder, arrived, limit).await?,
                decoder.into_inner(),
            )
        }
        Coding::Gzip => {
            let mut decoder = GzipDecoder::new(input);
            decoder.multiple_members(true);
            (
                drain_capped(&mut decoder, arrived, limit).await?,
                decoder.into_inner(),
            )
        }
    };

    let consumed = usize::try_from(rest.position()).unwrap_or(usize::MAX);
    if consumed < rest.get_ref().len() {
        return Err(Reason::Malformed);
    }

    Ok(decoded)
}

/// The codings `headers` declares, in the order they were applied.
///
/// `None` for an undecodable token or more than [`MAX_CODINGS`]. `identity` is
/// skipped rather than refused (RFC 9110 section 8.4).
pub(crate) fn declared(headers: &http::HeaderMap) -> Option<Vec<Coding>> {
    let mut codings = Vec::new();

    for value in headers.get_all(http::header::CONTENT_ENCODING) {
        let text = value.to_str().ok()?;

        for token in text.split(',') {
            let token = token.trim();
            if token.is_empty() || token.eq_ignore_ascii_case("identity") {
                continue;
            }

            codings.push(Coding::from_token(token)?);

            if codings.len() > MAX_CODINGS {
                return None;
            }
        }
    }

    Some(codings)
}

/// Decodes a request body the client announced a content coding for.
///
/// A body arriving under `Content-Encoding: gzip` reaches the handler's
/// extractor as the bytes it decoded to, so a handler never knows a coding was
/// involved. A body naming a coding this server does not decode is refused with
/// 415 carrying `Accept-Encoding`, per RFC 9110 sections 8.4 and 15.5.16. So is
/// one stacking more than four codings, since each costs a full decoding pass.
///
/// ```no_run
/// # #[cfg(feature = "compression")]
/// # {
/// use kynos::middleware::decompression::Decompression;
///
/// // Sixteen megabytes decoded, and never more than sixty-four times what
/// // arrived.
/// let decompression = Decompression::new(16 * 1024 * 1024).max_ratio(64);
/// # }
/// ```
///
/// # What it covers
///
/// Only the operations whose body something beneath it reads, by its
/// [`Covers::BodyReading`], as
/// [`BodySize`](crate::middleware::limits::body_size::BodySize) covers them: a
/// handler whose last argument is a body extractor such as `Json<T>`, or an
/// interceptor mounted beneath this one that may read the body, by its
/// [`READS_BODY`](Interceptor::READS_BODY). Mounted over a group, it leaves the
/// group's head-only operations — a `GET` by id, a `DELETE`, a `POST` that only
/// triggers an action — exactly as they were: it does not run on them, so a
/// coded body sent to one is ignored with the rest of that body, and they
/// declare none of its 400, 413 and 415. A router's own `Decompression` leaves
/// the router's fallbacks alone too, unless a router interceptor running
/// beneath it may read the body.
///
/// Where it does run it reads the whole body, so it keeps its own
/// [`READS_BODY`](Interceptor::READS_BODY) at `true`: an application's own
/// interceptor covering [`Covers::BodyReading`] mounted above it stays on every
/// operation it runs on.
///
/// # The limit replaces `BodySize`
///
/// A cap measured before decoding is not a cap: a megabyte of gzip inflates to
/// a gigabyte of zeroes. The limit here applies to what the handler will
/// see — the decoded octets, or the bytes as they arrived when no coding was
/// applied. A [`BodySize`](crate::middleware::limits::body_size::BodySize)
/// covering an operation this covers is refused, as
/// [`stack`](crate::middleware::stack) says, since both answer 413.
///
/// # `max_ratio` is off unless you set it
///
/// It refuses a bomb earlier, but no single default suits all three codings:
/// gzip tops out near 1032:1 while zstd and brotli go far beyond, and highly
/// compressible legitimate payloads (`"kynos "` repeated four thousand times
/// gzips past 200:1) are what a wrong ratio refuses. The absolute limit alone
/// already bounds memory. Around 20 suits JSON APIs; measure before choosing.
///
/// # What a decoder holds besides the body
///
/// The limit counts decoded octets, not the window a decoder keeps to resolve
/// back-references. zstd's is refused past 8 MB with 400, as RFC 9659 lets a
/// decoder refuse, and no lower: section 3 has a decoder support the full 8 MB
/// however small the route's limit. Brotli's stream header declares up to
/// 16 MB (RFC 7932 section 9.1), which its decoder offers no way to refuse
/// before allocating. Gzip's is 32 KB.
///
/// # What it costs a streaming read
///
/// 413 and 415 are declared and must be answerable before the handler runs, so
/// the body is decoded here in full and handed on as bytes.
///
/// # What is stripped
///
/// Per RFC 9110 section 8.4, representation metadata describes the coded form,
/// so decoding removes `Content-Encoding`, restates `Content-Length` as the
/// decoded length, and removes `Content-Digest`, `Digest` and `Content-MD5`.
///
/// # Naming what each refusal is
///
/// Three refusals, three builders:
/// [`unsupported_coding_problem_type`](Decompression::unsupported_coding_problem_type),
/// [`malformed_problem_type`](Decompression::malformed_problem_type) and
/// [`too_large_problem_type`](Decompression::too_large_problem_type); see
/// [`Undecodable`].
pub struct Decompression<U = (), M = (), L = ()> {
    /// The largest body, decoded, that will be handed on.
    limit: u64,
    /// The largest decoded-to-encoded ratio handed on, when set.
    max_ratio: Option<u64>,
    /// Names each refusal's problem type without holding one.
    problem_type: Markers<U, M, L>,
}

impl Decompression<(), (), ()> {
    /// Decodes request bodies, capping the decoded body at `bytes`.
    #[must_use]
    pub fn new(bytes: u64) -> Self {
        Self {
            limit: bytes,
            max_ratio: None,
            problem_type: PhantomData,
        }
    }
}

impl<M, L> Decompression<(), M, L> {
    /// Names the RFC 9457 problem type the 415 carries.
    ///
    /// Available only where this refusal has not been named, so a chain names
    /// each of the three at most once and in any order.
    ///
    /// ```
    /// # #[cfg(feature = "compression")]
    /// # {
    /// use kynos::{error::problem::ProblemType, middleware::decompression::Decompression};
    ///
    /// struct UnknownCoding;
    /// # impl ProblemType for UnknownCoding {
    /// #     const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/coding");
    /// # }
    /// struct Bomb;
    ///
    /// impl ProblemType for Bomb {
    ///     const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/bomb");
    /// }
    ///
    /// let decompression = Decompression::new(1 << 20)
    ///     .unsupported_coding_problem_type::<UnknownCoding>()
    ///     .too_large_problem_type::<Bomb>();
    /// # let _ = decompression;
    /// # }
    /// ```
    ///
    /// Naming one of them twice does not compile:
    ///
    /// ```compile_fail
    /// use kynos::{error::problem::ProblemType, middleware::decompression::Decompression};
    ///
    /// struct UnknownCoding;
    /// # impl ProblemType for UnknownCoding {
    /// #     const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/coding");
    /// # }
    /// struct AlsoUnknown;
    /// # impl ProblemType for AlsoUnknown {
    /// #     const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/also");
    /// # }
    ///
    /// let decompression = Decompression::new(1 << 20)
    ///     .unsupported_coding_problem_type::<UnknownCoding>()
    ///     .unsupported_coding_problem_type::<AlsoUnknown>();
    /// # let _ = decompression;
    /// ```
    #[must_use]
    pub fn unsupported_coding_problem_type<U: ProblemType>(self) -> Decompression<U, M, L> {
        self.renamed()
    }
}

impl<U, L> Decompression<U, (), L> {
    /// Names the RFC 9457 problem type the 400 carries.
    ///
    /// Available only where this refusal has not been named. See
    /// [`unsupported_coding_problem_type`](Decompression::unsupported_coding_problem_type).
    #[must_use]
    pub fn malformed_problem_type<M: ProblemType>(self) -> Decompression<U, M, L> {
        self.renamed()
    }
}

impl<U, M> Decompression<U, M, ()> {
    /// Names the RFC 9457 problem type the 413 carries.
    ///
    /// Available only where this refusal has not been named. See
    /// [`unsupported_coding_problem_type`](Decompression::unsupported_coding_problem_type).
    #[must_use]
    pub fn too_large_problem_type<L: ProblemType>(self) -> Decompression<U, M, L> {
        self.renamed()
    }
}

impl<U, M, L> Decompression<U, M, L> {
    /// The same configuration under a different set of markers; the
    /// destructuring makes a newly added field a compile error here.
    fn renamed<U2, M2, L2>(self) -> Decompression<U2, M2, L2> {
        let Self {
            limit,
            max_ratio,
            problem_type: _,
        } = self;

        Decompression {
            limit,
            max_ratio,
            problem_type: PhantomData,
        }
    }

    /// Refuses a body that decodes to more than `times` its arrived size.
    ///
    /// Off unless set; see the type's documentation for choosing a value.
    #[must_use]
    pub fn max_ratio(mut self, times: u64) -> Self {
        self.max_ratio = Some(times);
        self
    }

    /// The tighter of the two caps, given `encoded` bytes arrived.
    fn bound(self, encoded: u64) -> u64 {
        match self.max_ratio {
            Some(ratio) => self.limit.min(encoded.saturating_mul(ratio)),
            None => self.limit,
        }
    }

    /// `arrived` with `codings` undone, in the reverse of the order they were
    /// applied, no layer decoding past the tighter of the two caps.
    pub(crate) async fn undo(self, codings: &[Coding], arrived: Bytes) -> Result<Bytes, Reason> {
        // Measured once, against what arrived: a bound taken from each layer's
        // input would let stacked codings multiply the ratio.
        let bound = self.bound(u64::try_from(arrived.len()).unwrap_or(u64::MAX));
        let mut bytes = arrived;
        for coding in codings.iter().rev().copied() {
            bytes = decode(coding, bytes, bound).await?;
        }
        Ok(bytes)
    }
}

// Written out: `#[derive]` would bound each on all three markers.
marker_traits!(Decompression<U, M, L> { problem_type: _, limit, max_ratio }: Copy, Debug);

impl<C, U, M, L> Interceptor<C> for Decompression<U, M, L>
where
    C: Sync + 'static,
    U: ProblemType,
    M: ProblemType,
    L: ProblemType,
{
    type Reads = ();
    type Adds = ();
    type Short = Undecodable<U, M, L>;

    const COVERS: Covers = Covers::BodyReading;

    const __SETS_BODY_LIMIT: bool = true;

    async fn intercept(
        &self,
        request: http::Request,
        reads: (),
        context: &C,
        next: Next<'_, C>,
    ) -> Result<Continued<()>, Undecodable<U, M, L>> {
        let _ = (reads, context);

        let Some(codings) = declared(request.headers()) else {
            return Err(Undecodable::unsupported_coding());
        };

        let (mut parts, body) = request.into_parts();

        // The route's body limit, replacing the extractor's default.
        parts.extensions.insert(BodyLimit(self.limit));

        // Read even when uncoded: the limit applies either way.
        let arrived = match collect_capped(body, self.limit).await {
            Capped::Whole(bytes) => bytes,
            Capped::Exceeded { limit } => {
                return Err(Undecodable::of(Reason::TooLarge { limit }));
            }
            // Handed on as it failed, so the extractor refuses it as usual
            // rather than blaming the coding for a transport failure. A coded
            // body goes on as only its failure and without its coding: its
            // octets are not the media type's, and a coding left declared would
            // be refused as one nothing decoded.
            Capped::FailedPartWay { arrived, error } => {
                let arrived = if codings.is_empty() {
                    arrived
                } else {
                    parts.headers.remove(http::header::CONTENT_ENCODING);
                    Bytes::new()
                };
                let body = Body::failed_after(arrived, error);
                return Ok(next.run(http::Request::from_parts(parts, body)).await);
            }
        };

        let bytes = self
            .undo(&codings, arrived)
            .await
            .map_err(Undecodable::of)?;

        // An uncoded request's metadata still describes its body exactly.
        if !codings.is_empty() {
            parts.headers.remove(http::header::CONTENT_ENCODING);

            // Removed, not recomputed: a digest rewritten in transit proves
            // nothing about what the client sent.
            for stale in ["content-digest", "digest", "content-md5"] {
                parts.headers.remove(stale);
            }

            parts.headers.insert(
                http::header::CONTENT_LENGTH,
                http::HeaderValue::from(bytes.len()),
            );
        }

        let request = http::Request::from_parts(parts, Body::from_bytes(bytes));

        Ok(next.run(request).await)
    }
}

#[cfg(test)]
mod tests;
