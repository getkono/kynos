use super::{
    HeaderMap, HeaderValue, describe_code, header, header_name_eq, join_names, unquoted_str,
    vary_line, vary_on,
};

/// A status is described by its reason phrase, and by its code where it has
/// none.
#[test]
fn a_status_is_described_by_its_reason_phrase_or_its_code() {
    assert_eq!(describe_code(404), "Not Found");
    assert_eq!(describe_code(299), "a `299` response");
}

/// A line rewritten with more than one member is allocated once, sized exactly:
/// one grown on the way, or left with room to spare, has another capacity.
#[test]
fn a_rewritten_vary_line_is_sized_exactly() {
    let line = |lines: &[&'static str], names| {
        let mut fields = HeaderMap::new();
        for line in lines {
            fields.append(header::VARY, HeaderValue::from_static(line));
        }
        vary_line(&fields, names)
            .expect("a name is added")
            .try_into_mut()
            .expect("the line's only holder")
    };

    for (line, expected) in [
        (line(&["origin"], &["cookie"]), "origin, cookie"),
        (line(&["a, b", "c"], &["d", "e"]), "a, b, c, d, e"),
        (line(&[], &["accept", "origin"]), "accept, origin"),
    ] {
        assert_eq!(&line[..], expected.as_bytes());
        assert_eq!(line.capacity(), line.len(), "{expected}");
    }
}

/// The one name that is the whole field is borrowed, so it allocates nothing.
#[test]
fn a_lone_vary_name_is_borrowed() {
    const NAMES: &[&str] = &["origin"];

    let names: &'static [&'static str] = std::hint::black_box(NAMES);
    let line = vary_line(&HeaderMap::new(), names).expect("a name is added");

    assert_eq!(&line[..], b"origin");
    assert_eq!(line.as_ptr(), names[0].as_ptr());
}

#[test]
fn header_names_compare_without_regard_to_case() {
    assert!(header_name_eq("X-Request-Id", "x-request-id"));
    assert!(!header_name_eq("x-request-id", "x-request-ids"));
    assert!(!header_name_eq("x-a", "x-b"));
}

/// A list field is one comma-joined value, and an empty list is no field at
/// all rather than an empty one.
#[test]
fn a_list_field_joins_its_names_and_an_empty_list_sends_none() {
    assert_eq!(join_names([]), None);
    assert_eq!(join_names(["x-a"]), Some(HeaderValue::from_static("x-a")));
    assert_eq!(
        join_names(["x-a", "x-b"]),
        Some(HeaderValue::from_static("x-a, x-b"))
    );
}

/// One pair of quotes comes off text, and a lone quote is no pair.
#[test]
fn text_loses_one_pair_of_surrounding_quotes() {
    assert_eq!(unquoted_str("\"\"a\"\""), "\"a\"");
    assert_eq!(unquoted_str("\"é\""), "é");
    assert_eq!(unquoted_str("\"\""), "");
    assert_eq!(unquoted_str("\""), "\"");
    assert_eq!(unquoted_str("\"a"), "\"a");
    assert_eq!(unquoted_str("a"), "a");
}

/// Every `Vary` line a response carries after `names` merge into `lines`.
fn vary_lines_after(lines: &[&[u8]], names: &'static [&'static str]) -> Vec<Vec<u8>> {
    let mut fields = HeaderMap::new();

    for line in lines {
        fields.append(
            header::VARY,
            HeaderValue::from_bytes(line).expect("a representable Vary line"),
        );
    }

    vary_on(&mut fields, names);

    fields
        .get_all(header::VARY)
        .iter()
        .map(|value| value.as_bytes().to_owned())
        .collect()
}

/// RFC 9110 section 5.3 lets a list field arrive split across lines, so a
/// name on the second line is as much a member as one on the first.
/// Reading only the first and then replacing every line dropped `cookie`
/// here, and a cache keyed on what was left served one user's response to
/// another.
#[test]
fn a_vary_union_keeps_the_field_names_of_every_line() {
    let lines = vary_lines_after(&[b"accept-language", b"cookie"], &["accept-encoding"]);

    assert_eq!(
        lines,
        [b"accept-language, cookie, accept-encoding".to_vec()]
    );
}

/// A wildcard on a later line absorbs every name just as one on the first
/// does.
#[test]
fn a_wildcard_on_any_vary_line_absorbs_every_name_added_to_it() {
    let lines = vary_lines_after(&[b"accept", b"*"], &["origin"]);

    assert_eq!(lines, [b"accept".to_vec(), b"*".to_vec()]);
}

/// Lines that already hold every name stay as they were: the merge rewrites
/// the field only when it has a name to add.
#[test]
fn vary_lines_that_already_hold_every_name_are_left_as_they_were() {
    let lines = vary_lines_after(&[b"origin", b"cookie"], &["origin"]);

    assert_eq!(lines, [b"origin".to_vec(), b"cookie".to_vec()]);
}

/// A line that is not UTF-8 still names something a cache must key on, so
/// it survives byte for byte, and so does every line beside it.
#[test]
fn a_vary_line_that_is_not_utf8_is_kept_with_every_other_line() {
    let lines = vary_lines_after(&[b"x-caf\xe9", b"cookie"], &["origin"]);

    assert_eq!(lines, [b"x-caf\xe9, cookie, origin".to_vec()]);
}

/// Names the field lacks are added once each, in their order, however many
/// spellings of one name the caller passes.
#[test]
fn names_added_to_vary_are_joined_once_each_in_order() {
    let lines = vary_lines_after(&[b"ORIGIN"], &["origin", "accept", "Accept", "cookie"]);

    assert_eq!(lines, [b"ORIGIN, accept, cookie".to_vec()]);
}

/// The one name added to a field holding no member is the whole line, and
/// a line of only separators holds no member to keep.
#[test]
fn a_lone_name_added_to_an_empty_vary_is_the_whole_line() {
    assert_eq!(vary_lines_after(&[], &["origin"]), [b"origin".to_vec()]);
    assert_eq!(
        vary_lines_after(&[b" , "], &["origin"]),
        [b"origin".to_vec()]
    );
}
