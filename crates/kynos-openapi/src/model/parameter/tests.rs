use crate::model::{
    parameter::{Parameter, ParameterIn, header::is_ignored_header_parameter, style::Style},
    schema::{Schema, types::SchemaType},
};

// --- The closed style/location table -------------------------------------
//
// 3.2 §"Style Values" gives the table and says "Combinations not represented
// in this table are not permitted", so the expectations below are transcribed
// from the specification rather than read back off `is_valid_for`. An oracle
// derived from the code under test agrees with it wherever both are wrong.

const ALL_STYLES: &[Style] = &[
    Style::Matrix,
    Style::Label,
    Style::Simple,
    Style::Form,
    Style::SpaceDelimited,
    Style::PipeDelimited,
    Style::DeepObject,
    #[cfg(feature = "openapi32")]
    Style::Cookie,
];

const ALL_LOCATIONS: &[ParameterIn] = &[
    ParameterIn::Query,
    ParameterIn::Header,
    ParameterIn::Path,
    ParameterIn::Cookie,
    #[cfg(feature = "openapi32")]
    ParameterIn::Querystring,
];

/// The `in` column of the specification's table, verbatim.
///
/// The match is exhaustive, so a style added to [`Style`] stops this file
/// compiling until the specification's row for it is written down.
fn permitted_locations(style: Style) -> &'static [ParameterIn] {
    match style {
        Style::Matrix | Style::Label => &[ParameterIn::Path],
        Style::Simple => &[ParameterIn::Path, ParameterIn::Header],
        Style::Form => &[ParameterIn::Query, ParameterIn::Cookie],
        Style::SpaceDelimited | Style::PipeDelimited | Style::DeepObject => &[ParameterIn::Query],
        #[cfg(feature = "openapi32")]
        Style::Cookie => &[ParameterIn::Cookie],
    }
}

#[test]
fn the_style_location_table_is_closed() {
    for &style in ALL_STYLES {
        for &location in ALL_LOCATIONS {
            let permitted = permitted_locations(style).contains(&location);
            assert_eq!(
                style.is_valid_for(location),
                permitted,
                "{style:?} at {location:?}: the specification says {}",
                if permitted {
                    "permitted"
                } else {
                    "not permitted"
                }
            );
        }
    }
}

/// Both lists cover their enum.
///
/// A `const` list cannot be checked for completeness by the compiler, so it is
/// checked against the source — the same instrument `tests/wire.rs` and the
/// `SpecError` ledger use.
#[test]
fn the_style_and_location_lists_are_complete() {
    /// Variants of `name` that are compiled into *this* build.
    ///
    /// The gated ones have to be skipped when their feature is off, or the
    /// count is of the source rather than of the enum the test can see.
    fn variants_of(source: &str, name: &str) -> usize {
        let body = source
            .split_once(&format!("pub enum {name} {{"))
            .expect("the enum is declared in this file")
            .1
            .split_once("\n}")
            .expect("and closed")
            .0;

        let mut count = 0;
        let mut gated = false;
        for line in body.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("#[cfg(feature = \"openapi32\")]") {
                gated = true;
                continue;
            }
            if trimmed.starts_with(|c: char| c.is_ascii_uppercase()) && trimmed.ends_with(',') {
                if !gated || cfg!(feature = "openapi32") {
                    count += 1;
                }
                gated = false;
            }
        }
        count
    }

    let styles = include_str!("style.rs");
    assert_eq!(variants_of(styles, "Style"), ALL_STYLES.len());
    assert_eq!(
        variants_of(include_str!("mod.rs"), "ParameterIn"),
        ALL_LOCATIONS.len()
    );
}

/// A violation names a style or location by `as_str`, so it must be the
/// spelling the description itself carries.
#[test]
fn styles_and_locations_are_named_as_a_description_spells_them() {
    for &style in ALL_STYLES {
        assert_eq!(
            serde_json::to_value(style).expect("a style serializes"),
            style.as_str(),
            "{style:?}"
        );
    }
    for &location in ALL_LOCATIONS {
        assert_eq!(
            serde_json::to_value(location).expect("a location serializes"),
            location.as_str(),
            "{location:?}"
        );
        assert_eq!(location.to_string(), location.as_str(), "{location:?}");
    }
}

#[test]
fn style_defaults_follow_the_parameter_location() {
    for &location in ALL_LOCATIONS {
        // The four the specification gives a default for, transcribed from
        // `references/3.2.0.md:817`. It gives none for `querystring`, since
        // `style` "MUST NOT be used with `in: "querystring"`": the model
        // answers `form` so `effective_style` stays total, and validation
        // refuses such a parameter for lacking `content` regardless.
        let expected = match location {
            ParameterIn::Query | ParameterIn::Cookie => Style::Form,
            ParameterIn::Path | ParameterIn::Header => Style::Simple,
            #[cfg(feature = "openapi32")]
            ParameterIn::Querystring => Style::Form,
        };
        assert_eq!(Style::default_for(location), expected, "{location:?}");
    }
}

#[test]
fn explode_defaults_to_true_for_the_two_styles_that_pair_names_with_values() {
    // "When `style` is `form` or `cookie`, the default value is `true`. For all
    // other styles, the default value is `false`."
    for &style in ALL_STYLES {
        let expected = match style {
            Style::Form => true,
            #[cfg(feature = "openapi32")]
            Style::Cookie => true,
            _ => false,
        };
        assert_eq!(
            style.default_explode(),
            expected,
            "{style:?} should default `explode` to {expected}"
        );
    }
}

#[test]
fn effective_style_and_explode_fall_back_to_defaults() {
    let parameter = Parameter::query("tags", Schema::of_type(SchemaType::Array));
    assert_eq!(parameter.effective_style(), Some(Style::Form));
    assert_eq!(parameter.effective_explode(), Some(true));
}

/// A stated style with no stated `explode` takes that style's default, not
/// the location's: a query parameter is `form` by default and would explode,
/// so every other stated style shows the fallback reads the style.
#[test]
fn a_stated_style_without_explode_takes_the_styles_default() {
    use crate::model::parameter::ParameterShape;

    for &style in ALL_STYLES {
        let mut parameter = Parameter::query("tags", Schema::of_type(SchemaType::Array));
        if let ParameterShape::Schema {
            style: stated,
            explode,
            ..
        } = parameter.shape_mut()
        {
            *stated = Some(style);
            *explode = None;
        }

        // "When `style` is `form` or `cookie`, the default value is `true`."
        let expected = match style {
            Style::Form => true,
            #[cfg(feature = "openapi32")]
            Style::Cookie => true,
            _ => false,
        };
        assert_eq!(parameter.effective_style(), Some(style), "{style:?}");
        assert_eq!(parameter.effective_explode(), Some(expected), "{style:?}");
    }
}

#[test]
fn a_content_described_parameter_has_no_style_to_report() {
    use crate::model::body::media_type::MediaType;

    let parameter = Parameter::with_content(
        "filter",
        ParameterIn::Query,
        "application/json",
        MediaType::default(),
    );

    // Not "the default style" -- no style at all. `style` is a schema-side
    // field, and a content-described parameter has no place to put one.
    assert_eq!(parameter.style(), None);
    assert_eq!(parameter.effective_style(), None);
    assert_eq!(parameter.effective_explode(), None);
    assert!(parameter.schema().is_none());
    assert_eq!(
        parameter.content().map(|(name, _)| name),
        Some("application/json")
    );
}

#[test]
fn a_parameter_describing_its_value_twice_or_not_at_all_is_refused() {
    let neither = serde_json::from_value::<Parameter>(serde_json::json!({
        "name": "a",
        "in": "query",
    }))
    .expect_err("one of `schema` and `content` is required");
    assert_eq!(
        neither.to_string(),
        "one of `schema` and `content` is required"
    );

    let both = serde_json::from_value::<Parameter>(serde_json::json!({
        "name": "a",
        "in": "query",
        "schema": true,
        "content": {"application/json": {}},
    }))
    .expect_err("`schema` and `content` are mutually exclusive");
    assert_eq!(
        both.to_string(),
        "`schema` and `content` are mutually exclusive"
    );

    let two = serde_json::from_value::<Parameter>(serde_json::json!({
        "name": "a",
        "in": "query",
        "content": {"application/json": {}, "text/plain": {}},
    }))
    .expect_err("`content` must hold exactly one entry");
    assert_eq!(
        two.to_string(),
        "`content` must hold exactly one entry, found 2"
    );
}

#[test]
fn a_parameter_shown_both_ways_at_once_is_refused() {
    let error = serde_json::from_value::<Parameter>(serde_json::json!({
        "name": "a",
        "in": "query",
        "schema": true,
        "example": 1,
        "examples": {"one": {"value": 1}},
    }))
    .expect_err("`example` is exclusive with `examples`");

    assert_eq!(
        error.to_string(),
        "`example` and `examples` are mutually exclusive"
    );
}

#[test]
fn a_header_declaring_any_other_style_is_refused() {
    use crate::model::parameter::header::Header;

    // The specification gives a header one legal style, so the others are not
    // a combination to report but a word `HeaderStyle` cannot read.
    for style in ALL_STYLES.iter().filter(|&&style| style != Style::Simple) {
        let style = style.as_str();
        let json = format!(r#"{{"schema":true,"style":"{style}"}}"#);
        let error = serde_json::from_str::<Header>(&json)
            .expect_err("`simple` is the only style a header may declare");

        assert!(
            error.to_string().contains("simple"),
            "the error for `{style}` should name the style that is legal, got: {error}"
        );
    }
}

#[test]
fn a_header_states_or_omits_the_only_style_it_may_declare() {
    use crate::model::parameter::{header::Header, style::HeaderStyle};

    // Stating `simple` and leaving it out are different descriptions of the
    // same serialization, and each writes the shape it was given.
    let stated =
        Header::new(Schema::of_type(SchemaType::String)).with_style(HeaderStyle::Simple, false);
    assert_eq!(stated.style(), Some(HeaderStyle::Simple));
    assert_eq!(
        serde_json::to_value(&stated).expect("serializable"),
        serde_json::json!({"style": "simple", "explode": false, "schema": {"type": "string"}})
    );

    let absent = Header::new(Schema::of_type(SchemaType::String));
    assert_eq!(absent.style(), None);
    assert_eq!(
        serde_json::to_value(&absent).expect("serializable"),
        serde_json::json!({"schema": {"type": "string"}})
    );
}

#[test]
fn a_content_described_header_has_no_style_to_set() {
    use crate::model::{
        body::media_type::MediaType,
        parameter::{header::Header, style::HeaderStyle},
    };

    // The same reason a content-described parameter has none: `style` lives in
    // the schema variant, so there is nowhere for this call to write.
    let header = Header::with_content("text/plain", MediaType::default())
        .with_style(HeaderStyle::Simple, true);

    assert_eq!(header.style(), None);
    assert_eq!(
        serde_json::to_value(&header).expect("serializable"),
        serde_json::json!({"content": {"text/plain": {}}})
    );
}

#[test]
fn a_header_shown_both_ways_at_once_is_refused() {
    use crate::model::parameter::header::Header;

    let error = serde_json::from_value::<Header>(serde_json::json!({
        "schema": true,
        "example": 1,
        "examples": {"one": {"value": 1}},
    }))
    .expect_err("`example` is exclusive with `examples`");

    assert_eq!(
        error.to_string(),
        "`example` and `examples` are mutually exclusive"
    );
}

#[test]
fn the_two_forms_of_example_replace_each_other() {
    use crate::model::example::Example;

    let named = Parameter::query("page", Schema::of_type(SchemaType::Integer))
        .with_example(1)
        .with_named_example("first", Example::new(1));
    assert!(named.example().is_none());
    assert!(named.named_examples().is_some_and(|named| named.len() == 1));

    let inline = Parameter::query("page", Schema::of_type(SchemaType::Integer))
        .with_named_example("first", Example::new(1))
        .with_example(1);
    assert!(inline.named_examples().is_none());
    assert!(inline.example().is_some());
}

#[test]
fn a_header_is_shown_one_way_and_answers_only_for_it() {
    use crate::model::{
        example::{Example, Examples},
        parameter::header::Header,
        reference::RefOr,
    };

    let header = || Header::new(Schema::of_type(SchemaType::Integer));
    assert_eq!(header().examples(), None);

    let inline = header()
        .with_named_example("first", Example::new(1))
        .with_example(2);
    assert_eq!(inline.examples(), Some(&Examples::Inline(2.into())));
    assert_eq!(inline.example(), Some(&2.into()));
    assert_eq!(inline.named_examples(), None);

    let named = header()
        .with_example(2)
        .with_named_example("first", Example::new(1));
    assert_eq!(named.example(), None);
    assert_eq!(
        named
            .named_examples()
            .and_then(|examples| examples.get("first")),
        Some(&RefOr::Item(Example::new(1)))
    );
}

/// `allowReserved` sits beside `schema`, so it is read where a description
/// states it and a content-described parameter has none.
#[test]
fn a_parameter_allows_reserved_characters_only_as_its_schema_states() {
    for (stated, expected) in [
        (
            serde_json::json!({ "schema": true, "allowReserved": true }),
            Some(true),
        ),
        (
            serde_json::json!({ "schema": true, "allowReserved": false }),
            Some(false),
        ),
        (serde_json::json!({ "schema": true }), None),
        (serde_json::json!({ "content": { "text/plain": {} } }), None),
    ] {
        let mut json = stated.clone();
        json["name"] = "q".into();
        json["in"] = "query".into();
        let parameter: Parameter = serde_json::from_value(json).expect("a parameter");

        assert_eq!(parameter.allow_reserved(), expected, "{stated}");
    }
}

#[test]
fn headers_the_spec_ignores_are_recognized_case_insensitively() {
    assert!(is_ignored_header_parameter("Authorization"));
    assert!(is_ignored_header_parameter("content-type"));
    assert!(is_ignored_header_parameter("ACCEPT"));
    assert!(!is_ignored_header_parameter("X-Request-Id"));
}
