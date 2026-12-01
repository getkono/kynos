//! The `Responses` body, from the failures read: what the description says
//! each status may carry, apart from what the wire carries.

use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote, quote_spanned};
use syn::{Ident, spanned::Spanned};

use super::{
    Constant, Extension, Failure, Transparent,
    written::{self, Described},
};
use crate::derive::common::optional;

/// The `responses` body: one response per distinct status, over the `Problem`
/// component, shaped by `kynos::__private::problem::response`, then each
/// transparent variant's responses in declaration order, a status met twice
/// unioned rather than replaced.
///
/// Where `filtered`, the body reads `keep`, an `Option<&[&str]>` naming the
/// variants it describes, `None` naming every one, so a `subset_of` enum is
/// described by this enum's own declarations of the variants it holds. A
/// status no kept failure answers with is left out, and so is the `Problem`
/// component until one does.
///
/// A status `described` writes a description of is described by it, once the
/// transparent variants' responses have joined theirs, so it is what the
/// whole enum says of that status.
pub(super) fn responses(
    failures: &[&Failure],
    statuses: &[u16],
    delegates: &[&Transparent],
    described: &[Described],
    filtered: bool,
) -> TokenStream2 {
    let text = |status: u16| {
        described
            .iter()
            .find(|described| described.status == status)
            .map(|described| described.text.as_str())
    };
    // Whether the variant is described, as an expression of the body. Only an
    // enum's failures name one, and an enum is always filtered.
    let kept = |variant: Option<&Ident>| {
        variant.map_or_else(
            || quote!(true),
            |variant| {
                let name = variant.to_string();
                quote!(__kynos_keep(#name))
            },
        )
    };

    let entries = statuses.iter().map(|status| {
        // Every failure declaring this status, in declaration order.
        let declaring: Vec<&&Failure> = failures
            .iter()
            .filter(|failure| failure.status == *status)
            .collect();
        let kept: Vec<TokenStream2> = declaring
            .iter()
            .map(|failure| kept(failure.variant.as_ref()))
            .collect();
        entry(*status, text(*status), &declaring, &kept)
    });

    // A held error's lone branch is titled at each of these first, as the
    // description that said its title is about to be written over.
    let written = described.iter().map(|described| described.status);
    let written = quote!(&[#(#written),*]);
    let handed_over = delegates.iter().map(|delegate| {
        let kept = kept(Some(&delegate.variant));
        let held = delegate.responses();
        quote! {
            if #kept {
                ::kynos::__private::problem::union_responses(&mut responses, #held, #written);
            }
        }
    });
    // A held error's description joins the enum's on a status both answer
    // with, so the enum's own is written again over the union.
    let rewritten = written::rewritten(described, delegates);

    let keep = filtered.then(|| {
        quote! {
            let __kynos_keep = |variant: &str| keep.is_none_or(|kept| kept.contains(&variant));
        }
    });
    // Resolved only once a described status reads it.
    let schema = if !statuses.is_empty() {
        quote!(let mut __kynos_problem = ::core::option::Option::None;)
    } else if delegates.is_empty() {
        quote!(let _ = registry;)
    } else {
        TokenStream2::new()
    };

    quote! {
        #keep
        #schema
        let mut responses = ::kynos::openapi::Responses::new();
        #(#entries)*
        #(#handed_over)*
        #rewritten
        responses
    }
}

impl Transparent {
    /// The responses it declares, as an expression reading `registry`.
    fn responses(&self) -> TokenStream2 {
        let ty = &self.ty;
        match &self.of {
            // As for a headers group: the type's path is spanned, the
            // bindings are not.
            None => {
                let inner = quote_spanned! {ty.span()=>
                    <#ty as ::kynos::__private::problem::HeldError>::responses
                };
                quote!(#inner(registry))
            }
            Some(of) => super::variant_of::described_as(ty, of),
        }
    }
}

impl Failure {
    /// The headers this failure declares, as an expression reading
    /// `registry`: its group, `()` where it has none, joined by its delay.
    fn group(&self) -> TokenStream2 {
        let group = self.headers.as_ref().map_or_else(
            || quote!(::kynos::__private::problem::headers::<()>(registry)),
            |field| {
                let ty = &field.ty;
                // Only the path is spanned to the field: `registry` keeps the
                // derive's hygiene context, wherever the type's tokens came
                // from.
                let headers = quote_spanned!(ty.span()=>
                    ::kynos::__private::problem::headers::<#ty>
                );
                quote!(#headers(registry))
            },
        );

        // The delay joins the failure's own group, so it is required where
        // every failure answering with the status sends it.
        let Some(field) = &self.retry_after else {
            return group;
        };
        let ty = &field.ty;
        let with = quote_spanned!(ty.span()=>
            ::kynos::__private::problem::with_retry_after::<#ty>
        );
        quote! {{
            let mut __kynos_group = #group;
            #with(registry, &mut __kynos_group);
            __kynos_group
        }}
    }
}

/// The statement describing `status`, answered by `declaring`, each described
/// where its expression in `kept` holds, and the status only where one does;
/// under `described` where the enum wrote its description.
fn entry(
    status: u16,
    described: Option<&str>,
    declaring: &[&&Failure],
    kept: &[TokenStream2],
) -> TokenStream2 {
    // Each kept failure's members are resolved into a list of their own,
    // which its branch borrows.
    let lists = declaring
        .iter()
        .zip(kept)
        .enumerate()
        .filter_map(|(index, (failure, kept))| {
            if !failure.sends_members() {
                return None;
            }
            let list = format_ident!("__kynos_members_{index}");
            let members = failure
                .constants
                .iter()
                .map(constant)
                .chain(failure.extensions.iter().map(member));
            Some(quote! {
                let #list: ::std::vec::Vec<(&'static str, ::kynos::openapi::Schema, bool)> =
                    if #kept {
                        ::std::vec![#(#members),*]
                    } else {
                        ::std::vec::Vec::new()
                    };
            })
        });
    let branches = declaring
        .iter()
        .zip(kept)
        .enumerate()
        .map(|(index, (failure, kept))| {
            let uri = optional(failure.type_uri.as_ref());
            let summary = optional(failure.title.as_deref().or(failure.doc.as_deref()));
            let members = if failure.sends_members() {
                let list = format_ident!("__kynos_members_{index}");
                quote!(&#list)
            } else {
                quote!(&[])
            };
            quote! {
                if #kept {
                    __kynos_branches.push((#uri, #summary, #members));
                }
            }
        });
    let described = optional(described);
    let response = quote! {
        ::kynos::__private::problem::response(
            __kynos_schema,
            #status,
            #described,
            &__kynos_branches,
        )
    };

    let describe = if declaring.iter().any(|failure| failure.sends_headers()) {
        // One group per kept failure, `()` where it sends none, so a
        // header only some of them send is declared without being
        // required.
        let groups = declaring.iter().zip(kept).map(|(failure, kept)| {
            let group = failure.group();
            quote! {
                if #kept {
                    __kynos_groups.push(#group);
                }
            }
        });

        quote! {
            responses = responses.with(#status, {
                let mut response = #response;
                let mut __kynos_groups = ::std::vec::Vec::new();
                #(#groups)*
                ::kynos::__private::problem::declare_headers(&mut response, &__kynos_groups);
                response
            });
        }
    } else {
        quote! {
            responses = responses.with(#status, #response);
        }
    };

    quote! {
        if #(#kept)||* {
            let __kynos_schema = &*__kynos_problem
                .get_or_insert_with(|| registry.resolve::<::kynos::Problem>());
            #(#lists)*
            let mut __kynos_branches: ::std::vec::Vec<(
                ::core::option::Option<&'static str>,
                ::core::option::Option<&'static str>,
                &[(&'static str, ::kynos::openapi::Schema, bool)],
            )> = ::std::vec::Vec::new();
            #(#branches)*
            #describe
        }
    }
}

/// One constant member as the helper declares it: its name, a `const` of its
/// value as the wire serializes it, and sent by every occurrence.
fn constant(constant: &Constant) -> TokenStream2 {
    let name = &constant.name;
    let value = &constant.value;
    // The whole call is spanned to the value, so a `const` that is not
    // `Serialize` is reported where its path is written.
    let declare = quote_spanned!(value.span()=> ::kynos::__private::problem::constant(&#value));
    quote!((#name, #declare, true))
}

/// One extension member as the helper declares it: its name, its type's
/// schema, and whether every occurrence sends it. An `Option<T>` is described
/// by `T`, since `None` is not sent rather than sent as `null`.
fn member(extension: &Extension) -> TokenStream2 {
    let name = extension.wire_name();
    let (ty, sent) = extension
        .optional()
        .map_or((&extension.ty, true), |inner| (inner, false));
    // The type is spanned to the field, so one with no schema is reported
    // where it is named; `registry` is not, so it keeps the derive's hygiene
    // context when a `macro_rules!` hands the type over.
    let resolve = quote_spanned!(ty.span()=> resolve::<#ty>);
    quote!((#name, registry.#resolve(), #sent))
}
