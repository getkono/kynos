//! What the wrappers pass on of the format and the type they sit between.
//! Where a document is refused, and at which pointer, is `body/tests.rs`'s.

use std::{cell::RefCell, collections::BTreeMap, net::IpAddr};

use serde::de::{
    Deserializer, MapAccess, SeqAccess, Visitor,
    value::{Error, MapDeserializer, SeqDeserializer, UnitDeserializer},
};

use super::{
    State, Strict,
    access::{Elements, Members},
    from_slice,
    key::{Key, Naming},
};

/// A format that is not human-readable, as no JSON is.
struct Compact;

impl<'de> Deserializer<'de> for Compact {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn is_human_readable(&self) -> bool {
        false
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

/// Whether `inner` is human-readable, as a value's and as a key's wrapper say.
fn readable<'de, D: Deserializer<'de, Error = Error>>(inner: fn() -> D) -> [bool; 2] {
    let value = Strict {
        inner: inner(),
        state: &State::default(),
    };
    let key = Naming {
        inner: inner(),
        slot: &mut Key::Absent,
        keys: &RefCell::default(),
    };
    [value.is_human_readable(), key.is_human_readable()]
}

/// A type choosing its form by the format, as `IpAddr` does, chooses the one
/// it would choose unwrapped: for JSON, its text.
#[test]
fn a_position_is_as_readable_as_its_format() {
    let address = IpAddr::from([127, 0, 0, 1]);
    assert_eq!(
        from_slice::<BTreeMap<IpAddr, IpAddr>>(br#"{"127.0.0.1": "127.0.0.1"}"#).expect("text"),
        BTreeMap::from([(address, address)])
    );

    assert_eq!(readable(UnitDeserializer::<Error>::new), [true; 2]);
    assert_eq!(readable(|| Compact), [false; 2]);
}

/// A format that knows how much it holds says so through the wrapper, so a
/// collection can reserve for it.
#[test]
fn a_container_says_how_much_it_holds() {
    let state = State::default();

    let mut elements = Elements {
        inner: SeqDeserializer::<_, Error>::new([1_u32, 2, 3].into_iter()),
        state: &state,
        start: 0,
        index: 0,
    };
    assert_eq!(elements.size_hint(), Some(3));
    assert_eq!(elements.next_element(), Ok(Some(1_u32)));
    assert_eq!(elements.size_hint(), Some(2));

    let mut members = Members {
        inner: MapDeserializer::<_, Error>::new([("a", 1_u32), ("b", 2), ("c", 3)].into_iter()),
        state: &state,
        start: 0,
        key: Key::Absent,
    };
    assert_eq!(members.size_hint(), Some(3));
    assert_eq!(members.next_entry(), Ok(Some(("a".to_owned(), 1_u32))));
    assert_eq!(members.size_hint(), Some(2));
}

/// The detail names what the type expects, whether a value or a key is read.
#[test]
fn a_refusal_says_what_was_expected() {
    let refused = |error: super::Failure| error.error.to_string();

    let value = refused(from_slice::<Vec<u32>>(b"5").expect_err("not a sequence"));
    assert!(value.contains("expected a sequence"), "{value}");

    let key = refused(from_slice::<BTreeMap<bool, u32>>(br#"{"a": 1}"#).expect_err("not a key"));
    assert!(key.contains("expected a boolean"), "{key}");
}

/// A unit variant written as an object's key holds `null`, the unit's JSON,
/// and nothing else.
#[test]
fn a_unit_variant_holds_null_alone() {
    #[derive(Debug, PartialEq, serde::Deserialize)]
    enum Change {
        Clear,
    }

    assert_eq!(
        from_slice::<Change>(br#"{"Clear": null}"#).expect("a unit"),
        Change::Clear
    );

    let failure = from_slice::<Change>(br#"{"Clear": 5}"#).expect_err("not a unit");
    assert!(failure.is_schema_failure(), "{}", failure.error);
}
