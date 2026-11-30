use crate::model::paths::{
    item::PathItem,
    method::Method,
    operation::Operation,
    template::{InvalidPathTemplate, PathTemplate},
};

#[test]
fn a_template_exposes_its_variables_in_order() {
    let template = PathTemplate::parse("/users/{id}/posts/{postId}").expect("valid");
    assert_eq!(template.variables(), ["id", "postId"]);
}

#[test]
fn a_template_without_variables_is_valid() {
    let template = PathTemplate::parse("/health").expect("valid");
    assert_eq!(template.variables(), [] as [String; 0]);
    assert_eq!(template.normalized(), "/health");
}

#[test]
fn templates_must_begin_with_a_slash() {
    assert!(matches!(
        PathTemplate::parse("users/{id}"),
        Err(InvalidPathTemplate::MissingLeadingSlash(_))
    ));
}

#[test]
fn braces_must_balance() {
    assert!(matches!(
        PathTemplate::parse("/users/{id"),
        Err(InvalidPathTemplate::UnbalancedBraces(_))
    ));
    assert!(matches!(
        PathTemplate::parse("/users/id}"),
        Err(InvalidPathTemplate::UnbalancedBraces(_))
    ));
    assert!(matches!(
        PathTemplate::parse("/users/{{id}"),
        Err(InvalidPathTemplate::UnbalancedBraces(_))
    ));
}

#[test]
fn an_empty_expression_is_rejected() {
    assert!(matches!(
        PathTemplate::parse("/users/{}"),
        Err(InvalidPathTemplate::EmptyExpression(_))
    ));
}

#[test]
fn a_variable_may_not_repeat_within_one_template() {
    assert!(matches!(
        PathTemplate::parse("/a/{id}/b/{id}"),
        Err(InvalidPathTemplate::DuplicateVariable { .. })
    ));
}

#[test]
fn query_strings_and_fragments_are_not_paths() {
    assert!(matches!(
        PathTemplate::parse("/users?page=1"),
        Err(InvalidPathTemplate::NotAPath(_))
    ));
    assert!(matches!(
        PathTemplate::parse("/users#top"),
        Err(InvalidPathTemplate::NotAPath(_))
    ));
    assert!(matches!(
        PathTemplate::parse("/items/{id}?x"),
        Err(InvalidPathTemplate::NotAPath(_))
    ));
}

#[test]
fn a_query_or_fragment_delimiter_inside_an_expression_is_part_of_the_name() {
    // `template-expression-param-name` excludes only `{` and `}`, so `?` and
    // `#` between braces name a variable rather than end the path.
    let query = PathTemplate::parse("/items/{a?b}").expect("valid");
    assert_eq!(query.variables(), ["a?b"]);

    let fragment = PathTemplate::parse("/items/{a#b}").expect("valid");
    assert_eq!(fragment.variables(), ["a#b"]);

    // After an unclosed `{` the delimiter still counts as inside the
    // expression, so the missing `}` is the reported mistake.
    for unclosed in ["/a/{b?c", "/a/{b#c"] {
        assert!(
            matches!(
                PathTemplate::parse(unclosed),
                Err(InvalidPathTemplate::UnbalancedBraces(_))
            ),
            "{unclosed}"
        );
    }
}

/// RFC 3986's `pchar` (section 3.3), transcribed from its ABNF rather than
/// from the parser: `unreserved` (section 2.3), `sub-delims` (section 2.2),
/// `:` and `@`. `pct-encoded` begins with `%`, which the sweep reads apart.
const PCHAR: &str =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~!$&'()*+,;=:@";

/// Every ASCII character, between two literal ones, is read as the path
/// grammar reads it: `pchar` and the segment separator parse; `%` must open
/// a triple; `?` and `#` end the path; a brace is an expression's; anything
/// else is refused by the character itself.
#[test]
fn each_ascii_character_in_a_literal_is_read_as_the_path_grammar_reads_it() {
    for character in '\0'..='\x7f' {
        let raw = format!("/a{character}b");
        let expected = match character {
            _ if PCHAR.contains(character) => Ok(()),
            '/' => Ok(()),
            '%' => Err(InvalidPathTemplate::MalformedPercentEncoding(raw.clone())),
            '?' | '#' => Err(InvalidPathTemplate::NotAPath(raw.clone())),
            '{' | '}' => Err(InvalidPathTemplate::UnbalancedBraces(raw.clone())),
            _ => Err(InvalidPathTemplate::IllegalLiteralCharacter {
                template: raw.clone(),
                character,
            }),
        };
        assert_eq!(
            PathTemplate::parse(raw.as_str()).map(|_| ()),
            expected,
            "{character:?}"
        );
    }
}

/// `pchar` is ASCII; anything else must arrive percent-encoded, and is
/// refused by the character itself.
#[test]
fn a_non_ascii_literal_character_is_refused_by_name() {
    assert_eq!(
        PathTemplate::parse("/café"),
        Err(InvalidPathTemplate::IllegalLiteralCharacter {
            template: "/café".to_owned(),
            character: 'é',
        })
    );
    assert_eq!(
        PathTemplate::parse("/caf%C3%A9").map(|template| template.as_str().to_owned()),
        Ok("/caf%C3%A9".to_owned())
    );
}

#[test]
fn a_percent_must_introduce_an_encoded_triple() {
    for raw in ["/users/%", "/users/%2", "/users/%zz", "/users/%2z"] {
        assert!(
            matches!(
                PathTemplate::parse(raw),
                Err(InvalidPathTemplate::MalformedPercentEncoding(_))
            ),
            "`{raw}` should not parse"
        );
    }
}

#[test]
fn a_variable_name_may_hold_anything_but_a_brace() {
    // The grammar's `template-expression-param-name` is every Unicode
    // character except `{` and `}`, so the model stays permissive. Kynos's
    // narrower routing contract is enforced above this type, not inside it.
    let template = PathTemplate::parse("/assets/{*path}").expect("valid");
    assert_eq!(template.variables(), ["*path"]);

    let spaced = PathTemplate::parse("/users/{user id}").expect("valid");
    assert_eq!(spaced.variables(), ["user id"]);
}

#[test]
fn a_path_segment_is_never_empty() {
    // `path-segment = 1*( path-literal / template-expression )`, so a segment
    // always holds something.
    for raw in ["//", "//users", "/users//posts", "/users//"] {
        assert!(
            matches!(
                PathTemplate::parse(raw),
                Err(InvalidPathTemplate::EmptySegment(_))
            ),
            "`{raw}` should not parse"
        );
    }
}

#[test]
fn the_root_and_a_trailing_slash_are_still_paths() {
    // The final segment is optional in the grammar, so `/` and `/users/` are
    // both well formed — and they are different paths, which is the point of
    // the trailing-slash policy being an application-level decision.
    assert_eq!(PathTemplate::parse("/").expect("valid").as_str(), "/");
    assert_eq!(
        PathTemplate::parse("/users/").expect("valid").as_str(),
        "/users/"
    );
    assert_eq!(
        PathTemplate::parse("/users/{id}/").expect("valid").as_str(),
        "/users/{id}/"
    );
}

/// A variable name may hold a `/`, so segmenting cannot simply split on one.
#[test]
fn a_slash_inside_an_expression_does_not_open_a_segment() {
    let template = PathTemplate::parse("/files/{a/b}").expect("valid");
    assert_eq!(template.variables(), ["a/b"]);

    // Nor are two of them an empty segment.
    let template = PathTemplate::parse("/files/{a//b}").expect("valid");
    assert_eq!(template.variables(), ["a//b"]);
}

#[test]
fn a_stray_closing_brace_reads_as_unbalanced_wherever_it_is() {
    // Before the first expression and after the last are the same mistake, so
    // they must not produce two different diagnostics.
    assert!(matches!(
        PathTemplate::parse("/a}/b/{id}"),
        Err(InvalidPathTemplate::UnbalancedBraces(_))
    ));
    assert!(matches!(
        PathTemplate::parse("/{id}/a}"),
        Err(InvalidPathTemplate::UnbalancedBraces(_))
    ));
}

#[test]
fn templates_differing_only_in_variable_name_normalize_alike() {
    let left = PathTemplate::parse("/pets/{petId}").expect("valid");
    let right = PathTemplate::parse("/pets/{name}").expect("valid");
    assert_ne!(left, right);
    assert_eq!(left.normalized(), right.normalized());
}

#[test]
fn prefixing_concatenates_and_revalidates() {
    let template = PathTemplate::parse("/users/{id}").expect("valid");
    let prefixed = template.with_prefix("/v1").expect("valid");
    assert_eq!(prefixed.as_str(), "/v1/users/{id}");

    // The prefix reintroduces `id`, which the combined template forbids.
    assert!(matches!(
        template.with_prefix("/tenants/{id}"),
        Err(InvalidPathTemplate::DuplicateVariable { .. })
    ));
}

#[test]
fn a_trailing_slash_on_the_prefix_does_not_double_up() {
    let template = PathTemplate::parse("/users").expect("valid");
    assert_eq!(
        template.with_prefix("/v1/").expect("valid").as_str(),
        "/v1/users"
    );
}

/// An extension keeps a Paths Object from being empty without declaring a
/// path in it.
#[test]
fn an_extension_fills_paths_without_declaring_one() {
    use crate::model::paths::Paths;

    let mut paths = Paths::new();
    assert!(paths.is_empty());
    assert!(!paths.declares_a_path());

    paths.extensions.insert("x-owner", "orders");
    assert!(!paths.is_empty());
    assert!(!paths.declares_a_path());

    let mut paths = Paths::new();
    paths.insert(
        &PathTemplate::parse("/orders").expect("valid"),
        PathItem::new(),
    );
    assert!(!paths.is_empty());
    assert!(paths.declares_a_path());
}

#[test]
fn operations_are_addressed_by_method() {
    let item = PathItem::new().with_operation(Method::Get, Operation::new("listUsers"));
    assert!(item.operation(Method::Get).is_some());
    assert!(item.operation(Method::Post).is_none());
    assert_eq!(item.operations().count(), 1);
}

/// Every fixed-method slot is reached, in `Method::all` order, and an edit
/// through the iterator lands on the operation the item holds.
#[test]
fn operations_mut_reaches_every_method_slot_in_order() {
    let mut item = EVERY_METHOD.iter().fold(PathItem::new(), |item, &method| {
        item.with_operation(method, Operation::new(method.as_wire_str()))
    });

    let visited: Vec<String> = item
        .operations_mut()
        .map(|operation| {
            operation.summary = Some("edited".to_owned());
            operation.operation_id.clone().expect("set above")
        })
        .collect();

    let expected: Vec<&str> = EVERY_METHOD
        .iter()
        .map(|method| method.as_wire_str())
        .collect();
    assert_eq!(visited, expected);
    for &method in EVERY_METHOD {
        let operation = item.operation(method).expect("declared above");
        assert_eq!(operation.summary.as_deref(), Some("edited"), "{method:?}");
    }
}

#[test]
fn operations_mut_skips_undeclared_methods() {
    let mut item = PathItem::new().with_operation(Method::Post, Operation::new("create"));
    let visited: Vec<_> = item
        .operations_mut()
        .map(|operation| operation.operation_id.clone())
        .collect();
    assert_eq!(visited, [Some("create".to_owned())]);
    assert_eq!(PathItem::new().operations_mut().count(), 0);
}

/// 3.2's additional operations follow the fixed ones, in insertion order.
#[cfg(feature = "openapi32")]
#[test]
fn operations_mut_includes_additional_operations_after_the_fixed_ones() {
    let mut item = PathItem::new().with_operation(Method::Get, Operation::new("get"));
    for name in ["PROPFIND", "COPY"] {
        item.additional_operations
            .insert(name.to_owned(), Box::new(Operation::new(name)));
    }

    for operation in item.operations_mut() {
        operation.deprecated = Some(true);
    }

    let visited: Vec<_> = item
        .operations_mut()
        .map(|operation| operation.operation_id.clone().expect("set above"))
        .collect();
    assert_eq!(visited, ["get", "PROPFIND", "COPY"]);
    assert!(
        item.additional_operations
            .values()
            .all(|operation| operation.deprecated == Some(true))
    );
}

#[test]
fn the_method_list_is_complete() {
    assert_eq!(Method::all(), EVERY_METHOD);
}

/// Every method with a dedicated Path Item field, transcribed rather than read
/// from [`Method::all`], so a variant dropped from that list fails here.
const EVERY_METHOD: &[Method] = &[
    Method::Get,
    Method::Put,
    Method::Post,
    Method::Delete,
    Method::Options,
    Method::Head,
    Method::Patch,
    Method::Trace,
    #[cfg(feature = "openapi32")]
    Method::Query,
];

/// A method's two spellings: the HTTP token, and the Path Item field name.
///
/// They are different mappings — `as_wire_str` is uppercase and serde's
/// `rename_all = "lowercase"` is not — and each was previously checked against
/// itself. `from_wire_str` was compared to `as_wire_str`, which is one table
/// read twice, so two spellings swapped between variants agreed in both
/// directions; and of the nine field names, one was pinned.
///
/// An exhaustive match, so a method added to [`Method`] stops this file
/// compiling until both of its spellings are written down.
fn spellings(method: Method) -> (&'static str, &'static str) {
    match method {
        Method::Get => ("GET", "get"),
        Method::Put => ("PUT", "put"),
        Method::Post => ("POST", "post"),
        Method::Delete => ("DELETE", "delete"),
        Method::Options => ("OPTIONS", "options"),
        Method::Head => ("HEAD", "head"),
        Method::Patch => ("PATCH", "patch"),
        Method::Trace => ("TRACE", "trace"),
        #[cfg(feature = "openapi32")]
        Method::Query => ("QUERY", "query"),
    }
}

#[test]
fn every_method_carries_the_two_spellings_the_specification_gives_it() {
    for &method in EVERY_METHOD {
        let (token, field) = spellings(method);

        assert_eq!(method.as_wire_str(), token, "{method:?} as a method token");
        assert_eq!(method.to_string(), token, "{method:?} rendered");
        assert_eq!(
            Method::from_wire_str(token),
            Some(method),
            "{token} parsed back"
        );

        assert_eq!(
            serde_json::to_value(method).expect("a method is representable"),
            serde_json::Value::String(field.to_owned()),
            "{method:?} as a Path Item field"
        );
        assert_eq!(
            serde_json::from_value::<Method>(serde_json::Value::String(field.to_owned()))
                .expect("a field name the model writes, the model reads"),
            method,
            "{field} read back"
        );
        assert_eq!(method.field_name(), field, "{method:?}'s Path Item field");
    }
}

#[test]
fn wire_spellings_are_case_sensitive_and_closed() {
    assert_eq!(Method::from_wire_str("get"), None);
    assert_eq!(Method::from_wire_str("PROPFIND"), None);
    assert_eq!(Method::from_wire_str(""), None);
}

/// Every described method converts to `http::Method` and back.
///
/// Swept rather than sampled, because the point is that the two spellings
/// agree across the whole set — one representative would prove only that the
/// conversion exists.
#[cfg(feature = "http")]
#[test]
fn every_method_round_trips_through_the_http_crate() {
    for described in Method::all() {
        let wire: http::Method = (*described).into();
        assert_eq!(wire.as_str(), described.as_wire_str());
        assert_eq!(
            Method::try_from(&wire).expect("what we just wrote, we read"),
            *described
        );
    }
}

/// A method no Path Item field names is refused, and says which.
///
/// `PROPFIND` is an extension method: 3.2 describes one through
/// `additionalOperations`, which is a Path Item field rather than a
/// conversion, so this direction has to be fallible.
#[cfg(feature = "http")]
#[test]
fn a_method_with_no_path_item_field_is_refused() {
    let extension = http::Method::from_bytes(b"PROPFIND").expect("a valid method token");

    let error = Method::try_from(&extension).expect_err("no Path Item field names it");
    assert_eq!(error.method, "PROPFIND");
    assert!(error.to_string().contains("additionalOperations"));
}
