/// [`super::translate`], with the refusal as the sentence it renders.
fn translate(pattern: &str) -> Result<String, String> {
    super::translate(pattern).map_err(|refusal| refusal.to_string())
}

/// Whether the translation of `pattern` matches `text`.
fn matches(pattern: &str, text: &str) -> bool {
    let translated = translate(pattern).unwrap_or_else(|reason| panic!("`{pattern}`: {reason}"));
    regex::Regex::new(&translated)
        .expect("a translation compiles")
        .is_match(text)
}

/// Each construct the two dialects read differently, on the characters that
/// tell the readings apart, against what ECMA-262 (with the `u` flag JSON
/// Schema asks for) says of them.
#[test]
fn a_translated_pattern_matches_as_ecma_262_reads_it() {
    for (pattern, text, ecma) in [
        // `\d` and `\D`: ASCII digits, not ARABIC-INDIC DIGIT THREE.
        (r"^\d$", "7", true),
        (r"^\d$", "\u{663}", false),
        (r"^\D$", "\u{663}", true),
        (r"^\D$", "7", false),
        (r"^[\d]$", "\u{663}", false),
        (r"^[^\d]$", "\u{663}", true),
        (r"^[\D]$", "7", false),
        // `\w` and `\W`: ASCII letters, digits and `_`, not `é`.
        (r"^\w+$", "a_Z9", true),
        (r"^\w$", "é", false),
        (r"^\W$", "é", true),
        (r"^[\w-]+$", "a-b", true),
        (r"^[\w-]+$", "é", false),
        // `\s` and `\S`: U+FEFF is ECMA-262 space and U+0085 is not, the
        // reverse of Unicode's `White_Space`.
        (r"^\s$", "\u{feff}", true),
        (r"^\s$", "\u{85}", false),
        (r"^\s$", "\u{2028}", true),
        (r"^\S$", "\u{85}", true),
        (r"^\S$", "\u{feff}", false),
        // `.`: every character but the four line terminators.
        (r"^.$", "\r", false),
        (r"^.$", "\u{2028}", false),
        (r"^.$", "\u{2029}", false),
        (r"^.$", "\n", false),
        (r"^.$", "é", true),
        (r"^.$", "\u{85}", true),
        // `\b` and `\B`: between ASCII word characters, so `é` is not one.
        (r"\bé", "é", false),
        (r"a\b", "aé", true),
        (r"a\B", "aé", false),
        (r"a\B", "ab", true),
        // Untouched: the anchors, classes, quantifiers, groups and escapes
        // both dialects read alike.
        (r"^[a-z]{2,3}$", "abc", true),
        (r"^[a-z]{2,3}$", "abcd", false),
        (r"^(?:ab|cd)+?$", "abcd", true),
        (r"^(?<year>\d{4})-\d{2}$", "2024-01", true),
        (r"^\p{Lu}\p{Script=Greek}$", "AΩ", true),
        (r"^é\u{1F600}\x41$", "é😀A", true),
        (r"^\.\/$", "./", true),
        (r"^[\-\]]+$", "-]", true),
        (r"^(?:a{2})*$", "aaaa", true),
        (r"^(?:a{2})*$", "aaa", false),
        (r"^(?<año>a)$", "a", true),
        // `\0` with no digit after it: NUL, inside a class as outside one.
        (r"^a\0b$", "a\0b", true),
        (r"^a\0b$", "a0b", false),
        (r"^[\0-\x1F]+$", "\0\x1F", true),
        // Not anchored unless it says so.
        ("b", "abc", true),
        ("", "anything", true),
    ] {
        assert_eq!(
            matches(pattern, text),
            ecma,
            "`{pattern}` on {text:?}: ECMA-262 says {ecma}"
        );
    }
}

/// Each refusal, by what it says. One per site in the source, so a rule
/// added without a case fails the count below.
fn refusals() -> Vec<(&'static str, &'static str)> {
    vec![
        ("(?i)abc", "an inline flag group"),
        ("(?i:abc)", "a group setting flags"),
        ("(?P<name>a)", "`(?P<name>...)`"),
        (r"\Aabc", "an assertion such as `\\A`"),
        ("[[:alpha:]]", "a POSIX class"),
        ("[a[b]]", "a class nested in a class"),
        ("[a-z&&b]", "a class set operation"),
        ("a}", "an unescaped `}`"),
        (r"\#", "`\\#`, an escape ECMA-262 refuses"),
        (r"\x{41}", "a `\\U` or `\\x{...}` escape"),
        (r"\a", "an escape such as `\\a`"),
        (r"\pL", "a one-letter Unicode class"),
        (r"\p{scx:Greek}", "a Unicode class written with `:`"),
        (r"\p{greek}", "a property ECMA-262 does not spell"),
        ("a**", "a quantifier on a quantifier"),
        (r"\b+", "a quantified assertion"),
        ("[]a]", "a `]` first in a class"),
        (
            "(?<a.b>x)",
            "a group name that is not an ECMA-262 identifier",
        ),
        (r"\01", "`\\0` followed by a digit"),
        (r"[\1]", "a decimal escape such as `\\1` in a class"),
    ]
}

/// `\0` is rewritten, and the rest of the pattern copied as written.
#[test]
fn a_nul_escape_is_written_as_the_engine_reads_nul() {
    assert_eq!(translate(r"^a\0b[\0]$").as_deref(), Ok(r"^a\x00b[\x00]$"));
}

/// What ECMA-262 reads and the engine does not parse is refused by its
/// name, with what to write instead.
#[test]
fn an_escape_only_ecma_262_parses_is_refused_by_name() {
    for (pattern, named, instead) in [
        (r"[\b]", "`[\\b]`", "`\\x08`"),
        (r"\cJ", "`\\cJ`", "`\\x0A`"),
        (r"[\cj]", "`\\cj`", "`\\x0A`"),
        (r"\cZ", "`\\cZ`", "`\\x1A`"),
    ] {
        let reason = translate(pattern).expect_err(pattern);
        assert!(
            reason.contains(named) && reason.contains(instead),
            "`{pattern}`: expected {named} and {instead}, got {reason:?}"
        );
    }
}

/// `\c` without an ASCII letter after it is no control escape in either
/// dialect, so it is refused as no regular expression, at the escape.
#[test]
fn a_control_escape_without_a_letter_is_refused_at_the_escape() {
    for (pattern, at) in [(r"\c1", 0), (r"\c", 0), (r"ab\c", 2)] {
        let reason = translate(pattern).expect_err(pattern);
        let expects =
            format!("not a regular expression: `\\c` takes an ASCII letter, at byte {at}");
        assert!(
            reason.contains(&expects),
            "`{pattern}`: expected {expects:?}, got {reason:?}"
        );
    }
}

/// Only `[\b]` is told of BACKSPACE and only `\c` of a control escape: any
/// other escape neither dialect reads is refused as no regular expression.
#[test]
fn an_escape_neither_dialect_reads_is_refused_as_no_regular_expression() {
    for pattern in [r"[\B]", r"[\A]", r"\y", r"\yJ"] {
        let reason = translate(pattern).expect_err(pattern);
        assert!(
            reason.starts_with("this is not a regular expression: ") && !reason.contains(r"`\c`"),
            "`{pattern}`: {reason:?}"
        );
    }
}

#[test]
fn a_pattern_the_dialects_read_apart_is_refused() {
    for (pattern, expects) in refusals() {
        let Err(reason) = translate(pattern) else {
            panic!("`{pattern}` must be refused");
        };
        assert!(
            reason.contains(expects) && reason.contains("ECMA-262"),
            "`{pattern}`: expected {expects:?}, got {reason:?}"
        );
    }
}

/// The other spellings of the refusals above, each of which ECMA-262 with
/// the `u` flag refuses and the engine reads.
#[test]
fn each_spelling_of_a_refused_construct_is_refused() {
    for (pattern, expects) in [
        ("x{2}{3}", "a quantifier on a quantifier"),
        ("a*??", "a quantifier on a quantifier"),
        ("^*", "a quantified assertion"),
        ("$?", "a quantified assertion"),
        (r"\B{2}", "a quantified assertion"),
        ("[^]a]", "a `]` first in a class"),
        ("[]-a]", "a `]` first in a class"),
        (r"\08", "`\\0` followed by a digit"),
        (r"[\0123]", "`\\0` followed by a digit"),
        (r"[a\7]", "a decimal escape such as `\\1` in a class"),
        (
            "(?<a[0]>x)",
            "a group name that is not an ECMA-262 identifier",
        ),
        (
            "(?<a\u{bd}>x)",
            "a group name that is not an ECMA-262 identifier",
        ),
        (
            "(?<\u{345}a>x)",
            "a group name that is not an ECMA-262 identifier",
        ),
        // ECMA-262 matches a property's name and value exactly, and the engine
        // loosely; a lone name is a General_Category value or a binary
        // property, never a script.
        (r"\p{lu}", "a property ECMA-262 does not spell"),
        (r"\p{Greek}", "a property ECMA-262 does not spell"),
        (r"\p{Script=greek}", "a property ECMA-262 does not spell"),
        (r"\P{script=Greek}", "a property ECMA-262 does not spell"),
        (r"[\p{Upper_Case}]", "a property ECMA-262 does not spell"),
        (r"\p{^Lu}", "a property ECMA-262 does not spell"),
        (r"\p{gc=Any}", "a property ECMA-262 does not spell"),
        (r"\p{sc=Lu}", "a property ECMA-262 does not spell"),
        (
            r"\p{Block=Basic_Latin}",
            "a property ECMA-262 does not spell",
        ),
    ] {
        let Err(reason) = translate(pattern) else {
            panic!("`{pattern}` must be refused");
        };
        assert!(
            reason.contains(expects),
            "`{pattern}`: expected {expects:?}, got {reason:?}"
        );
    }
}

/// Each form ECMA-262 writes a property in, spelled as it spells it, is
/// accepted as the property it names: it matches a character holding the
/// property and refuses one that does not.
#[test]
fn a_property_ecma_262_spells_is_accepted() {
    for (pattern, holds, lacks) in [
        (r"\p{Lu}", "A", "a"),
        (r"\p{Uppercase_Letter}", "A", "a"),
        (r"\p{punct}", "!", "a"),
        (r"\p{General_Category=Lu}", "A", "a"),
        (r"\p{gc=Cased_Letter}", "a", "1"),
        (r"\p{Script=Greek}", "α", "a"),
        (r"\p{sc=Grek}", "α", "a"),
        (r"\p{Script_Extensions=Zyyy}", "!", "a"),
        (r"\P{scx=Hira}", "a", "あ"),
        (r"\p{ASCII}", "a", "é"),
        // Every character holds `Any`, so only the empty string lacks it.
        (r"\p{Any}", "é", ""),
        (r"\p{White_Space}", " ", "a"),
        (r"\p{space}", " ", "a"),
        (r"[\p{Alpha}\p{ID_Continue}]", "_", "!"),
    ] {
        assert!(matches(pattern, holds), "`{pattern}` must match `{holds}`");
        assert!(
            !matches(pattern, lacks),
            "`{pattern}` must refuse `{lacks}`"
        );
    }
}

/// The engine's reading of `pattern`, translated.
fn hir(pattern: &str) -> regex_syntax::hir::Hir {
    let translated = translate(pattern).unwrap_or_else(|reason| panic!("`{pattern}`: {reason}"));
    regex_syntax::Parser::new()
        .parse(&translated)
        .expect("a translation parses")
}

/// Each spelling in the tables is accepted where ECMA-262 reads it, and the
/// engine reads it as the property ECMA-262 does: a line's spellings are one
/// set, and a lone `General_Category` value is not some binary property the
/// engine's loose lookup found first.
#[test]
fn each_spelling_ecma_262_reads_is_the_property_it_names() {
    // Each table with the forms that read it, the first being the reference
    // the line's every spelling, in every form, must equal.
    let mut uncompiled = Vec::new();
    for (table, forms) in [
        (
            super::GENERAL_CATEGORY,
            &["gc=", "General_Category=", ""][..],
        ),
        (super::BINARY_PROPERTY, &[""][..]),
        (super::SCRIPT, &["sc=", "Script="][..]),
        (super::SCRIPT, &["scx=", "Script_Extensions="][..]),
    ] {
        for line in table.lines() {
            let value = line.split(' ').next().expect("a line holds a value");
            let reference = format!(r"\p{{{}{value}}}", forms[0]);
            // A property the engine lacks is refused as that, in every
            // spelling, and never as a misspelling.
            if translate(&reference).is_err() {
                uncompiled.push(value);
                for spelling in line.split(' ') {
                    for form in forms {
                        let pattern = format!(r"\p{{{form}{spelling}}}");
                        let reason = translate(&pattern).expect_err(&pattern);
                        assert!(reason.contains("cannot compile"), "{pattern}: {reason}");
                    }
                }
                continue;
            }
            let reference = hir(&reference);
            for spelling in line.split(' ') {
                for form in forms {
                    let pattern = format!(r"\p{{{form}{spelling}}}");
                    assert_eq!(hir(&pattern), reference, "`{pattern}`");
                }
            }
        }
    }
    // No surrogate is a `char`, the engine reads no NFKC property, and its
    // script tables leave out the two scripts no character is assigned.
    assert_eq!(
        uncompiled,
        [
            "Cs",
            "Changes_When_NFKC_Casefolded",
            "Katakana_Or_Hiragana",
            "Unknown",
            "Katakana_Or_Hiragana",
            "Unknown"
        ]
    );
}

/// ECMA-262 admits `\-` only inside a class, where the engine agrees.
#[test]
fn an_escaped_hyphen_is_refused_outside_a_class() {
    let reason = translate(r"a\-b").expect_err(r"`\-` outside a class");
    assert!(
        reason.contains(r"`\-`, an escape ECMA-262 refuses"),
        "{reason}"
    );
    // A literal `-`, not the range `a-b`.
    assert!(matches(r"[a\-b]", "-"));
    assert!(!matches(r"[a\-c]", "b"));
}

#[test]
fn every_dialect_refusal_has_a_case() {
    // The definition of `not_ecma` is the one mention that is not a site.
    let sites = include_str!("../pattern.rs").matches("not_ecma(").count() - 1;
    assert_eq!(refusals().len(), sites);
}

/// What ECMA-262 has and the engine does not is refused as that, and what is
/// no regular expression at all as that.
#[test]
fn a_pattern_the_engine_cannot_run_is_refused() {
    for pattern in [
        "a(?=b)",
        "a(?!b)",
        "(?<=a)b",
        "(?<!a)b",
        r"(a)\1",
        r"(a)\12",
        r"(a)(b)(c)(d)(e)(f)(g)(h)\8",
    ] {
        let reason = translate(pattern).expect_err(pattern);
        assert!(
            reason.contains("lookaround and backreferences"),
            "{pattern}: {reason}"
        );
    }

    for pattern in ["(", "a{,3}", "[b-a]"] {
        let reason = translate(pattern).expect_err(pattern);
        assert!(
            reason.contains("not a regular expression"),
            "{pattern}: {reason}"
        );
    }

    let reason = translate(r"(?:\w{1000}){1000}").expect_err("past the engine's size limit");
    assert!(reason.contains("cannot compile"), "{reason}");
}
