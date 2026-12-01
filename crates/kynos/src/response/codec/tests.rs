//! The wire shape each codec writes.
//!
//! One exact-bytes case and one media type per codec, and nothing more. A codec
//! is a value type in `docs/testing.md`'s allocation, which owes exactly that
//! and explicitly does not owe per-field tests or a hand-written round-trip:
//! the round-trip is the extracting half's, and a hand-written one here would
//! compare `encode` with `decode` and pass wherever both were wrong. The one
//! exception is JSON's writer, whose stack-to-heap spill is internal logic of
//! its own and is held at its boundaries.
//!
//! What an exact-bytes case buys is the thing a round-trip cannot see. A
//! misspelled field name round-trips perfectly — nothing sets
//! `deny_unknown_fields`, so it is written back unchanged and compares equal —
//! while the real field stays absent from end to end.

use crate::{
    http::{Response, header},
    response::IntoResponse,
};

/// The body a response carries, read to its end.
async fn body(response: Response) -> bytes::Bytes {
    use http_body_util::BodyExt;

    response
        .into_body()
        .collect()
        .await
        .expect("a readable body")
        .to_bytes()
}

/// The `Content-Type` a response stated.
fn media_type(response: &Response) -> &str {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .expect("a stated media type")
        .to_str()
        .expect("a printable media type")
}

/// A value every codec that takes one can write.
#[cfg(any(feature = "json", feature = "form"))]
#[derive(serde::Serialize)]
struct Point {
    x: i32,
    y: i32,
}

#[cfg(feature = "json")]
#[tokio::test]
async fn json_writes_the_document_and_states_its_type() {
    use crate::extract::body::json::Json;

    let response = Json(Point { x: 1, y: -2 }).into_response();

    assert_eq!(media_type(&response), "application/json");
    assert_eq!(&body(response).await[..], br#"{"x":1,"y":-2}"#);
}

/// The writer moves a body from the stack to the heap once it outgrows 1 KiB:
/// a body filling it exactly, one octet past it, and one spilled far enough
/// that the heap grows again are each written whole and in order.
///
/// Ungated, as the writer is: a problem document is written through it in
/// every build.
#[test]
fn json_writes_a_body_whole_on_either_side_of_the_stack_buffer() {
    for octets in [1024, 1025, 5000] {
        // A string is written as its characters between two quotes.
        let text: String = ('a'..='z').cycle().take(octets - 2).collect();
        let written = super::json_bytes(&text).expect("a string serializes");

        assert_eq!(written, format!("\"{text}\"").as_bytes());
    }
}

/// Once a body has spilled, the stack's leftover room is closed: a piece
/// arriving when the heap is exactly full grows the heap rather than landing
/// in the stack, where it would be lost or written out of order.
#[test]
fn a_spilled_body_never_writes_into_the_stack_again() {
    use std::io::Write as _;

    // One octet on the stack, a spill to a heap of exactly 2 KiB, the heap
    // filled, and one piece the stack still has room for.
    let pieces: [&[u8]; 4] = [b"[", &[b'a'; 2000], &[b'b'; 47], b"]"];
    let mut writer = super::BodyWriter::new();
    for piece in pieces {
        writer
            .write_all(piece)
            .expect("a write into memory succeeds");
    }

    assert_eq!(writer.finish(), pieces.concat());
}

/// A codec may call `write` as well as `write_all`, and loop on what it
/// returns: every octet is taken at once, on the stack and once spilled.
#[test]
fn the_body_writer_takes_every_octet_of_a_write() {
    use std::io::Write as _;

    let pieces: [&[u8]; 3] = [b"abc", &[b'd'; 2000], b"efg"];
    let mut writer = super::BodyWriter::new();
    for piece in pieces {
        assert_eq!(
            writer.write(piece).expect("a write into memory succeeds"),
            piece.len()
        );
    }

    assert_eq!(writer.finish(), pieces.concat());
}

/// An application's format, a decimal tally that refuses to encode zero,
/// which stands in for a value the format cannot carry.
struct Tally;

impl crate::extract::body::codec::BodyCodec<u64> for Tally {
    const MEDIA_TYPE: &'static str = "application/vnd.example.tally; base=10";

    fn decode(_: &bytes::Bytes) -> Result<u64, crate::extract::body::codec::DecodeError> {
        unreachable!("only written")
    }

    fn encode(value: &u64, out: &mut impl std::io::Write) -> std::io::Result<()> {
        if *value == 0 {
            return Err(std::io::Error::other("a tally starts at one"));
        }
        write!(out, "{value}")
    }
}

#[tokio::test]
async fn an_outside_codec_writes_what_it_encodes_and_states_its_type() {
    use crate::extract::body::codec::Encoded;

    let response = Encoded::<Tally, u64>::new(42).into_response();

    assert_eq!(
        media_type(&response),
        "application/vnd.example.tally; base=10"
    );
    assert_eq!(&body(response).await[..], b"42");
}

/// A value the codec refuses answers the problem a `Json<T>` that cannot be
/// serialized answers, rather than a 200 with a partial body: it is encoded in
/// full before the status is committed.
#[tokio::test]
async fn an_outside_codec_that_cannot_encode_answers_the_500_problem() {
    use crate::{error::problem::Problem, extract::body::codec::Encoded, http::StatusCode};

    let response = Encoded::<Tally, u64>::new(0).into_response();
    let expected = Problem::new(StatusCode::INTERNAL_SERVER_ERROR)
        .with_detail("the response body could not be serialized")
        .into_response();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(media_type(&response), media_type(&expected));
    assert_eq!(body(response).await, body(expected).await);
}

#[cfg(feature = "form")]
#[tokio::test]
async fn a_form_writes_the_pairs_and_states_its_type() {
    use crate::extract::body::form::Form;

    let response = Form(Point { x: 1, y: -2 }).into_response();

    assert_eq!(media_type(&response), "application/x-www-form-urlencoded");
    assert_eq!(&body(response).await[..], b"x=1&y=-2");
}

/// The one shape the scalar case cannot show: an array property is written as
/// the description's default `form` style with `explode` states it, one pair
/// per item under the property's name, rather than refused.
#[cfg(feature = "form")]
#[tokio::test]
async fn a_form_writes_an_array_as_one_pair_per_item() {
    use crate::extract::body::form::Form;

    #[derive(serde::Serialize)]
    struct Tags {
        tag: Vec<&'static str>,
    }

    let response = Form(Tags {
        tag: vec!["a", "b"],
    })
    .into_response();

    assert_eq!(&body(response).await[..], b"tag=a&tag=b");
}

/// A value the form encoder refuses -- here a bare number, which has no name
/// to pair it with -- answers a 500 problem rather than a 200 with a partial
/// or empty body: it is encoded in full before the status is committed.
#[cfg(feature = "form")]
#[tokio::test]
async fn a_form_that_cannot_be_encoded_answers_500() {
    use crate::extract::body::form::Form;

    let response = Form(42_u32).into_response();

    assert_eq!(
        response.status(),
        crate::http::StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(media_type(&response), "application/problem+json");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body(response).await)
            .expect("a problem document"),
        serde_json::json!({
            "type": "about:blank",
            "title": "Internal Server Error",
            "status": 500,
            "detail": "the response body could not be encoded as a form",
        })
    );
}

#[tokio::test]
async fn text_writes_the_string_and_states_its_charset() {
    use crate::extract::body::text::Text;

    let response = Text("héllo".to_owned()).into_response();

    // RFC 6657 removed `text/plain`'s US-ASCII default, and a Rust `String` is
    // UTF-8, so the charset is stated rather than assumed.
    assert_eq!(media_type(&response), "text/plain; charset=utf-8");
    assert_eq!(&body(response).await[..], "héllo".as_bytes());
}

/// `Text`'s codec under a declared `text/*` type: the charset is stated as
/// `Text` states it, unless the marker already states one, which is then
/// written verbatim.
#[tokio::test]
async fn declared_text_states_its_type_and_a_charset_once() {
    use crate::{
        extract::body::text_as::TextAs,
        http::media::{Html, MediaType},
    };

    struct Csv;

    impl MediaType for Csv {
        const MEDIA_TYPE: &'static str = "text/csv; header=present";
    }

    /// Past the room a `Content-Type` is built in at compile time, so the
    /// charset is appended at run time instead.
    struct Long;

    impl MediaType for Long {
        const MEDIA_TYPE: &'static str = "text/vnd.example.a-subtype-long-enough-that-it-and-the-\
                                          charset-it-is-given-do-not-fit-in-the-room-a-content-\
                                          type-is-built-in";
    }

    let response = TextAs::<Csv>::new("id\n1\n").into_response();
    assert_eq!(
        media_type(&response),
        "text/csv; header=present; charset=utf-8"
    );
    assert_eq!(&body(response).await[..], b"id\n1\n");

    let response = TextAs::<Html>::new("<p>héllo</p>").into_response();
    assert_eq!(media_type(&response), Html::MEDIA_TYPE);
    assert_eq!(&body(response).await[..], "<p>héllo</p>".as_bytes());

    assert!(
        Long::MEDIA_TYPE.len() + "; charset=utf-8".len() > 128,
        "the room is 128 octets"
    );
    let response = TextAs::<Long>::new("").into_response();
    assert_eq!(
        media_type(&response),
        format!("{}; charset=utf-8", Long::MEDIA_TYPE)
    );
}

/// A declared text type is built with its charset at compile time whenever the
/// two fit in 128 octets, the full room included, so a response shares a
/// static field value rather than allocating one.
#[test]
fn declared_text_that_fits_its_room_is_built_at_compile_time() {
    use crate::{extract::body::text_as::TextAs, http::media::MediaType};

    struct Csv;

    impl MediaType for Csv {
        const MEDIA_TYPE: &'static str = "text/csv";
    }

    /// 113 octets, which the 15 of `; charset=utf-8` bring to 128.
    struct Full;

    impl MediaType for Full {
        const MEDIA_TYPE: &'static str = "text/vnd.example.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\
                                          aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\
                                          aaaaaaaaaaaaaaaa";
    }

    /// One octet longer than [`Full`].
    struct Over;

    impl MediaType for Over {
        const MEDIA_TYPE: &'static str = "text/vnd.example.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\
                                          aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\
                                          aaaaaaaaaaaaaaaaa";
    }

    assert_eq!((Full::MEDIA_TYPE.len(), Over::MEDIA_TYPE.len()), (113, 114));

    assert_eq!(TextAs::<Csv>::CONTENT_TYPE, Some("text/csv; charset=utf-8"));
    assert_eq!(
        TextAs::<Full>::CONTENT_TYPE,
        Some(format!("{}; charset=utf-8", Full::MEDIA_TYPE).as_str())
    );
    assert_eq!(TextAs::<Over>::CONTENT_TYPE, None);
}

#[tokio::test]
async fn binary_writes_its_bytes_verbatim_under_the_type_it_was_given() {
    use crate::{extract::body::binary::Binary, http::media::OctetStream};

    let response = Binary::<OctetStream>::new(&[0x00, 0xff, 0x10][..]).into_response();

    assert_eq!(media_type(&response), "application/octet-stream");
    assert_eq!(&body(response).await[..], &[0x00, 0xff, 0x10]);
}

#[cfg(feature = "protobuf")]
#[tokio::test]
async fn protobuf_writes_the_encoded_message_and_states_its_type() {
    use crate::extract::body::{
        codec::DecodeError,
        protobuf::{Message, Protobuf},
    };

    /// Field 1 as a one-octet varint, encoded by hand.
    struct Tagged {
        value: u8,
    }

    impl Message for Tagged {
        fn decode(_: bytes::Bytes) -> Result<Self, DecodeError> {
            Err(DecodeError::Syntax("never read".to_owned()))
        }

        fn encode(&self) -> Vec<u8> {
            vec![0x08, self.value]
        }
    }

    let response = Protobuf(Tagged { value: 7 }).into_response();

    assert_eq!(media_type(&response), "application/protobuf");
    // Field 1, varint wire type, value 7 — the whole message.
    assert_eq!(&body(response).await[..], &[0x08, 0x07]);
}

#[cfg(feature = "multipart")]
#[tokio::test]
async fn multipart_states_the_boundary_the_body_is_framed_with() {
    use crate::extract::body::multipart::{MultipartForm, Part};
    use crate::response::codec::multipart::IntoMultipart;

    struct One;

    impl IntoMultipart for One {
        fn into_parts(self) -> Vec<Part> {
            vec![Part {
                name: "field".to_owned(),
                file_name: None,
                content_type: None,
                bytes: bytes::Bytes::from_static(b"value"),
            }]
        }
    }

    let response = MultipartForm(One).into_response();
    let stated = media_type(&response).to_owned();
    let boundary = stated
        .split_once("boundary=")
        .expect("a stated boundary")
        .1
        .to_owned();

    assert!(
        stated.starts_with("multipart/form-data; boundary="),
        "{stated}"
    );
    // The stated boundary is the one the body is framed with. A body framed
    // with a different delimiter than the header names is unreadable, and the
    // header is the only thing a reader has to go on.
    assert!(
        body(response)
            .await
            .starts_with(format!("--{boundary}\r\n").as_bytes())
    );
}

/// The codecs, counted against the cases above.
///
/// Under every feature, because that is the build where the whole set exists —
/// the same reason `pipeline.rs` gates its route-attribute counter.
#[cfg(all(
    feature = "json",
    feature = "form",
    feature = "protobuf",
    feature = "multipart"
))]
#[test]
fn every_codec_has_a_wire_case() {
    const SOURCE: &str = include_str!("mod.rs");
    /// The codecs a case above pins the bytes of, in declaration order.
    const WITNESSED: [&str; 7] = [
        "binary",
        "encoded",
        "text",
        "form",
        "json",
        "multipart",
        "protobuf",
    ];

    // Either visibility. What is counted is codecs, and whether a codec's
    // module is `pub` says only whether it declares an item of its own --
    // `multipart` declares two traits, the other six declare nothing and are
    // private. A codec still writes bytes either way, so keying this on `pub`
    // would have let the whole set go uncounted the day they were sealed.
    let declared = SOURCE
        .lines()
        .filter_map(|line| {
            line.strip_prefix("pub mod ")
                .or_else(|| line.strip_prefix("mod "))
        })
        .filter_map(|declaration| declaration.strip_suffix(';'))
        .filter(|name| *name != "tests")
        .collect::<Vec<_>>();

    assert_eq!(
        declared, WITNESSED,
        "`codec/` holds one set of codecs and another has a wire case; a codec added without \
         one is a codec whose bytes nothing pins"
    );
}
