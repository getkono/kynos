use super::IfMatch;
use crate::{
    extract::params::header::DecodeHeaders,
    http::{HeaderMap, HeaderValue, etag::ETag, header},
};

/// The group a request sending `lines` as `If-Match` decodes to.
fn sent(lines: &[&[u8]]) -> IfMatch {
    let mut fields = HeaderMap::new();
    for line in lines {
        fields.append(
            header::IF_MATCH,
            HeaderValue::from_bytes(line).expect("a legal field value"),
        );
    }
    IfMatch::decode(&fields).expect("decoding never fails")
}

/// An absent field is no condition, so it holds whatever the resource is,
/// existing or not (RFC 9110 section 13.1.1).
#[test]
fn an_absent_field_holds_for_any_resource() {
    let condition = sent(&[]);

    assert!(!condition.is_present());
    assert!(condition.holds(Some(&ETag::strong("r3"))));
    assert!(condition.holds(Some(&ETag::weak("r3"))));
    assert!(condition.holds(None));
}

/// A list holds only where it names the current tag under the strong
/// comparison: a weak tag on either side, or another tag, never does.
#[test]
fn a_list_holds_only_for_the_tag_it_names_strongly() {
    for (line, current, holds) in [
        (&br#""r3""#[..], ETag::strong("r3"), true),
        (br#""r2", "r3""#, ETag::strong("r3"), true),
        (br#""x", "a,b", "y""#, ETag::strong("a,b"), true),
        (br#""r2""#, ETag::strong("r3"), false),
        (br#"W/"r3""#, ETag::strong("r3"), false),
        (br#""r3""#, ETag::weak("r3"), false),
        (br#"W/"r3""#, ETag::weak("r3"), false),
        (br#""r3"x"#, ETag::strong("r3"), false),
    ] {
        let condition = sent(&[line]);

        assert!(condition.is_present());
        assert_eq!(
            condition.holds(Some(&current)),
            holds,
            "`{}` against {current:?}",
            String::from_utf8_lossy(line)
        );
    }
}

/// `*` holds for any current representation, strong or weak, and for none
/// where there is none; so does a list against a resource with none.
#[test]
fn the_wildcard_holds_exactly_where_a_representation_exists() {
    let any = sent(&[b" * "]);

    assert!(any.holds(Some(&ETag::strong("r3"))));
    assert!(any.holds(Some(&ETag::weak("r3"))));
    assert!(!any.holds(None));
    assert!(!sent(&[br#""r3""#]).holds(None));

    // A `*` among tags is no `entity-tag`, so it names nothing.
    assert!(!sent(&[br#""r2", *"#]).holds(Some(&ETag::strong("r3"))));
}

/// Every field line is one list: a tag on a later line holds, and a `*` line
/// holds beside lines naming other tags.
#[test]
fn the_field_lines_are_one_list() {
    let current = ETag::strong("r3");

    assert!(sent(&[br#""old""#, br#""r3""#]).holds(Some(&current)));
    assert!(sent(&[br#""old""#, b"*"]).holds(Some(&current)));
    assert!(!sent(&[br#""old""#, br#""older""#]).holds(Some(&current)));
}

/// A line that is not visible ASCII is kept and names nothing, so a request
/// sending only such a line is refused rather than read as unconditional.
#[test]
fn an_unreadable_line_names_nothing_rather_than_vanishing() {
    let unreadable = sent(&[b"\"r3\", \"\xe9\""]);

    assert!(unreadable.is_present());
    assert!(!unreadable.holds(Some(&ETag::strong("r3"))));

    // A readable line beside it still names the tag.
    assert!(sent(&[b"\"\xe9\"", br#""r3""#]).holds(Some(&ETag::strong("r3"))));
}

/// A current tag that cannot be sent names nothing, even a candidate spelled
/// to match it, since no response could have carried it.
#[test]
fn an_unencodable_tag_is_never_named() {
    let quoted = ETag::strong(r#"a"b"#);
    assert_eq!(quoted.encode(), None);

    assert!(!sent(&[br#""a"b""#]).holds(Some(&quoted)));
    assert!(sent(&[b"*"]).holds(Some(&quoted)));
}

/// The listed tags come back parsed, in the order sent across every field
/// line, weak ones marked, and without the members that are no `entity-tag`.
#[test]
fn the_listed_tags_are_read_across_every_line() {
    let condition = sent(&[
        br#"W/"r1", "a,b""#,
        b"\"r9\", \"\xe9\"",
        br#"*, r2, "r3"x"#,
        br#""r4""#,
    ]);

    assert_eq!(
        condition.tags().collect::<Vec<_>>(),
        [ETag::weak("r1"), ETag::strong("a,b"), ETag::strong("r4")]
    );
    assert!(!condition.is_any());
}

/// `*` is read from any line, beside the tags of the others, and never from a
/// list it is a member of.
#[test]
fn the_wildcard_is_a_whole_line() {
    let any = sent(&[b" * "]);
    assert!(any.is_any());
    assert_eq!(any.tags().count(), 0);

    let beside = sent(&[br#"W/"r1""#, b"*"]);
    assert!(beside.is_any());
    assert_eq!(beside.tags().collect::<Vec<_>>(), [ETag::weak("r1")]);

    assert!(!sent(&[br#""r1", *"#]).is_any());
}

/// An absent field and an unreadable one both list nothing and are not `*`, so
/// only `is_present` tells no condition from one nothing satisfies.
#[test]
fn only_presence_tells_no_condition_from_one_naming_nothing() {
    for (condition, present) in [(sent(&[]), false), (sent(&[b"\"\xe9\""]), true)] {
        assert_eq!(condition.is_present(), present);
        assert!(!condition.is_any());
        assert_eq!(condition.tags().count(), 0);
    }
}
