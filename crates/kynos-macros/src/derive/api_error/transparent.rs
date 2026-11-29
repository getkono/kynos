//! Transparent variants: what makes one — `#[problem(transparent)]` on it or
//! on its enum, or `#[error(transparent)]` — what each refuses, and what the
//! error it holds gives the enum beyond its answer: the enum's `Display` and
//! `Error`, where the enum is transparent whole, and `From` the held error,
//! where the variant or its enum says `from`, or every error converting into
//! it, where the variant says `include`, as [`include`] says.

use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{quote, quote_spanned};
use syn::{Attribute, DataEnum, DeriveInput, Generics, Index, Member, Variant, spanned::Spanned};

use super::{
    Failure, Transparent,
    args::{Markers, ProblemArgs},
    include,
    outcomes::generic_named_in,
};
use crate::derive::attribute::compact;

/// `From<Held> for Self` for each delegate that says `from`, building its
/// variant from the error it holds, and [`include::conversion`] for the one
/// that says `include`; refusing two holding one type, which one `From`
/// cannot build both of.
pub(super) fn conversions(
    input: &DeriveInput,
    delegates: &[&Transparent],
) -> syn::Result<TokenStream2> {
    let converting: Vec<&Transparent> = delegates
        .iter()
        .copied()
        .filter(|delegate| delegate.from.or(delegate.include).is_some())
        .collect();

    let mut impls = Vec::with_capacity(converting.len());
    for (index, delegate) in converting.iter().enumerate() {
        let earlier = &converting[..index];
        let ty = &delegate.ty;
        let span = delegate
            .from
            .or(delegate.include)
            .unwrap_or_else(|| ty.span());
        if let Some(first) = earlier
            .iter()
            .find(|earlier| compact(&earlier.ty) == compact(ty))
        {
            let drop = if first.include.or(delegate.include).is_some() {
                "hold another type in one of them"
            } else {
                "drop `from` from one of them"
            };
            return Err(syn::Error::new(
                span,
                format!(
                    "variant `{}` is already built from `{}`, and one `From` builds one \
                     variant; {drop}",
                    first.variant,
                    compact(ty)
                ),
            ));
        }
        if delegate.include.is_some() {
            include::unique(delegate, earlier)?;
            impls.push(include::conversion(input, delegate));
            continue;
        }
        let name = &input.ident;
        let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
        let variant = &delegate.variant;
        let bindings = &delegate.bindings;
        let held = &delegate.held;
        impls.push(quote! {
            #[automatically_derived]
            impl #impl_generics ::core::convert::From<#ty> for #name #ty_generics #where_clause {
                fn from(#held: #ty) -> Self {
                    Self::#variant #bindings
                }
            }
        });
    }
    Ok(quote!(#(#impls)*))
}

/// Refuses an `#[error(...)]` on a transparent enum or its variants:
/// `thiserror`'s, which would implement the `Display` and `Error` [`display`]
/// does.
pub(super) fn display_unclaimed(input: &DeriveInput, data: &DataEnum) -> syn::Result<()> {
    let claimed = error_attribute(&input.attrs).or_else(|| {
        data.variants
            .iter()
            .find_map(|variant| error_attribute(&variant.attrs))
    });
    match claimed {
        Some(span) => Err(syn::Error::new(
            span,
            "a transparent enum displays as the error each variant holds and is an `Error` whose \
             source is that error's, and `thiserror`'s `#[error(...)]` would implement `Display` \
             and `Error` a second time. Drop the `#[error(...)]` lists and `thiserror::Error`, or \
             drop `transparent` from the enum",
        )),
        None => Ok(()),
    }
}

/// The `Display` the type has or needs: delegated to each held error where
/// the enum is `whole`ly transparent, with an `Error` whose `source` is the
/// held error's; asserted where a failure of its own reads it for `detail`;
/// neither where no failure does, since a held error's problem carries its
/// own.
pub(super) fn display(
    input: &DeriveInput,
    whole: bool,
    failures: &[&Failure],
    delegates: &[&Transparent],
) -> TokenStream2 {
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    if whole {
        // Each arm spanned to its field's type, so a held error with no
        // `Display` or `Error` is reported where it is named: the bound is
        // the argument's.
        let arms = |method: fn(Span) -> TokenStream2, rest: TokenStream2| {
            delegates
                .iter()
                .map(|delegate| {
                    let variant = &delegate.variant;
                    let bindings = &delegate.bindings;
                    let span = delegate.ty.span();
                    let held: TokenStream2 = delegate
                        .held
                        .clone()
                        .into_iter()
                        .map(|mut token| {
                            token.set_span(span);
                            token
                        })
                        .collect();
                    let call = method(span);
                    quote!(Self::#variant #bindings => #call(#held #rest),)
                })
                .collect::<Vec<_>>()
        };
        let display = arms(
            |span| quote_spanned!(span=> ::core::fmt::Display::fmt),
            quote!(, formatter),
        );
        let source = arms(
            |span| quote_spanned!(span=> ::core::error::Error::source),
            TokenStream2::new(),
        );
        // An enum with no variants has no value to display, and `match self`
        // over a reference to one is not exhaustive.
        let matched = if delegates.is_empty() {
            quote!(*self)
        } else {
            quote!(self)
        };
        return quote! {
            #[automatically_derived]
            impl #impl_generics ::core::fmt::Display for #name #ty_generics #where_clause {
                fn fmt(
                    &self,
                    formatter: &mut ::core::fmt::Formatter<'_>,
                ) -> ::core::fmt::Result {
                    match #matched {
                        #(#display)*
                    }
                }
            }

            // The held error's source, not the held error: the enum is it,
            // as `thiserror`'s `#[error(transparent)]` reads.
            #[automatically_derived]
            impl #impl_generics ::core::error::Error for #name #ty_generics #where_clause {
                fn source(&self) -> ::core::option::Option<&(dyn ::core::error::Error + 'static)> {
                    match #matched {
                        #(#source)*
                    }
                }
            }
        };
    }

    if failures.is_empty() {
        return TokenStream2::new();
    }

    // Asserted rather than bounded so the diagnostic lands on the error type,
    // not the handler returning it.
    quote! {
        const _: () = {
            #[allow(dead_code)]
            fn detail_comes_from_display #impl_generics () #where_clause {
                fn is_display<T: ::core::fmt::Display + ?::core::marker::Sized>() {}
                is_display::<#name #ty_generics>();
            }
        };
    }
}

/// Reads a `#[problem(transparent)]` variant, refusing what it cannot also
/// say; `from` is the span of the `from` building it, its own or its enum's.
pub(super) fn read(
    variant: &Variant,
    args: &ProblemArgs,
    span: Span,
    from: Option<Span>,
    markers: &[Markers],
    generics: &Generics,
) -> syn::Result<Transparent> {
    // A `slug` is the tail of a type, so it is refused as one.
    if args.status.is_some()
        || args.title.is_some()
        || args.type_uri.is_some()
        || args.slug.is_some()
    {
        return Err(syn::Error::new(
            span,
            "a transparent variant answers as the error it holds, so its status, title and type \
             are that error's. Drop them, or drop `transparent`",
        ));
    }

    if let Some(constant) = args.constants.first() {
        return Err(syn::Error::new(
            constant.span,
            "a transparent variant publishes the extension members of the error it holds, so it \
             sends no constant of its own. Declare it on that error, or drop `transparent`",
        ));
    }

    let mut fields = variant.fields.iter();
    let (Some(field), None) = (fields.next(), fields.next()) else {
        return Err(syn::Error::new(
            variant.ident.span(),
            format!(
                "transparent variant `{}` holds exactly one field, the error it answers as",
                variant.ident
            ),
        ));
    };

    // The one field's, since `variant` has exactly one.
    let marked = markers.first().copied().unwrap_or_default();

    if let Some(span) = marked.extension {
        return Err(syn::Error::new(
            span,
            "a transparent variant publishes the extension members of the error it holds, not \
             the field holding it",
        ));
    }

    if let Some(span) = marked.headers {
        return Err(syn::Error::new(
            span,
            "a transparent variant sends the headers of the error it holds, which is not a \
             header group itself",
        ));
    }

    if let Some(span) = marked.retry_after {
        return Err(syn::Error::new(
            span,
            "a transparent variant sends the `Retry-After` of the error it holds, which is not a \
             delay itself",
        ));
    }

    if let Some(param) = generic_named_in(&field.ty, generics) {
        return Err(syn::Error::new(
            field.ty.span(),
            format!(
                "a transparent variant's statuses are a `const`, which cannot depend on the \
                 type's generic parameter `{param}`; name a concrete error type"
            ),
        ));
    }

    if let (Some(_), Some(attr)) = (
        from,
        field.attrs.iter().find(|attr| attr.path().is_ident("from")),
    ) {
        return Err(syn::Error::new(
            attr.path().span(),
            "`thiserror`'s `#[from]` implements the `From` that `#[problem(from)]` does; drop \
             one of them",
        ));
    }

    let member = field
        .ident
        .clone()
        .map_or_else(|| Member::Unnamed(Index::from(0)), Member::Named);
    let mut delegate = Transparent::field(variant.ident.clone(), &member, field.ty.clone());
    delegate.from = from;
    Ok(delegate)
}

/// Reads a variant of an enum `transparent` marks whole, `from` the span of
/// the enum's own `from`, refusing a variant that says either again or takes
/// a wider enum's variant instead.
pub(super) fn whole(
    variant: &Variant,
    args: &ProblemArgs,
    whole: Span,
    from: Option<Span>,
    markers: &[Markers],
    generics: &Generics,
) -> syn::Result<Transparent> {
    if let Some(span) = args
        .transparent
        .or_else(|| args.variant_of.as_ref().map(|(_, span)| *span))
        .or_else(|| args.from.filter(|_| from.is_some()))
    {
        return Err(syn::Error::new(
            span,
            format!(
                "the enum is transparent, so variant `{}` already answers as the one error it \
                 holds, and is built from it where the enum says `from`; drop this key, or drop \
                 it from the enum",
                variant.ident
            ),
        ));
    }
    if args.include.is_some() {
        return include::read(variant, args, from, markers, generics);
    }
    read(variant, args, whole, from.or(args.from), markers, generics)
}

/// Reads a variant `#[error(transparent)]` makes transparent, having declared
/// no `status`: a `title`, `type` or constant member beside it would be
/// dropped as the held error's, so it is refused naming the opt-out.
pub(super) fn implied(
    variant: &Variant,
    args: &ProblemArgs,
    span: Span,
    markers: &[Markers],
    generics: &Generics,
) -> syn::Result<Transparent> {
    if args.title.is_some()
        || args.type_uri.is_some()
        || args.slug.is_some()
        || !args.constants.is_empty()
    {
        return Err(syn::Error::new(
            span,
            format!(
                "`#[error(transparent)]` makes variant `{}` answer as the error it holds, whose \
                 title, type and extension members are that error's. Declare \
                 `#[problem(status = ...)]` beside them for a failure of its own, or drop them",
                variant.ident
            ),
        ));
    }
    read(variant, args, span, args.from, markers, generics)
}

/// The span of `thiserror`'s `#[error(transparent)]` among `attrs`: the item
/// displays as the one field it holds, which a variant declaring no status of
/// its own also answers as.
pub(super) fn error_transparent(attrs: &[Attribute]) -> Option<Span> {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("error"))
        .filter_map(|attr| attr.parse_args::<syn::Ident>().ok())
        .find(|ident| ident == "transparent")
        .map(|ident| ident.span())
}

/// The span of the first `#[error(...)]` among `attrs`: `thiserror`'s, which
/// implements `Display` for the item it is written on.
pub(super) fn error_attribute(attrs: &[Attribute]) -> Option<Span> {
    attrs
        .iter()
        .find(|attr| attr.path().is_ident("error"))
        .map(|attr| attr.path().span())
}
