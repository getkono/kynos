use quote::quote;
use syn::DeriveInput;

use super::{doc_string, is_deprecated};

fn item(declaration: proc_macro2::TokenStream) -> DeriveInput {
    syn::parse2(declaration).expect("an item")
}

/// A description is CommonMark, so the indentation a doc comment's Markdown
/// depends on reaches it: an indented code block, a nested list item and a
/// two-space hard break each survive, and only the indentation every line
/// shares - rustdoc's one space after `///` - is removed.
#[test]
fn a_doc_comment_keeps_its_markdown_indentation() {
    let input = item(quote! {
        /// A user.
        ///
        /// Created with:
        ///
        ///     let user = User::new();
        ///
        /// - roles
        ///   - admin
        ///
        #[doc = " ends here  "]
        /// and resumes here.
        ///
        struct User;
    });

    assert_eq!(
        doc_string(&input.attrs).as_deref(),
        Some(
            "A user.\n\nCreated with:\n\n    let user = User::new();\n\n- roles\n  - admin\n\n\
             ends here  \nand resumes here."
        )
    );
}

/// Only `#[doc = "..."]` is a doc comment: another attribute's text, such as
/// the reason a `#[must_use]` gives, is addressed to Rust callers.
#[test]
fn another_attributes_text_is_no_documentation() {
    let input = item(quote! {
        #[must_use = "a user is only a description"]
        #[deprecated = "use `Account`"]
        /// A user.
        struct User;
    });

    assert_eq!(doc_string(&input.attrs).as_deref(), Some("A user."));
}

/// Each form Rust gives the attribute counts. The integration tests write only
/// the last, since Clippy asks every compiled `#[deprecated]` for its version.
#[test]
fn every_form_of_the_deprecated_attribute_is_read() {
    for attribute in [
        quote!(#[deprecated]),
        quote!(#[deprecated = "use `Account`"]),
        quote!(#[deprecated(since = "1.0.0")]),
    ] {
        assert!(is_deprecated(&item(quote!(#attribute struct User;)).attrs));
    }
}

/// Indentation is removed only where every line shares it: a doc attribute
/// written without rustdoc's leading space keeps the indentation of the lines
/// beside it, and the lines one attribute's text spans are lines of their own.
#[test]
fn only_the_indentation_every_line_shares_is_removed() {
    let input = item(quote! {
        #[doc = "Run it:"]
        #[doc = ""]
        #[doc = "    cargo run\n    cargo test"]
        struct Command;
    });

    assert_eq!(
        doc_string(&input.attrs).as_deref(),
        Some("Run it:\n\n    cargo run\n    cargo test")
    );
}
