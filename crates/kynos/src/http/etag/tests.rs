use super::{
    ANY, if_match, matches, matches_strongly, names_strongly, parse, split, strong_match,
    weak_match,
};
use crate::http::{HeaderMap, HeaderValue, header};

/// A list assembled from members, and the members it was assembled from.
///
/// The independently constructed oracle `docs/testing.md` asks a parser
/// for: it carries the tags recorded while the string was being built, so
/// the property compares [`split`] against something that never consulted
/// it. `TemplateCase` in `kynos-openapi`'s `tests/support/` is the shape.
struct ListCase {
    written: String,
    members: Vec<String>,
}

/// Every list of up to three tags drawn from a small alphabet, written with
/// each of the separators RFC 9110 section 5.6.1 admits.
///
/// A sweep rather than a draw: the space closes, and `docs/testing.md`
/// reads the parser rule as asking for an independent oracle rather than
/// for `proptest` specifically.
fn every_list() -> Vec<ListCase> {
    // Each of these is one tag, including the two whose `opaque-tag`
    // carries the separator character.
    let alphabet = [r#""a""#, r#""a,b""#, r#"W/"c""#, r#""d,""#, r#""""#];
    let separators = [",", ", ", " ,", " , ", ",\t"];

    let mut cases = Vec::new();
    for separator in separators {
        for first in alphabet {
            cases.push(ListCase {
                written: first.to_owned(),
                members: vec![first.to_owned()],
            });

            for second in alphabet {
                cases.push(ListCase {
                    written: format!("{first}{separator}{second}"),
                    members: vec![first.to_owned(), second.to_owned()],
                });

                for third in alphabet {
                    cases.push(ListCase {
                        written: format!("{first}{separator}{second}{separator}{third}"),
                        members: vec![first.to_owned(), second.to_owned(), third.to_owned()],
                    });
                }
            }
        }
    }

    cases
}

/// Every list splits back into the tags it was written from.
#[test]
fn every_list_recovers_the_tags_it_was_written_from() {
    for case in every_list() {
        assert_eq!(
            split(&case.written).collect::<Vec<_>>(),
            case.members,
            "`{}` did not split into its members",
            case.written
        );
    }
}

/// An empty element is dropped, which RFC 9110 section 5.6.1.2 asks of a
/// recipient.
#[test]
fn a_blank_element_is_dropped_rather_than_refused() {
    assert_eq!(
        split(r#", "a" ,, "b","#).collect::<Vec<_>>(),
        [r#""a""#, r#""b""#]
    );
    assert_eq!(split("  ").count(), 0);
    assert_eq!(split("").count(), 0);
}

/// RFC 9110 section 8.8.3.2, Table 3, transcribed whole.
///
/// A closed enumeration: four pairs and two functions, so a comparison that
/// drifts in either direction fails rather than being sampled around.
#[test]
fn the_specifications_own_comparison_table_holds() {
    for (left, right, strong, weak) in [
        (r#"W/"1""#, r#"W/"1""#, false, true),
        (r#"W/"1""#, r#"W/"2""#, false, false),
        (r#"W/"1""#, r#""1""#, false, true),
        (r#""1""#, r#""1""#, true, true),
    ] {
        assert_eq!(strong_match(left, right), strong, "strong {left} {right}");
        assert_eq!(weak_match(left, right), weak, "weak {left} {right}");
        // Both functions are symmetric, which the table states only by
        // listing one order of each pair.
        assert_eq!(strong_match(right, left), strong, "strong {right} {left}");
        assert_eq!(weak_match(right, left), weak, "weak {right} {left}");
    }
}

/// The wildcard is a field value rather than a tag, so no comparison
/// answers for it.
#[test]
fn the_wildcard_is_not_an_entity_tag() {
    assert_eq!(ANY, "*");
    assert!(!weak_match(ANY, r#""1""#));
    assert!(!strong_match(ANY, r#""1""#));
}

/// A comma inside a quoted tag is part of the tag, not a separator.
///
/// RFC 9110 section 8.8.3: `etagc` is `%x21 / %x23-7E / obs-text`, which
/// includes `,` at `%x2C`. The quotes delimit an entity tag; the comma does
/// not. A field split on every comma reads `"a,b"` as two tags and matches
/// neither, which is a 200 where a 304 was owed.
#[test]
fn a_comma_inside_a_quoted_tag_does_not_separate_two_tags() {
    for (field, etag) in [
        (r#""a,b""#, r#""a,b""#),
        // The same tag among others, so the scan has to survive both.
        (r#""x", "a,b", "y""#, r#""a,b""#),
        (r#"W/"a,b""#, r#""a,b""#),
    ] {
        assert!(
            matches(&HeaderValue::from_static(field), etag),
            "`{field}` does not name `{etag}`"
        );
    }
}

/// The control: a comma *between* two quoted tags does separate them.
///
/// Differs from the case above in exactly the property under test — where the
/// comma sits — so "a comma does not split" cannot pass by refusing to split
/// at all.
#[test]
fn a_comma_between_two_quoted_tags_separates_them() {
    let field = HeaderValue::from_static(r#""a", "b""#);

    assert!(matches(&field, r#""a""#));
    assert!(matches(&field, r#""b""#));
    assert!(!matches(&field, r#""a,b""#));
    assert!(!matches(&field, r#""c""#));
}

/// `If-Match` reads the same list `If-None-Match` does, and compares each
/// member strongly.
///
/// RFC 9110 section 13.1.1: *an origin server MUST use the strong comparison
/// function when comparing entity tags for If-Match*. The cases differ from
/// one another in one property each — weakness on the field's side, weakness
/// on the representation's side, the member's position in the list, and the
/// absence of any tag to compare against.
#[test]
fn if_match_compares_every_listed_tag_strongly() {
    for (field, current, holds) in [
        (r#""r3""#, Some(r#""r3""#), true),
        (r#""r2""#, Some(r#""r3""#), false),
        (r#""r2", "r3""#, Some(r#""r3""#), true),
        (r#""x", "a,b", "y""#, Some(r#""a,b""#), true),
        (r#"W/"r3""#, Some(r#""r3""#), false),
        (r#""r3""#, Some(r#"W/"r3""#), false),
        (r#""r3""#, None, false),
    ] {
        assert_eq!(
            matches_strongly(&HeaderValue::from_static(field), current),
            holds,
            "`{field}` against {current:?}"
        );
    }
}

/// `*` holds for any current representation, tagged or not, and strongly or
/// weakly.
///
/// Section 13.1.1: *if the field value is "\*", the condition is true if the
/// origin server has a current representation for the target resource* — a
/// condition on existence, not on a validator.
#[test]
fn if_match_any_holds_whatever_the_representation_is_tagged() {
    let field = HeaderValue::from_static(" * ");

    for current in [Some(r#""r3""#), Some(r#"W/"r3""#), None] {
        assert!(matches_strongly(&field, current), "{current:?}");
    }
}

/// A field line that is not visible ASCII names nothing, under either
/// comparison, even where it also lists the current tag in plain ASCII.
///
/// Preconditions are read as visible ASCII, and `obs-text` makes the whole
/// line unreadable rather than just the member holding it.
#[test]
fn a_field_that_is_not_visible_ascii_names_nothing() {
    let field = HeaderValue::from_bytes(b"\"r3\", \"\xe9\"").expect("obs-text is a legal value");

    assert!(!matches(&field, r#""r3""#));
    assert!(!matches(&field, r#"W/"r3""#));
    assert!(!matches_strongly(&field, Some(r#""r3""#)));

    // The same list without the unreadable member names the tag.
    let readable = HeaderValue::from_static(r#""r3", "e""#);
    assert!(matches(&readable, r#""r3""#));
    assert!(matches_strongly(&readable, Some(r#""r3""#)));
}

/// `If-Match` is one list across its field lines: a tag on the second line
/// holds, two lines naming neither the current tag fail, and an absent field
/// is told apart from a failed one without the tag being asked for.
#[test]
fn if_match_is_one_list_across_its_field_lines() {
    let fields = |lines: &[&'static str]| {
        let mut fields = HeaderMap::new();
        for line in lines {
            fields.append(header::IF_MATCH, HeaderValue::from_static(line));
        }
        fields
    };

    assert_eq!(
        if_match(&fields(&[r#""old""#, r#""t""#]), || Some(r#""t""#)),
        Some(true)
    );
    assert_eq!(
        if_match(&fields(&[r#""old""#, r#""older""#]), || Some(r#""t""#)),
        Some(false)
    );
    assert_eq!(
        if_match(&fields(&[]), || -> Option<&str> {
            panic!("no If-Match, so no tag to compare")
        }),
        None
    );
}

/// A tag renders with its quotes and its weakness marker.
#[test]
fn a_tag_renders_the_way_the_grammar_writes_it() {
    assert_eq!(
        super::ETag::strong("abc").encode(),
        Some(HeaderValue::from_static(r#""abc""#))
    );
    assert_eq!(
        super::ETag::weak("abc").encode(),
        Some(HeaderValue::from_static(r#"W/"abc""#))
    );
}

/// RFC 9110 section 8.8.3's `etagc`, transcribed: `%x21 / %x23-7E /
/// obs-text`. `obs-text` is the one part `encode` refuses, as its
/// documentation says, because a `str`'s non-ASCII bytes are UTF-8 rather
/// than opaque octets.
fn is_etagc(character: char) -> bool {
    character == '\u{21}' || ('\u{23}'..='\u{7e}').contains(&character)
}

/// Every ASCII character, and non-ASCII ones, as a one-character tag: each
/// `etagc` renders quoted, weak or strong, and every other character renders
/// nothing. A quote would end the tag early, a space or a control would end
/// the field, and a comma is legal — which is why the list parser has to be
/// quote-aware.
#[test]
fn a_tag_renders_exactly_when_every_character_is_an_etagc() {
    for character in ('\0'..='\u{7f}').chain(['\u{80}', 'é', '\u{ff}', '€']) {
        let value = character.to_string();
        let (strong, weak) = if is_etagc(character) {
            (
                Some(HeaderValue::try_from(format!("\"{character}\"")).expect("a field value")),
                Some(HeaderValue::try_from(format!("W/\"{character}\"")).expect("a field value")),
            )
        } else {
            (None, None)
        };

        assert_eq!(
            super::ETag::strong(value.clone()).encode(),
            strong,
            "{character:?}"
        );
        assert_eq!(
            super::ETag::weak(value.clone()).encode(),
            weak,
            "{character:?}"
        );
        // One refused character refuses the whole tag, wherever it sits.
        assert_eq!(
            super::ETag::strong(format!("a{value}b")).encode().is_some(),
            is_etagc(character),
            "{character:?} inside a tag"
        );
    }
}

/// A member parses to the tag that encodes to it, strong or weak, and every
/// other spelling is no `entity-tag`: a missing quote, a quote inside, a
/// lowercase or detached marker (section 8.8.3 makes `W/` case-sensitive), and
/// a character no `etagc` is.
#[test]
fn a_member_parses_to_the_tag_that_encodes_to_it() {
    for tag in [
        super::ETag::strong("r3"),
        super::ETag::weak("r3"),
        super::ETag::strong("a,b"),
        super::ETag::weak("W/"),
        super::ETag::strong(""),
        super::ETag::weak(""),
    ] {
        let field = tag.encode().expect("a sendable tag");
        assert_eq!(parse(field.to_str().expect("visible ASCII")), Some(tag));
    }

    for member in [
        "",
        "*",
        "r3",
        "W/",
        "W/r3",
        "\"",
        "\"r3",
        "r3\"",
        "\"r3\"x",
        "\"a\"b\"",
        "w/\"r3\"",
        "W/ \"r3\"",
        "W/W/\"r3\"",
        "\"a b\"",
        "\"a\tb\"",
        "\"\u{e9}\"",
    ] {
        assert_eq!(parse(member), None, "`{member}`");
    }
}

/// A tag that is no `entity-tag` refuses its group naming `ETag`, where it
/// was once encoded as no field at all and the response went out untagged.
#[test]
fn an_unencodable_tag_refuses_its_group() {
    use crate::extract::params::header::{EncodeHeaders, UnencodableHeader};

    assert_eq!(
        EncodeHeaders::encode(&super::ETag::strong("a\"b")),
        Err(UnencodableHeader::new(header::ETAG))
    );

    // The control: a tag that is one encodes as one field.
    assert_eq!(
        EncodeHeaders::encode(&super::ETag::weak("a")),
        Ok(vec![(header::ETAG, HeaderValue::from_static(r#"W/"a""#))])
    );
}

/// `names_strongly` answers what `strong_match` answers against the tag's
/// encoding, for every pairing of the list alphabet with a strong, weak and
/// unencodable tag, and names nothing where the tag does not encode.
#[test]
fn naming_a_tag_strongly_is_matching_its_encoding_strongly() {
    let candidates = [
        r#""a""#, r#""a,b""#, r#"W/"a""#, r#""""#, r#""a"b""#, "a", r#""a"#, "*",
    ];
    let tags = [
        super::ETag::strong("a"),
        super::ETag::weak("a"),
        super::ETag::strong("a,b"),
        super::ETag::strong(""),
        super::ETag::strong("a\"b"),
        super::ETag::strong("é"),
    ];

    for tag in &tags {
        let encoded = tag.encode();
        for candidate in candidates {
            let expected = encoded.as_ref().is_some_and(|encoded| {
                strong_match(candidate, encoded.to_str().expect("an encoding is ASCII"))
            });
            assert_eq!(
                names_strongly(candidate, tag),
                expected,
                "`{candidate}` against {tag:?}"
            );
        }
    }
}
