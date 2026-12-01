//! The bytes the two streamed JSON responses put on the wire.
//!
//! Each expectation is written out as literal bytes rather than derived from
//! [`encode`](super::encode), since an oracle built from the writer agrees with
//! it wherever both are wrong.

use std::{
    pin::Pin,
    task::{Context, Poll},
};

use bytes::Bytes;
use futures_core::Stream;
use http_body_util::BodyExt;

use crate::{
    extract::{
        FromRequest,
        body::json_lines::{JsonLines, JsonSeq, records::Records},
    },
    http::{Request, Response, header},
    response::{IntoResponse, Responses, stream::records::RecordBuffer},
    schema::{Schema, registry::Registry},
};

use super::encode;

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Reading {
    at: u32,
}

/// Open and unbounded, which is all reading a written stream back needs.
impl Schema for Reading {
    fn schema(registry: &mut Registry) -> kynos_openapi::Schema {
        let _ = registry;
        kynos_openapi::Schema::any()
    }
}

/// An item whose `Serialize` always fails, as a map with a non-string key
/// does at run time.
struct Unserializable;

impl serde::Serialize for Unserializable {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("this item cannot be written"))
    }
}

/// Either kind of item, so one stream can hold a good record and a bad one.
#[derive(serde::Serialize)]
#[serde(untagged)]
enum Item {
    Good(Reading),
    Bad(Unserializable),
}

/// A stream yielding exactly the items it was given, then ending.
///
/// Hand-written for the reason `json_lines/tests.rs` hand-writes its frames:
/// a stream library as a dev-dependency would rework the UI snapshots.
struct Items<T>(std::vec::IntoIter<T>);

impl<T: Unpin> Stream for Items<T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<T>> {
        Poll::Ready(self.0.next())
    }
}

fn items<T>(items: Vec<T>) -> Items<T> {
    Items(items.into_iter())
}

fn readings() -> Vec<Reading> {
    vec![Reading { at: 1 }, Reading { at: 2 }]
}

/// Every data frame the body yields, then whether it ended cleanly.
///
/// Frame by frame rather than collected, because one frame per record is part
/// of what is asserted: a record is never split or merged with its neighbour.
async fn frames(response: Response) -> (Vec<Bytes>, Result<(), String>) {
    let mut body = response.into_body();
    let mut frames = Vec::new();

    while let Some(frame) = body.frame().await {
        match frame {
            Ok(frame) => frames.push(frame.into_data().expect("a data frame")),
            Err(error) => return (frames, Err(error.to_string())),
        }
    }

    (frames, Ok(()))
}

fn content_type(response: &Response) -> &str {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .expect("a content type")
        .to_str()
        .expect("a printable content type")
}

#[tokio::test]
async fn json_lines_writes_one_newline_terminated_value_per_item() {
    let response = JsonLines {
        items: items(readings()),
    }
    .into_response();
    assert_eq!(content_type(&response), "application/x-ndjson");

    let (frames, ended) = frames(response).await;

    assert_eq!(
        frames,
        [&b"{\"at\":1}\n"[..], &b"{\"at\":2}\n"[..]],
        "one value and one newline per item, with nothing in front"
    );
    assert_eq!(ended, Ok(()));
}

/// RFC 7464 section 2: each JSON text is preceded by RS (0x1E) and followed by
/// a line feed.
#[tokio::test]
async fn json_seq_prefixes_each_record_with_the_record_separator() {
    let response = JsonSeq {
        items: items(readings()),
    }
    .into_response();
    assert_eq!(content_type(&response), "application/json-seq");

    let (frames, ended) = frames(response).await;

    assert_eq!(frames, [&b"\x1e{\"at\":1}\n"[..], &b"\x1e{\"at\":2}\n"[..]],);
    assert_eq!(ended, Ok(()));
}

/// The status went out with the first record, so a later failure can only
/// end the body: the records before it arrive whole, and the failing record is
/// reported as an error rather than skipped over to the one after it.
#[tokio::test]
async fn a_record_that_fails_to_serialize_ends_the_body_in_error() {
    let response = JsonLines {
        items: items(vec![
            Item::Good(Reading { at: 1 }),
            Item::Bad(Unserializable),
            Item::Good(Reading { at: 3 }),
        ]),
    }
    .into_response();
    assert_eq!(response.status(), crate::http::StatusCode::OK);

    let (frames, ended) = frames(response).await;

    assert_eq!(frames, [&b"{\"at\":1}\n"[..]]);
    assert_eq!(ended, Err("this item cannot be written".to_owned()));
}

/// Records written one after another into one buffer are each whole and each
/// only themselves: a record refused halfway leaves nothing for the next one to
/// inherit, and a record longer than a block is written whole rather than cut
/// at the block's end.
#[test]
fn each_record_of_a_stream_is_written_whole_and_alone() {
    #[derive(serde::Serialize)]
    struct Partial {
        at: u32,
        bad: Unserializable,
    }

    let mut records = RecordBuffer::new();
    let (prefix, suffix) = (super::SEQUENCE_PREFIX, super::NEWLINE);

    let first = encode(&mut records, &Reading { at: 1 }, prefix, suffix).expect("a record");
    // `{"at":1,"bad":` is written before the failing field is reached.
    let refused = encode(
        &mut records,
        &Partial {
            at: 2,
            bad: Unserializable,
        },
        prefix,
        suffix,
    );
    let second = encode(&mut records, &Reading { at: 3 }, prefix, suffix).expect("a record");
    let long = "x".repeat(3 * super::super::records::BLOCK);
    let third = encode(&mut records, &long, prefix, suffix).expect("a record");
    let fourth = encode(&mut records, &Reading { at: 4 }, prefix, suffix).expect("a record");

    assert_eq!(
        refused.map_err(|error| error.to_string()),
        Err("this item cannot be written".to_owned())
    );
    assert_eq!(&first[..], b"\x1e{\"at\":1}\n");
    assert_eq!(&second[..], b"\x1e{\"at\":3}\n");
    assert_eq!(
        third.len(),
        long.len() + 4,
        "RS, two quotes and LF around it"
    );
    assert_eq!(&third[..2], b"\x1e\"");
    assert_eq!(&third[third.len() - 2..], b"\"\n");
    assert!(third[2..third.len() - 2].iter().all(|&byte| byte == b'x'));
    assert_eq!(&fourth[..], b"\x1e{\"at\":4}\n");
}

/// A block is 4 KiB and shared: the records that fit in one lie end to end in
/// it, so a stream of small records allocates once per block rather than once
/// per record.
#[test]
fn small_records_share_one_block() {
    let mut records = RecordBuffer::new();
    let written: Vec<Bytes> = (0..15)
        .map(|_| {
            records
                .record(|block| {
                    block.extend_from_slice(&[b'x'; 256]);
                    Ok::<(), std::convert::Infallible>(())
                })
                .expect("a write into memory succeeds")
        })
        .collect();

    for (index, pair) in written.windows(2).enumerate() {
        assert_eq!(
            pair[0].as_ptr_range().end,
            pair[1].as_ptr_range().start,
            "record {} left the block its neighbour is in",
            index + 1
        );
    }
}

/// A serializer may call `write` as well as `write_all`, and loop on what it
/// returns: every octet is taken at once.
#[test]
fn a_record_takes_every_octet_of_a_write() {
    use std::io::Write as _;

    let mut record = bytes::BytesMut::new();
    let taken = super::Appending(&mut record)
        .write(b"{\"at\":1}")
        .expect("a write into memory succeeds");

    assert_eq!(taken, 8);
    assert_eq!(&record[..], b"{\"at\":1}");
}

/// Both types describe one 200 whose content is a sequence of the item under
/// their own media type.
#[test]
fn each_framing_describes_the_sequence_it_writes() {
    let mut registry = Registry::new();
    let item = registry.resolve::<Reading>();

    for (media_type, responses) in [
        (
            "application/x-ndjson",
            <JsonLines<Items<Reading>> as Responses>::responses(&mut registry),
        ),
        (
            "application/json-seq",
            <JsonSeq<Items<Reading>> as Responses>::responses(&mut registry),
        ),
    ] {
        assert_eq!(
            responses,
            kynos_openapi::Responses::new().with(
                200,
                kynos_openapi::Response::with_content(
                    "OK",
                    media_type,
                    kynos_openapi::MediaType::sequential(item.clone()),
                ),
            ),
        );
    }
}

/// The two halves of the codec agree: a response body read back through the
/// extractor yields the items that were written, for both framings.
#[tokio::test]
async fn what_json_lines_writes_the_json_lines_extractor_reads_back() {
    let carrying = |response: Response| {
        let content_type = response.headers()[header::CONTENT_TYPE].clone();
        let request: Request = http::Request::builder()
            .method("POST")
            .uri("/")
            .header(header::CONTENT_TYPE, content_type)
            .body(response.into_body())
            .expect("a well-formed request");
        request.into_parts()
    };

    let lines = JsonLines {
        items: items(readings()),
    }
    .into_response();
    let (mut parts, body) = carrying(lines);
    let read: Vec<Reading> = JsonLines::<Records<Reading>>::from_request(&mut parts, body, &())
        .await
        .expect("the response's own media type")
        .items
        .read_all()
        .await
        .expect("every record decodes");
    assert_eq!(read, readings());

    let sequence = JsonSeq {
        items: items(readings()),
    }
    .into_response();
    let (mut parts, body) = carrying(sequence);
    let read: Vec<Reading> = JsonSeq::<Records<Reading>>::from_request(&mut parts, body, &())
        .await
        .expect("the response's own media type")
        .items
        .read_all()
        .await
        .expect("every record decodes");
    assert_eq!(read, readings());
}
