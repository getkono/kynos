use crate::route::{args::RouteArgs, attrs::split_doc, uri::endpoint_uri_impl};

fn lines(input: &[&str]) -> Vec<String> {
    input.iter().map(|line| (*line).to_owned()).collect()
}

/// Splitting a doc comment into its summary and its description.
///
/// The sweep below proves the split is total over every arrangement of blank
/// lines; the cases after it pin the characters the two halves are joined with.
/// Neither restates the other: the sweep reads words and never looks at the
/// separators, and the cases fix separators the sweep cannot see.
mod doc_comments {
    use super::{lines, split_doc};

    /// The whitespace-separated words of a half, absent or not.
    ///
    /// Blind to the join character on purpose, so that this and the cases below
    /// divide the work rather than share it.
    fn words(text: Option<&str>) -> Vec<String> {
        text.map(|text| text.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// Every arrangement of blank and non-blank lines, up to five lines.
    ///
    /// The expectation is built from the pattern rather than from `split_doc`:
    /// each non-blank line carries a word naming its own index, so where a word
    /// comes out says which half claimed it. Five lines is enough to hold a
    /// leading blank, a trailing blank, and a doubled blank between two
    /// paragraphs at the same time, which are the arrangements that differ.
    ///
    /// A sweep rather than a sampled property: the space is 2^5 patterns, and
    /// enumerating it is total where drawing from it would not be.
    #[test]
    fn every_arrangement_of_blank_lines_splits_without_losing_a_word() {
        for width in 0..=5usize {
            for pattern in 0..(1usize << width) {
                let blank: Vec<bool> = (0..width).map(|bit| pattern & (1 << bit) != 0).collect();
                let rendered: Vec<String> = blank
                    .iter()
                    .enumerate()
                    .map(|(index, &is_blank)| {
                        // Whitespace rather than "", so that a line that only
                        // looks blank is swept too.
                        if is_blank {
                            "  ".to_owned()
                        } else {
                            format!(" w{index}")
                        }
                    })
                    .collect();

                let (summary, description) = split_doc(&rendered);

                // The first paragraph is whatever precedes the first blank line,
                // so every line before it is non-blank by construction.
                let boundary = blank.iter().position(|&is_blank| is_blank).unwrap_or(width);
                let expected_summary: Vec<String> =
                    (0..boundary).map(|index| format!("w{index}")).collect();
                let expected_description: Vec<String> = ((boundary + 1)..width)
                    .filter(|index| !blank[*index])
                    .map(|index| format!("w{index}"))
                    .collect();

                assert_eq!(
                    words(summary.as_deref()),
                    expected_summary,
                    "summary for {blank:?}"
                );
                assert_eq!(
                    words(description.as_deref()),
                    expected_description,
                    "description for {blank:?}"
                );

                // An empty half is absent, never present and blank: `Some("")`
                // would reach the description as a field that renders as an
                // empty string rather than one that is omitted.
                assert_ne!(summary.as_deref(), Some(""), "summary for {blank:?}");
                assert_ne!(
                    description.as_deref(),
                    Some(""),
                    "description for {blank:?}"
                );
            }
        }
    }

    #[test]
    fn a_single_line_doc_comment_is_all_summary() {
        let (summary, description) = split_doc(&lines(&[" Fetch a single user."]));
        assert_eq!(summary.as_deref(), Some("Fetch a single user."));
        assert_eq!(description, None);
    }

    #[test]
    fn the_first_paragraph_is_the_summary_and_the_rest_the_description() {
        let (summary, description) = split_doc(&lines(&[
            " Fetch a single user.",
            "",
            " Includes soft-deleted accounts.",
            " Requires the `users:read` scope.",
        ]));
        assert_eq!(summary.as_deref(), Some("Fetch a single user."));
        assert_eq!(
            description.as_deref(),
            Some("Includes soft-deleted accounts.\nRequires the `users:read` scope.")
        );
    }

    #[test]
    fn a_wrapped_first_paragraph_joins_into_one_summary() {
        let (summary, description) = split_doc(&lines(&[
            " Fetch a single user by",
            " its identifier.",
            "",
            " More detail.",
        ]));
        assert_eq!(
            summary.as_deref(),
            Some("Fetch a single user by its identifier.")
        );
        assert_eq!(description.as_deref(), Some("More detail."));
    }

    /// A blank line inside the description is kept, because it separates
    /// paragraphs the specification renders as written.
    #[test]
    fn a_paragraph_break_survives_into_the_description() {
        let (_, description) = split_doc(&lines(&[" Summary.", "", " First.", "", " Second."]));
        assert_eq!(description.as_deref(), Some("First.\n\nSecond."));
    }

    /// The description is CommonMark, so its indented code block, nested list
    /// item and two-space hard break survive; only the indentation every line
    /// of the comment shares is removed. The summary is plain text and stays
    /// one line.
    #[test]
    fn the_description_keeps_its_markdown_indentation() {
        let (summary, description) = split_doc(&lines(&[
            " Create a user",
            "   from a request.",
            "",
            " Example:",
            "",
            "     let user = User::new();",
            "",
            " - roles",
            "   - admin",
            "",
            " ends here  ",
            " and resumes here.",
        ]));
        assert_eq!(summary.as_deref(), Some("Create a user from a request."));
        assert_eq!(
            description.as_deref(),
            Some(
                "Example:\n\n    let user = User::new();\n\n- roles\n  - admin\n\n\
                 ends here  \nand resumes here."
            )
        );
    }

    /// A description that opens with a code block keeps its indentation,
    /// because the indentation removed is the whole comment's, not the
    /// description's own.
    #[test]
    fn a_description_opening_with_a_code_block_keeps_it() {
        let (_, description) = split_doc(&lines(&[" Summary.", "", "     cargo run"]));
        assert_eq!(description.as_deref(), Some("    cargo run"));
    }

    #[test]
    fn an_absent_doc_comment_yields_neither() {
        let (summary, description) = split_doc(&[]);
        assert_eq!(summary, None);
        assert_eq!(description, None);
    }

    #[test]
    fn trailing_blank_lines_do_not_become_an_empty_description() {
        let (summary, description) = split_doc(&lines(&[" Fetch a user.", "", "  "]));
        assert_eq!(summary.as_deref(), Some("Fetch a user."));
        assert_eq!(description, None);
    }
}

/// The typed `relative_uri` constructor emitted beside each handler, and the
/// `EndpointUri` implementation it and a `Link` both render through.
///
/// Which parameters it takes and which builder it calls are decided by whether
/// the handler extracts `Path<T>`, `Query<T>`, both or neither. Four arms, so
/// four cases: the arms differ from one another and nothing else covers them.
mod typed_uri {
    use quote::ToTokens;
    use syn::ItemFn;

    use super::endpoint_uri_impl;

    /// What the emitter decided, read back out of the expansion.
    #[derive(Debug, PartialEq, Eq)]
    struct Emission {
        /// Each `relative_uri` parameter as `name: Type`.
        parameters: Vec<String>,
        /// `EndpointUri::Params`, which a `Link` to the route takes.
        params: String,
        /// The `__private::uri` builder `EndpointUri::render` calls.
        builder: String,
        /// Whether a `const` assertion pinning the parameter names came with it.
        checks_names: bool,
    }

    /// The expansion, and the constructor inside it.
    ///
    /// Shared by the two things read out of one emission: the signature the
    /// emitter wrote, and the documentation it attached.
    fn expansion(
        function: &ItemFn,
        path: &str,
        variables: &[&str],
    ) -> (syn::File, syn::ImplItemFn) {
        let variables: Vec<String> = variables.iter().map(|name| (*name).to_owned()).collect();
        let tokens = endpoint_uri_impl(function, path, &variables).expect("a valid endpoint");
        let file: syn::File = syn::parse2(tokens).expect("the expansion parses as items");

        let constructor = only_fn(implementation(&file, false), "relative_uri");
        (file, constructor)
    }

    /// The inherent impl, or the `EndpointUri` one.
    fn implementation(file: &syn::File, of_trait: bool) -> &syn::ItemImpl {
        file.items
            .iter()
            .find_map(|item| match item {
                syn::Item::Impl(block) if block.trait_.is_some() == of_trait => Some(block),
                _ => None,
            })
            .expect("both impls")
    }

    /// The one function `block` declares, which must be `name`.
    fn only_fn(block: &syn::ItemImpl, name: &str) -> syn::ImplItemFn {
        let function = block
            .items
            .iter()
            .find_map(|item| match item {
                syn::ImplItem::Fn(function) => Some(function),
                _ => None,
            })
            .expect("a function")
            .clone();
        assert_eq!(function.sig.ident, name);
        function
    }

    /// The last segment of the path the call ending `block` names.
    fn callee(block: &syn::Block) -> String {
        let Some(syn::Stmt::Expr(syn::Expr::Call(call), None)) = block.stmts.last() else {
            panic!("the body ends in one call")
        };
        let syn::Expr::Path(callee) = call.func.as_ref() else {
            panic!("the call names a path")
        };
        callee
            .path
            .segments
            .last()
            .expect("a named callee")
            .ident
            .to_string()
    }

    /// The documentation rustdoc will read off the emitted constructor.
    ///
    /// Fragments joined the way rustdoc joins them, so a line here is a line of
    /// the rendered Markdown rather than a fragment of one.
    fn emitted_doc(function: &ItemFn, path: &str, variables: &[&str]) -> String {
        let (_, constructor) = expansion(function, path, variables);

        constructor
            .attrs
            .iter()
            .filter_map(|attribute| match &attribute.meta {
                syn::Meta::NameValue(pair) if pair.path.is_ident("doc") => match &pair.value {
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(text),
                        ..
                    }) => Some(text.value()),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<String>>()
            .join("\n")
    }

    /// Parses the expansion rather than matching its text.
    ///
    /// `quote` decides the spacing, so a `contains` over the stringified tokens
    /// breaks whenever the emitter is reformatted and passes whenever a wrong
    /// expansion happens to contain the fragment. Reading the parsed signature
    /// asks what the emitter actually decided.
    fn emitted(function: &ItemFn, path: &str, variables: &[&str]) -> Emission {
        let (file, constructor) = expansion(function, path, variables);

        let parameters = constructor
            .sig
            .inputs
            .iter()
            .map(|input| {
                let syn::FnArg::Typed(argument) = input else {
                    panic!("`relative_uri` is an associated function, not a method")
                };
                format!(
                    "{}: {}",
                    argument.pat.to_token_stream(),
                    argument.ty.to_token_stream()
                )
            })
            .collect();

        // One rendering, so `relative_uri` and a `Link` cannot disagree.
        assert_eq!(
            constructor.block.stmts.len(),
            1,
            "`relative_uri` is one call"
        );
        assert_eq!(callee(&constructor.block), "render");

        let uri = implementation(&file, true);
        let params = uri
            .items
            .iter()
            .find_map(|item| match item {
                syn::ImplItem::Type(params) if params.ident == "Params" => {
                    Some(params.ty.to_token_stream().to_string())
                }
                _ => None,
            })
            .expect("`EndpointUri::Params`");

        Emission {
            parameters,
            params,
            builder: callee(&only_fn(uri, "render").block),
            checks_names: file
                .items
                .iter()
                .any(|item| matches!(item, syn::Item::Const(_))),
        }
    }

    #[test]
    fn a_route_without_parameters_takes_none() {
        let function: ItemFn = syn::parse_quote! {
            async fn report() {}
        };

        assert_eq!(
            emitted(&function, "/reports", &[]),
            Emission {
                parameters: vec![],
                params: "()".to_owned(),
                builder: "endpoint_uri".to_owned(),
                // Nothing to check: no `Path<T>` means no names to line up.
                checks_names: false,
            }
        );
    }

    #[test]
    fn a_route_with_path_variables_takes_the_extracted_path_type() {
        let function: ItemFn = syn::parse_quote! {
            async fn report(Path(path): Path<ReportPath>) {}
        };

        assert_eq!(
            emitted(&function, "/reports/{name}", &["name"]),
            Emission {
                parameters: vec!["path: ReportPath".to_owned()],
                params: "ReportPath".to_owned(),
                builder: "endpoint_uri_with_path".to_owned(),
                checks_names: true,
            }
        );
    }

    #[test]
    fn a_route_with_a_query_extractor_takes_the_extracted_query_type() {
        let function: ItemFn = syn::parse_quote! {
            async fn report(Query(query): Query<ReportQuery>) {}
        };

        assert_eq!(
            emitted(&function, "/reports", &[]),
            Emission {
                parameters: vec!["query: ReportQuery".to_owned()],
                params: "ReportQuery".to_owned(),
                builder: "endpoint_uri_with_query".to_owned(),
                checks_names: false,
            }
        );
    }

    #[test]
    fn a_route_extracting_both_takes_both_in_that_order() {
        let function: ItemFn = syn::parse_quote! {
            async fn report(Path(path): Path<ReportPath>, Query(query): Query<ReportQuery>) {}
        };

        assert_eq!(
            emitted(&function, "/reports/{name}", &["name"]),
            Emission {
                parameters: vec![
                    "path: ReportPath".to_owned(),
                    "query: ReportQuery".to_owned(),
                ],
                params: "(ReportPath , ReportQuery)".to_owned(),
                builder: "endpoint_uri_with_path_and_query".to_owned(),
                checks_names: true,
            }
        );
    }

    /// The four shapes the emitter matches on, as `(description, handler, path,
    /// variables)`.
    fn arms() -> Vec<(&'static str, ItemFn, &'static str, &'static [&'static str])> {
        vec![
            (
                "a route with no extractors",
                syn::parse_quote!(
                    async fn report() {}
                ),
                "/reports",
                &[],
            ),
            (
                "a route extracting Path<T> only",
                syn::parse_quote!(
                    async fn report(Path(path): Path<ReportPath>) {}
                ),
                "/reports/{name}",
                &["name"],
            ),
            (
                "a route extracting Query<T> only",
                syn::parse_quote!(
                    async fn report(Query(query): Query<ReportQuery>) {}
                ),
                "/reports",
                &[],
            ),
            (
                "a route extracting both",
                syn::parse_quote!(
                    async fn report(
                        Path(path): Path<ReportPath>,
                        Query(query): Query<ReportQuery>,
                    ) {
                    }
                ),
                "/reports/{name}",
                &["name"],
            ),
        ]
    }

    /// How far a line's leading whitespace carries it, in columns.
    ///
    /// Counted in columns rather than in characters because a tab is not worth
    /// one: CommonMark advances it to the next four-column stop, so a single
    /// leading tab opens the same indented code block that eight spaces did and
    /// a character count would read it as an indent of one. A sugared `///`
    /// fragment contributes one leading space of its own, which is why the
    /// threshold is four columns rather than none.
    fn indent_columns(line: &str) -> usize {
        let mut columns = 0;
        for character in line.chars() {
            match character {
                ' ' => columns += 1,
                '\t' => columns += 4 - columns % 4,
                _ => break,
            }
        }
        columns
    }

    /// Whether two whitespace characters stand next to each other.
    ///
    /// Any two, not two spaces: a literal re-wrapped without its line breaks
    /// leaves whatever whitespace the source indentation was made of.
    fn has_doubled_whitespace(line: &str) -> bool {
        line.chars()
            .zip(line.chars().skip(1))
            .any(|(left, right)| left.is_whitespace() && right.is_whitespace())
    }

    /// Every arm's documentation renders as prose, not as a code block.
    ///
    /// Markdown reads four or more leading spaces as an indented code block, and
    /// rustdoc compiles an unannotated code block as Rust -- so an indented
    /// paragraph here is one failing doctest per route attribute in every crate
    /// that writes one, and nothing in this workspace renders this documentation
    /// to notice. Swept rather than sampled: the emitter matches on
    /// `(Option<Path<T>>, Option<Query<T>>)`, so these four rows are the set.
    ///
    /// No counter stands beside this one, unlike the diagnostics above: that set
    /// is open and a rule can be added without a case, while this one is closed
    /// by the type system -- `(Option<_>, Option<_>)` has four inhabitants and
    /// the `match` is exhaustive or it does not compile. What the type system
    /// does *not* close is this table's mapping onto those inhabitants, which is
    /// transcribed; the distinct-builder assertion at the end is what holds it,
    /// so the exhaustiveness here is asserted rather than intended.
    #[test]
    fn every_emitted_doc_line_renders_as_prose() {
        let mut builders = Vec::new();

        for (description, function, path, variables) in arms() {
            // Read the signature beside the documentation, so that the four
            // rows are held to being four *different* arms. The mapping from
            // this table onto the emitter's `match` is transcribed rather than
            // checked by the compiler: an edit to a handler here, or a change
            // to the extractor spelling `extractor_type` recognises, would
            // collapse a row onto one already swept and retire an arm from the
            // sweep silently -- `relative_doc` is shared, so the emptiness
            // assertion below would still pass.
            builders.push(emitted(&function, path, variables).builder);

            let doc = emitted_doc(&function, path, variables);
            assert!(
                !doc.is_empty(),
                "{description}: the constructor carries no documentation"
            );
            for line in doc.lines() {
                assert!(
                    indent_columns(line) < 4,
                    "{description}: `{line}` is indented four columns, which Markdown reads as a \
                     Rust code block and rustdoc then tries to compile"
                );
                assert!(
                    !has_doubled_whitespace(line.trim_start()),
                    "{description}: `{line}` carries a run of whitespace, which is what a literal \
                     re-wrapped without its line breaks looks like"
                );
            }
        }

        let mut distinct = builders.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(
            distinct.len(),
            builders.len(),
            "the rows must be four different arms, but they emit {builders:?}"
        );
    }

    /// One row per `syn::Error::new` site in `uri.rs`, counted below.
    fn cases() -> Vec<(
        &'static str,
        ItemFn,
        &'static str,
        &'static [&'static str],
        &'static str,
    )> {
        vec![
            (
                "a Path<T> extractor on a route with no variables",
                syn::parse_quote!(
                    async fn report(Path(path): Path<ReportPath>) {}
                ),
                "/reports",
                &[],
                "no path variables",
            ),
            (
                "path variables with no Path<T> extractor",
                syn::parse_quote!(
                    async fn report() {}
                ),
                "/reports/{name}",
                &["name"],
                "no Path<T> extractor",
            ),
            (
                "a Path extractor with no type argument",
                syn::parse_quote!(
                    async fn report(Path(path): Path) {}
                ),
                "/reports/{name}",
                &["name"],
                "Path needs one type argument",
            ),
            (
                "a Path extractor whose argument is not a type",
                syn::parse_quote!(
                    async fn report(Path(path): Path<'a>) {}
                ),
                "/reports/{name}",
                &["name"],
                "Path needs one type argument",
            ),
            (
                "two Path<T> extractors on one handler",
                syn::parse_quote!(
                    async fn report(Path(one): Path<A>, Path(two): Path<B>) {}
                ),
                "/reports/{name}",
                &["name"],
                "only once",
            ),
        ]
    }

    #[test]
    fn each_case_raises_the_diagnostic_it_names() {
        for (description, function, path, variables, expected) in cases() {
            let variables: Vec<String> = variables.iter().map(|name| (*name).to_owned()).collect();
            let Err(error) = endpoint_uri_impl(&function, path, &variables) else {
                panic!("{description} must be rejected");
            };
            let reported = error.to_string();
            assert!(
                reported.contains(expected),
                "{description}: expected a diagnostic containing {expected:?}, got {reported:?}"
            );
        }
    }

    #[test]
    fn every_typed_uri_diagnostic_has_a_case() {
        const SOURCE: &str = include_str!("uri.rs");

        let sites =
            SOURCE.matches("syn::Error::new(").count() + SOURCE.matches("meta.error(").count();
        assert_eq!(
            cases().len(),
            sites,
            "`uri.rs` raises {sites} diagnostic(s) and {} have a case",
            cases().len()
        );
    }
}

/// The arguments a route attribute accepts, and what it says when they are
/// wrong.
///
/// A closed key set rather than an open input space: four keys, each read once.
/// So the obligation here is one case per diagnostic, counted against the
/// source, and a sweep of the orders they may arrive in -- not a generator,
/// which would re-derive the match arms it was meant to check.
mod arguments {
    use proc_macro2::TokenStream as TokenStream2;
    use quote::quote;

    use super::RouteArgs;

    /// One row per `syn::Error::new` site in `args.rs`.
    ///
    /// Each row is the input that reaches its site and a fragment of what it
    /// says. The fragment identifies *which* diagnostic fired, not its wording:
    /// the exact text is `trybuild`'s to hold, in
    /// `crates/kynos/tests/ui/macros/`, where a reader sees it rendered.
    fn cases() -> Vec<(&'static str, TokenStream2, &'static str)> {
        vec![
            (
                "a bare word that is not `catch_panics`",
                quote!(path = "/health", nonsense),
                "expected a path string literal",
            ),
            (
                "a second tag, which would silently discard the first",
                quote!(path = "/health", tag = Users, tag = Admin),
                "already names a tag",
            ),
            (
                "a second argument of the same name, which would silently replace the first",
                quote!(
                    path = "/health",
                    operation_id = "getHealth",
                    operation_id = "health"
                ),
                "`operation_id` is already given",
            ),
            (
                "an argument no attribute reads",
                quote!(path = "/health", nonsense = "x"),
                "unknown route argument",
            ),
            (
                "a list where a value belongs",
                quote!(path = "/health", tag(Users)),
                "expected `name = value`, not a list",
            ),
            (
                "no path at all",
                quote!(operation_id = "getHealth"),
                "needs a path",
            ),
            (
                "a path that is not a string",
                quote!(path = 7),
                "expected a string literal",
            ),
            (
                "a tag that is not a path expression",
                quote!(path = "/health", tag = "Users"),
                "expected the name of a type deriving `Tag`",
            ),
            (
                "a tag naming more than one segment",
                quote!(path = "/health", tag = tags::Users),
                "expected the name of a type deriving `Tag`",
            ),
        ]
    }

    #[test]
    fn each_case_raises_the_diagnostic_it_names() {
        for (description, tokens, expected) in cases() {
            let Err(error) = RouteArgs::parse(tokens) else {
                panic!("{description} must be rejected");
            };
            let reported = error.to_string();
            assert!(
                reported.contains(expected),
                "{description}: expected a diagnostic containing {expected:?}, got {reported:?}"
            );
        }
    }

    /// A count, not a mapping.
    ///
    /// It catches the drift that happens -- a rule added without a case -- and
    /// not a case rewritten to reach a site another already covers. Two sites
    /// share a message (`expect_ident` refuses a non-path and a multi-segment
    /// path in the same words), so the rows are what distinguish them. The
    /// row for a second argument reaches `attribute::Keys::read`, whose site
    /// the `attribute` ledger counts, so it is left out here.
    #[test]
    fn every_route_argument_diagnostic_has_a_case() {
        const SOURCE: &str = include_str!("args.rs");
        const IN_ATTRIBUTE: usize = 1;

        let sites =
            SOURCE.matches("syn::Error::new(").count() + SOURCE.matches("meta.error(").count();
        let covered = cases().len() - IN_ATTRIBUTE;
        assert_eq!(
            covered, sites,
            "`args.rs` raises {sites} diagnostic(s) and {covered} have a case; an argument rule \
             added without one is a rule that can stop firing silently"
        );
    }

    /// `method` belongs to `#[kynos::operation]` alone. The shared parser must
    /// keep rejecting it, so that `#[kynos::get("/x", method = "POST")]` cannot
    /// serve one method while the description names another.
    #[test]
    fn a_per_method_attribute_rejects_a_method_argument() {
        let Err(error) = RouteArgs::parse(quote!(path = "/health", method = "POST")) else {
            panic!("a per-method attribute must not accept `method`")
        };

        assert!(error.to_string().contains("unknown route argument"));
    }

    /// Each argument is read once. The bare path literal becomes `path = ...`
    /// before this parser sees it, so `#[kynos::get("/a", path = "/b")]` is
    /// the first row; a second `tag` has its own diagnostic, counted above.
    #[test]
    fn every_argument_is_refused_a_second_time() {
        for (argument, tokens) in [
            ("path", quote!(path = "/health", path = "/status")),
            (
                "operation_id",
                quote!(path = "/health", operation_id = "a", operation_id = "b"),
            ),
            (
                "catch_panics",
                quote!(path = "/health", catch_panics, catch_panics),
            ),
            // Bare and named are one argument.
            ("head", quote!(path = "/health", head, head = "probe")),
        ] {
            let Err(error) = RouteArgs::parse(tokens) else {
                panic!("a second `{argument}` must be rejected");
            };
            assert!(
                error
                    .to_string()
                    .contains(&format!("`{argument}` is already given")),
                "{argument}: {error}"
            );
        }
    }

    #[test]
    fn catch_panics_is_a_bare_route_option() {
        let args = RouteArgs::parse(quote!(path = "/health", catch_panics))
            .expect("valid route arguments");

        assert!(args.catch_panics);
    }

    /// The arguments are read in a loop, so the order they arrive in must not
    /// change what is read. Swept over every permutation of the four rather
    /// than shown in one, because an order-dependent read is exactly the defect
    /// a single example cannot see.
    #[test]
    fn the_arguments_parse_alike_in_every_order() {
        let pieces: [TokenStream2; 4] = [
            quote!(path = "/health"),
            quote!(operation_id = "getHealth"),
            quote!(tag = Users),
            quote!(catch_panics),
        ];

        for order in permutations(&[0, 1, 2, 3]) {
            let tokens = order
                .iter()
                .map(|index| pieces[*index].clone())
                .reduce(|left, right| quote!(#left, #right))
                .expect("four pieces");

            let args = RouteArgs::parse(tokens).unwrap_or_else(|error| {
                panic!("order {order:?} must parse, got {error}");
            });

            assert_eq!(args.path.value(), "/health", "order {order:?}");
            assert_eq!(
                args.operation_id.map(|id| id.value()).as_deref(),
                Some("getHealth"),
                "order {order:?}"
            );
            assert_eq!(
                args.tag.map(|tag| tag.to_string()).as_deref(),
                Some("Users"),
                "order {order:?}"
            );
            assert!(args.catch_panics, "order {order:?}");
        }
    }

    /// Every ordering of `items`, by repeated removal.
    fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
        if items.len() <= 1 {
            return vec![items.to_vec()];
        }
        let mut orders = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let mut rest = items.to_vec();
            rest.remove(index);
            for mut tail in permutations(&rest) {
                tail.insert(0, *item);
                orders.push(tail);
            }
        }
        orders
    }
}

/// What `routes!` accepts after an operation, and what it says otherwise.
///
/// The same closed-grammar obligation as `arguments`: one case per diagnostic,
/// counted against the source, and the expansion fixed where its order is the
/// decision.
mod routes {
    use proc_macro2::TokenStream as TokenStream2;
    use quote::quote;

    use crate::route::routes::expand;

    /// One row per `syn::Error::new` site in `routes.rs`.
    fn cases() -> Vec<(&'static str, TokenStream2, &'static str)> {
        vec![
            (
                "no operation at all",
                quote!(),
                "needs at least one operation",
            ),
            (
                "a member that names no handler",
                quote!(list, (create)),
                "expected the name of a route-attributed handler",
            ),
            (
                "a builder method the attribute owns",
                quote!(list.operation_id("listAll")),
                "accepts only `.intercept(..)`",
            ),
            (
                "an attribute syn attaches to the outermost call",
                quote!(
                    #[cfg(any())]
                    list.intercept(timeout)
                ),
                "takes no attributes",
            ),
        ]
    }

    /// An attribute is refused wherever syn attaches it, so a `#[cfg]` is never
    /// silently dropped from a member it was written on.
    #[test]
    fn an_attribute_is_refused_on_every_member_form() {
        for tokens in [
            quote!(
                #[cfg(any())]
                list
            ),
            quote!(
                #[cfg(any())]
                list.intercept(timeout)
            ),
            quote!(
                #[cfg(any())]
                list.intercept(outer).intercept(inner)
            ),
        ] {
            let Err(error) = expand(tokens.clone()) else {
                panic!("`{tokens}` must be rejected");
            };
            assert!(
                error.to_string().contains("takes no attributes"),
                "`{tokens}`: got {error}"
            );
        }
    }

    /// A qualified path names an associated item, never a route-attributed
    /// handler's endpoint type, so it is refused like any other non-handler.
    #[test]
    fn a_qualified_path_names_no_handler() {
        let Err(error) = expand(quote!(<Users as Resource>::list)) else {
            panic!("a qualified path must be rejected");
        };
        assert!(
            error
                .to_string()
                .contains("expected the name of a route-attributed handler"),
            "got {error}"
        );
    }

    #[test]
    fn each_case_raises_the_diagnostic_it_names() {
        for (description, tokens, expected) in cases() {
            let Err(error) = expand(tokens) else {
                panic!("{description} must be rejected");
            };
            let reported = error.to_string();
            assert!(
                reported.contains(expected),
                "{description}: expected a diagnostic containing {expected:?}, got {reported:?}"
            );
        }
    }

    /// A count, not a mapping, as for the route arguments.
    #[test]
    fn every_routes_diagnostic_has_a_case() {
        const SOURCE: &str = include_str!("routes.rs");

        let sites =
            SOURCE.matches("syn::Error::new(").count() + SOURCE.matches("meta.error(").count();
        assert_eq!(
            cases().len(),
            sites,
            "`routes.rs` raises {sites} diagnostic(s) and {} have a case",
            cases().len()
        );
    }

    /// Interceptors land on their own member, in the order written, so the
    /// first is the outermost as on `EndpointBuilder::intercept`.
    #[test]
    fn interceptors_apply_to_their_own_member_in_the_order_written() {
        let expanded = expand(quote!(
            list,
            users::create.intercept(outer).intercept(inner)
        ))
        .expect("a well-formed member list");

        let expected = quote! {(
            ::kynos::__private::endpoint::from_meta::<_, list, _, _>(list),
            ::kynos::__private::endpoint::from_meta::<_, users::create, _, _>(users::create)
                .intercept(outer)
                .intercept(inner),
        )};
        assert_eq!(expanded.to_string(), expected.to_string());
    }

    /// `count` handlers named `h0` onward, as a `routes!` input.
    fn handlers(count: usize) -> TokenStream2 {
        let names = (0..count).map(|index| quote::format_ident!("h{index}"));
        quote!(#(#names),*)
    }

    /// Handler `index`'s member, as the expansion writes it.
    fn built(index: usize) -> TokenStream2 {
        let name = quote::format_ident!("h{index}");
        quote!(::kynos::__private::endpoint::from_meta::<_, #name, _, _>(#name))
    }

    /// `items` as one tuple.
    fn tuple(items: impl IntoIterator<Item = TokenStream2>) -> TokenStream2 {
        let items = items.into_iter();
        quote!(( #(#items,)* ))
    }

    /// The members of handlers `range` as one tuple.
    fn flat(range: std::ops::Range<usize>) -> TokenStream2 {
        tuple(range.map(built))
    }

    /// Sixteen members, the widest tuple `IntoEndpoints` takes, stay flat.
    #[test]
    fn sixteen_operations_expand_to_one_flat_tuple() {
        let expanded = expand(handlers(16)).expect("a well-formed member list");
        assert_eq!(expanded.to_string(), flat(0..16).to_string());
    }

    /// Past sixteen, members are chunked in order into tuples of sixteen, the
    /// last holding the remainder.
    #[test]
    fn past_sixteen_operations_nest_in_chunks_of_sixteen() {
        for (count, expected) in [
            (17, tuple([flat(0..16), flat(16..17)])),
            (40, tuple([flat(0..16), flat(16..32), flat(32..40)])),
        ] {
            let expanded = expand(handlers(count)).expect("a well-formed member list");
            assert_eq!(expanded.to_string(), expected.to_string(), "{count}");
        }
    }

    /// Past sixteen chunks, the chunks are nested again, so no level is ever
    /// wider than sixteen.
    #[test]
    fn past_sixteen_chunks_the_chunks_nest_again() {
        let chunks = tuple((0..16).map(|chunk| flat(chunk * 16..chunk * 16 + 16)));
        let expected = tuple([chunks, tuple([flat(256..257)])]);

        let expanded = expand(handlers(257)).expect("a well-formed member list");
        assert_eq!(expanded.to_string(), expected.to_string());
    }
}

/// `#[kynos::operation]`'s method check.
///
/// The UI suite pins the diagnostics, under `--all-features` only; this holds
/// the one answer that moves with a feature, which only `test:baseline`'s
/// build sees from the other side.
mod operation_method {
    use quote::quote;

    use crate::route::{split_method, unmountable, unmountable_in};

    #[test]
    fn query_is_mountable_exactly_under_openapi32() {
        assert_eq!(unmountable("QUERY").is_none(), cfg!(feature = "openapi32"));
    }

    /// A build without `openapi32` refuses `QUERY` whatever the model beside
    /// it was built with, and no method 3.1 has a field for.
    #[test]
    fn a_three_one_build_refuses_query_alone() {
        let refusal = unmountable_in("QUERY", false).expect("3.1 has no field for `QUERY`");
        assert!(
            refusal.contains("has no Path Item field in OpenAPI 3.1"),
            "{refusal}"
        );
        assert_eq!(unmountable_in("GET", false), None);
    }

    /// One row per `syn::Error::new` site in `mod.rs`, counted below.
    fn cases() -> Vec<(&'static str, proc_macro2::TokenStream, &'static str)> {
        vec![
            (
                "no method at all",
                quote!(path = "/health"),
                "needs `method = \"...\"`",
            ),
            (
                "a second method, which would silently replace the first",
                quote!(method = "GET", path = "/health", method = "POST"),
                "`method` is already given",
            ),
            (
                "a method the router has no Path Item field for",
                quote!(method = "PROPFIND", path = "/files"),
                "the router cannot mount `PROPFIND`",
            ),
        ]
    }

    /// More ways to the unmountable site, each answered in its own words.
    fn unmountable_cases() -> Vec<(&'static str, proc_macro2::TokenStream, &'static str)> {
        let mut cases = vec![(
            "a mountable method in the wrong case",
            quote!(method = "get", path = "/health"),
            "method names are case-sensitive, so `get` is not `GET`",
        )];
        // `QUERY` has a Path Item field only from OpenAPI 3.2 on.
        if !cfg!(feature = "openapi32") {
            cases.push((
                "`QUERY`, which OpenAPI 3.1 has no field for",
                quote!(method = "QUERY", path = "/search"),
                "`QUERY` has no Path Item field in OpenAPI 3.1; enable the `openapi32` feature",
            ));
        }
        cases
    }

    #[test]
    fn each_case_raises_the_diagnostic_it_names() {
        for (description, tokens, expected) in cases().into_iter().chain(unmountable_cases()) {
            let Err(error) = split_method(tokens) else {
                panic!("{description} must be rejected");
            };
            let reported = error.to_string();
            assert!(
                reported.contains(expected),
                "{description}: expected a diagnostic containing {expected:?}, got {reported:?}"
            );
        }
    }

    /// Under `openapi32`, `QUERY` is the one method outside the 3.1 fields
    /// that is mounted.
    #[cfg(feature = "openapi32")]
    #[test]
    fn query_is_accepted_under_openapi32() {
        let (method, _) = split_method(quote!(method = "QUERY", path = "/search"))
            .expect("`QUERY` has a Path Item field in OpenAPI 3.2");
        assert_eq!(method.value(), "QUERY");
    }

    /// A count, not a mapping, as for the route arguments, over the whole of
    /// `mod.rs`, so a site added beside `split_method` is counted too.
    #[test]
    fn every_operation_method_diagnostic_has_a_case() {
        const SOURCE: &str = include_str!("mod.rs");

        let sites =
            SOURCE.matches("syn::Error::new(").count() + SOURCE.matches("meta.error(").count();
        assert_eq!(
            cases().len(),
            sites,
            "`mod.rs` raises {sites} diagnostic(s) and {} have a case",
            cases().len()
        );
    }

    #[test]
    fn the_method_is_taken_out_of_the_shared_arguments() {
        let (method, remaining) =
            split_method(quote!(method = "PATCH", path = "/health")).expect("a method and a path");

        assert_eq!(method.value(), "PATCH");
        assert_eq!(remaining.to_string(), quote!(path = "/health").to_string());
    }
}

/// The templates a route attribute and `path!` refuse.
///
/// Both hand the template to the document model's parser, whose own tests
/// hold every way a template is malformed; what each site here owes is that
/// the parser's refusal reaches the user at all.
///
/// `emit.rs` also refuses a build without raising a `syn::Error`: it emits a
/// `compile_error!` the user's build evaluates, which its own ledger counts.
mod templates {
    use quote::quote;
    use syn::ItemFn;

    use super::RouteArgs;
    use crate::route::{emit::emit, path::expand_template};

    /// A `%` the parser refuses.
    const MALFORMED: &str = "does not introduce a percent-encoded triple";

    /// One row per `syn::Error::new` site in `emit.rs`, with the method of
    /// the attribute it is written on.
    fn emit_cases() -> Vec<(
        &'static str,
        &'static str,
        proc_macro2::TokenStream,
        &'static str,
    )> {
        vec![
            (
                "a route attribute's malformed path",
                "GET",
                quote!(path = "/files/%zz"),
                MALFORMED,
            ),
            (
                "a bare `head` beside an explicit `operation_id`",
                "GET",
                quote!(path = "/files", operation_id = "listFiles", head),
                "name the HEAD's too",
            ),
            (
                "`head` on a method that answers no HEAD",
                "POST",
                quote!(path = "/files", head = "headFiles"),
                "only a `GET` takes it",
            ),
            (
                "`head` naming the GET's own operationId",
                "GET",
                quote!(path = "/files", head = "files"),
                "names the GET's own operationId",
            ),
        ]
    }

    /// One row per `syn::Error::new` site in `path.rs`.
    fn path_cases() -> Vec<(&'static str, syn::LitStr, &'static str)> {
        vec![(
            "a malformed `path!` template",
            syn::parse_quote!("/files/%zz"),
            MALFORMED,
        )]
    }

    fn handler() -> ItemFn {
        syn::parse_quote!(
            async fn files() {}
        )
    }

    #[test]
    fn each_case_raises_the_diagnostic_it_names() {
        for (description, method, tokens, expected) in emit_cases() {
            let args = RouteArgs::parse(tokens).expect("the arguments themselves parse");
            let Err(error) = emit(method, &args, &handler()) else {
                panic!("{description} must be rejected");
            };
            let reported = error.to_string();
            assert!(
                reported.contains(expected),
                "{description}: expected a diagnostic containing {expected:?}, got {reported:?}"
            );
        }

        for (description, literal, expected) in path_cases() {
            let Err(error) = expand_template(&literal) else {
                panic!("{description} must be rejected");
            };
            let reported = error.to_string();
            assert!(
                reported.contains(expected),
                "{description}: expected a diagnostic containing {expected:?}, got {reported:?}"
            );
        }
    }

    /// The controls: a well-formed percent-encoded triple passes both.
    #[test]
    fn a_well_formed_template_is_accepted() {
        let args = RouteArgs::parse(quote!(path = "/files/%20")).expect("well-formed arguments");
        assert!(emit("GET", &args, &handler()).is_ok());
        assert!(expand_template(&syn::parse_quote!("/files/%20")).is_ok());
    }

    /// A count, not a mapping, as for the route arguments.
    #[test]
    fn every_emit_diagnostic_has_a_case() {
        const SOURCE: &str = include_str!("emit.rs");

        let sites =
            SOURCE.matches("syn::Error::new(").count() + SOURCE.matches("meta.error(").count();
        assert_eq!(
            emit_cases().len(),
            sites,
            "`emit.rs` raises {sites} diagnostic(s) and {} have a case",
            emit_cases().len()
        );
    }

    /// One row per `compile_error!` the expansion of `emit.rs` carries: the
    /// route arguments that put it there, the `cfg` it is gated on, and a
    /// fragment of what it says.
    fn guard_cases() -> Vec<(
        &'static str,
        proc_macro2::TokenStream,
        &'static str,
        &'static str,
    )> {
        vec![(
            "`catch_panics` under a panic strategy that cannot unwind",
            quote!(path = "/files", catch_panics),
            "panic = \"abort\"",
            "requires `panic = \"unwind\"`",
        )]
    }

    /// The `compile_error!` invocations in an expansion, each with its
    /// `#[cfg(..)]` predicates and its message, each asserted to name the
    /// macro by its absolute path, so no `compile_error` the user's scope
    /// declares can stand in for it.
    fn guards(expansion: proc_macro2::TokenStream) -> Vec<(Vec<String>, String)> {
        let file: syn::File = syn::parse2(expansion).expect("the expansion parses as items");
        file.items
            .into_iter()
            .filter_map(|item| match item {
                syn::Item::Macro(item)
                    if item
                        .mac
                        .path
                        .segments
                        .last()
                        .is_some_and(|segment| segment.ident == "compile_error") =>
                {
                    Some(item)
                }
                _ => None,
            })
            .map(|item| {
                let path = &item.mac.path;
                assert_eq!(
                    quote!(#path).to_string(),
                    quote!(::core::compile_error).to_string(),
                    "a guard names `compile_error!` by its absolute path"
                );
                let predicates = item
                    .attrs
                    .iter()
                    .filter(|attribute| attribute.path().is_ident("cfg"))
                    .map(|attribute| {
                        let list = attribute.meta.require_list().expect("`cfg(..)`");
                        list.tokens.to_string()
                    })
                    .collect();
                let message = item
                    .mac
                    .parse_body::<syn::LitStr>()
                    .expect("a string literal message")
                    .value();
                (predicates, message)
            })
            .collect()
    }

    #[test]
    fn each_guard_case_emits_the_guard_it_names() {
        for (description, tokens, predicate, expected) in guard_cases() {
            let args = RouteArgs::parse(tokens).expect("the arguments parse");
            let expansion = emit("GET", &args, &handler()).expect("the route expands");
            let emitted = guards(expansion);
            let [(predicates, message)] = emitted.as_slice() else {
                panic!("{description}: expected exactly one guard, got {emitted:?}");
            };
            let wanted = syn::parse_str::<proc_macro2::TokenStream>(predicate)
                .expect("a predicate")
                .to_string();
            assert_eq!(
                predicates,
                &[wanted],
                "{description}: the guard must be gated on `{predicate}` alone"
            );
            assert!(
                message.contains(expected),
                "{description}: expected a message containing {expected:?}, got {message:?}"
            );
        }
    }

    /// The control: without `catch_panics` the expansion carries no guard,
    /// so an aborting build compiles a route that propagates its panics.
    #[test]
    fn a_route_propagating_panics_emits_no_guard() {
        let args = RouteArgs::parse(quote!(path = "/files")).expect("the arguments parse");
        let expansion = emit("GET", &args, &handler()).expect("the route expands");
        assert_eq!(guards(expansion), Vec::<(Vec<String>, String)>::new());
    }

    /// A count, as for the diagnostics: a guard added without a row fails.
    #[test]
    fn every_emitted_guard_has_a_case() {
        const SOURCE: &str = include_str!("emit.rs");

        let sites = SOURCE.matches("compile_error!(").count();
        assert_eq!(
            guard_cases().len(),
            sites,
            "`emit.rs` emits {sites} `compile_error!` guard(s) and {} have a case",
            guard_cases().len()
        );
    }

    /// As for `emit.rs`.
    #[test]
    fn every_path_diagnostic_has_a_case() {
        const SOURCE: &str = include_str!("path.rs");

        let sites =
            SOURCE.matches("syn::Error::new(").count() + SOURCE.matches("meta.error(").count();
        assert_eq!(
            path_cases().len(),
            sites,
            "`path.rs` raises {sites} diagnostic(s) and {} have a case",
            path_cases().len()
        );
    }
}

/// `#[kynos::public]`: read and removed by the route attribute it is written
/// below, moved below the one it is written above, and refused anywhere else.
mod public {
    use proc_macro2::TokenStream;
    use quote::{ToTokens, quote};
    use syn::ItemFn;

    use super::RouteArgs;
    use crate::route::{attrs::expand_public, emit::emit};

    /// One row per `syn::Error::new` site in `attrs.rs`: what follows the
    /// attribute's name, the function it is written above, and a fragment of
    /// the refusal.
    fn public_cases() -> Vec<(&'static str, TokenStream, TokenStream, &'static str)> {
        vec![
            (
                "an argument",
                quote!(anonymous),
                quote!(
                    #[kynos::get("/x")]
                    async fn f() {}
                ),
                "`#[kynos::public]` takes no arguments",
            ),
            (
                "a function carrying no route attribute",
                quote!(),
                quote!(
                    async fn f() {}
                ),
                "declares an operation public, and this function is none",
            ),
            (
                "a second `#[kynos::public]`",
                quote!(),
                quote!(
                    #[kynos::get("/x")]
                    #[kynos::public]
                    async fn f() {}
                ),
                "`#[kynos::public]` is already given",
            ),
        ]
    }

    #[test]
    fn each_case_raises_the_diagnostic_it_names() {
        for (description, attribute, item, expected) in public_cases() {
            let Err(error) = expand_public(&attribute, item) else {
                panic!("{description} must be rejected");
            };
            let reported = error.to_string();
            assert!(
                reported.contains(expected),
                "{description}: expected a diagnostic containing {expected:?}, got {reported:?}"
            );
        }
    }

    /// A count, not a mapping, as for the route arguments.
    #[test]
    fn every_public_diagnostic_has_a_case() {
        const SOURCE: &str = include_str!("attrs.rs");

        let sites =
            SOURCE.matches("syn::Error::new(").count() + SOURCE.matches("meta.error(").count();
        assert_eq!(
            public_cases().len(),
            sites,
            "`attrs.rs` raises {sites} diagnostic(s) and {} have a case",
            public_cases().len()
        );
    }

    /// A `POST` route attribute's expansion over `function`.
    fn expanded(function: &ItemFn) -> syn::File {
        let args = RouteArgs::parse(quote!(path = "/sessions")).expect("the arguments parse");
        syn::parse2(emit("POST", &args, function).expect("the route expands"))
            .expect("the expansion parses as items")
    }

    /// `PUBLIC`'s value in an expansion, and whether its handler kept any
    /// attribute naming `public`, which would expand again on its own.
    fn read(file: &syn::File) -> (String, bool) {
        let mut public = None;
        let mut kept = false;
        for item in &file.items {
            match item {
                syn::Item::Fn(function) => {
                    kept = function.attrs.iter().any(|attribute| {
                        attribute
                            .path()
                            .segments
                            .last()
                            .is_some_and(|segment| segment.ident == "public")
                    });
                }
                syn::Item::Impl(block) => {
                    for member in &block.items {
                        if let syn::ImplItem::Const(constant) = member {
                            if constant.ident == "PUBLIC" {
                                public = Some(constant.expr.to_token_stream().to_string());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        (public.expect("the expansion declares `PUBLIC`"), kept)
    }

    /// Under each spelling a `use` may leave it.
    #[test]
    fn below_a_route_attribute_it_is_read_and_removed() {
        for spelling in [
            quote!(#[kynos::public]),
            quote!(#[::kynos::public]),
            quote!(#[public]),
        ] {
            let function: ItemFn =
                syn::parse2(quote!(#spelling async fn f() {})).expect("a function");
            assert_eq!(
                read(&expanded(&function)),
                ("true".to_owned(), false),
                "{spelling}"
            );
        }
    }

    /// The control: without it, `PUBLIC` is written `false`.
    #[test]
    fn without_it_the_operation_is_not_public() {
        let function: ItemFn = syn::parse2(quote!(
            #[allow(unused)]
            async fn f() {}
        ))
        .expect("a function");
        assert_eq!(read(&expanded(&function)), ("false".to_owned(), false));
    }

    /// Above one, it moves itself directly below it, where the route attribute
    /// reads it, leaving the attributes around them in place.
    #[test]
    fn above_a_route_attribute_it_moves_below_it() {
        let moved = expand_public(
            &quote!(),
            quote!(
                #[doc = "Issue a session."]
                #[kynos::post("/sessions")]
                #[allow(unused)]
                async fn f() {}
            ),
        )
        .expect("a route handler");
        let function: ItemFn = syn::parse2(moved).expect("a function");
        let order: Vec<String> = function
            .attrs
            .iter()
            .map(|attribute| attribute.path().to_token_stream().to_string())
            .collect();
        assert_eq!(
            order,
            ["doc", "kynos :: post", ":: kynos :: public", "allow"]
        );
    }

    /// An argument is refused below the route attribute too, where the route
    /// attribute reads it rather than this one.
    #[test]
    fn below_a_route_attribute_an_argument_is_refused() {
        let function: ItemFn = syn::parse2(quote!(
            #[kynos::public(anonymous)]
            async fn f() {}
        ))
        .expect("a function");
        let args = RouteArgs::parse(quote!(path = "/sessions")).expect("the arguments parse");
        let Err(error) = emit("POST", &args, &function) else {
            panic!("an argument must be rejected");
        };
        assert!(
            error
                .to_string()
                .contains("`#[kynos::public]` takes no arguments")
        );
    }
}

/// The `operationId` a `GET`'s `head` argument gives the HEAD it describes.
mod head {
    use proc_macro2::TokenStream as TokenStream2;
    use quote::{ToTokens, quote};
    use syn::ItemFn;

    use super::RouteArgs;
    use crate::route::emit::emit;

    /// The `HEAD_OPERATION_ID` the expansion of `handler` under `arguments`
    /// sets, as tokens.
    fn described(arguments: TokenStream2, handler: &ItemFn) -> String {
        constant("HEAD_OPERATION_ID", arguments, handler)
    }

    /// The constant `name` the expansion of `handler` under `arguments` sets,
    /// as tokens.
    fn constant(name: &str, arguments: TokenStream2, handler: &ItemFn) -> String {
        let args = RouteArgs::parse(arguments).expect("well-formed arguments");
        let expansion = emit("GET", &args, handler).expect("an accepted route");
        let file: syn::File = syn::parse2(expansion).expect("the expansion parses as items");
        file.items
            .iter()
            .filter_map(|item| match item {
                syn::Item::Impl(block) => Some(block),
                _ => None,
            })
            .flat_map(|block| &block.items)
            .find_map(|item| match item {
                syn::ImplItem::Const(constant) if constant.ident == name => {
                    Some(constant.expr.to_token_stream().to_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the endpoint sets `{name}`"))
    }

    /// Only an identifier the attribute chose is marked defaulted, so only it
    /// is one a router's case policy recases: the handler's name and a bare
    /// `head`'s derivation are, an `operation_id` and a named `head` are not.
    #[test]
    fn only_a_chosen_operation_id_is_defaulted() {
        let handler: ItemFn = syn::parse_quote!(
            async fn get_file() {}
        );
        let cases = [
            (quote!(path = "/file"), "true", "false"),
            (quote!(path = "/file", head), "true", "true"),
            (quote!(path = "/file", head = "probeFile"), "true", "false"),
            (
                quote!(path = "/file", operation_id = "getFile", head = "probeFile"),
                "false",
                "false",
            ),
        ];
        for (arguments, get, head) in cases {
            let written = arguments.to_string();
            assert_eq!(
                constant("OPERATION_ID_DEFAULTED", arguments.clone(), &handler),
                get,
                "{written}"
            );
            assert_eq!(
                constant("HEAD_OPERATION_ID_DEFAULTED", arguments, &handler),
                head,
                "{written}"
            );
        }
    }

    fn some(id: &str) -> String {
        quote!(::core::option::Option::Some(#id)).to_string()
    }

    /// A bare `head` names the HEAD after the handler, the GET's own
    /// `operationId`, with a leading `get_` read as the method it names.
    #[test]
    fn a_bare_head_derives_its_operation_id_from_the_handler() {
        let cases: [(ItemFn, &str); 3] = [
            (
                syn::parse_quote!(
                    async fn get_file() {}
                ),
                "head_file",
            ),
            (
                syn::parse_quote!(
                    async fn file() {}
                ),
                "head_file",
            ),
            (
                syn::parse_quote!(
                    async fn forget_file() {}
                ),
                "head_forget_file",
            ),
        ];
        for (handler, expected) in cases {
            assert_eq!(
                described(quote!(path = "/file", head), &handler),
                some(expected),
                "{}",
                handler.sig.ident
            );
        }
    }

    /// A named `head` is that name, beside an explicit `operation_id` too;
    /// without `head` the GET describes none.
    #[test]
    fn a_named_head_is_its_name_and_no_head_is_none() {
        let handler: ItemFn = syn::parse_quote!(
            async fn get_file() {}
        );

        assert_eq!(
            described(
                quote!(path = "/file", operation_id = "getFile", head = "probeFile"),
                &handler
            ),
            some("probeFile")
        );
        assert_eq!(
            described(quote!(path = "/file"), &handler),
            quote!(::core::option::Option::None).to_string()
        );
    }
}
