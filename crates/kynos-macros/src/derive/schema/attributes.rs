use proc_macro2::Span;
use quote::{ToTokens, quote_spanned};
use syn::Expr;

use super::{
    ANNOTATIONS, COUNTS, EACH, Field, Fields, IdentExt, Lit, LitFloat, LitInt, LitStr, NUMERIC,
    Spanned, TokenStream2, Type, Variant,
    container::{Container, Visitor, string_value},
    quote, skip_value,
};
use crate::derive::common::wrapped;

/// The name serde writes a named field under: the serialize side of its
/// `rename`, its [`default_field_name`] otherwise.
pub(super) fn field_name(field: &Field, container: &Container) -> String {
    serde_renames(&field.attrs)
        .serialize
        .unwrap_or_else(|| default_field_name(field, container))
}

/// The name serde reads a named field under before any `alias`: the
/// deserialize side of its `rename`, its [`default_field_name`] otherwise.
pub(super) fn field_read_name(field: &Field, container: &Container) -> String {
    serde_renames(&field.attrs)
        .deserialize
        .unwrap_or_else(|| default_field_name(field, container))
}

/// The name serde writes a variant under, as [`field_name`] is for a field.
///
/// An identifier enum's is its [`variant_read_name`]: serde never writes one,
/// so the name it reads is the variant's only name on the wire.
pub(super) fn variant_name(variant: &Variant, container: &Container) -> String {
    if container.visitor == Visitor::Identifier {
        return variant_read_name(variant, container);
    }
    serde_renames(&variant.attrs)
        .serialize
        .unwrap_or_else(|| default_variant_name(variant, container))
}

/// The name serde reads a variant under before any `alias`, as
/// [`field_read_name`] is for a field.
pub(super) fn variant_read_name(variant: &Variant, container: &Container) -> String {
    serde_renames(&variant.attrs)
        .deserialize
        .unwrap_or_else(|| default_variant_name(variant, container))
}

/// A named field's name where no `rename` gives one: its identifier without a
/// raw identifier's `r#`, under the container's `rename_all`, which for a
/// variant's fields is [`Container::fields_of`]'s rule.
fn default_field_name(field: &Field, container: &Container) -> String {
    let ident = field
        .ident
        .as_ref()
        .map(|ident| ident.unraw().to_string())
        .unwrap_or_default();
    container
        .rename_all
        .as_deref()
        .map_or(ident.clone(), |style| rename_field(&ident, style))
}

/// The same for a variant.
fn default_variant_name(variant: &Variant, container: &Container) -> String {
    let ident = variant.ident.unraw().to_string();
    container
        .rename_all
        .as_deref()
        .map_or(ident.clone(), |style| rename_variant(&ident, style))
}

/// What one serde key gives each direction, where it gives one.
#[derive(Clone, Default)]
pub(super) struct Sides {
    pub(super) serialize: Option<String>,
    pub(super) deserialize: Option<String>,
}

/// The sides of one serde key: `key = "..."` gives both directions, and
/// `key(serialize = "...", deserialize = "...")` each side it writes.
///
/// The parenthesised form is consumed whole, so a key after it is still read.
pub(super) fn sides(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<Sides> {
    let mut sides = Sides::default();
    if !meta.input.peek(syn::token::Paren) {
        let both = string_value(meta)?;
        sides.serialize.clone_from(&both);
        sides.deserialize = both;
        return Ok(sides);
    }
    meta.parse_nested_meta(|side| {
        if side.path.is_ident("serialize") {
            sides.serialize = string_value(&side)?;
        } else if side.path.is_ident("deserialize") {
            sides.deserialize = string_value(&side)?;
        } else {
            skip_value(&side)?;
        }
        Ok(())
    })?;
    Ok(sides)
}

/// The [`sides`] of the `rename` in a member's `#[serde(...)]` lists.
fn serde_renames(attrs: &[syn::Attribute]) -> Sides {
    serde_sides(attrs, "rename")
}

/// A variant's own `rename_all` style on each side, which names its fields
/// ahead of the enum's `rename_all_fields`.
pub(super) fn variant_rename_all(variant: &Variant) -> Sides {
    serde_sides(&variant.attrs, "rename_all")
}

/// The [`sides`] of `key` in `#[serde(...)]` lists, the last one written.
fn serde_sides(attrs: &[syn::Attribute], key: &str) -> Sides {
    let mut found = Sides::default();
    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident(key) {
                return skip_value(&meta);
            }
            found = sides(&meta)?;
            Ok(())
        });
    }
    found
}

/// A field's identifier under a `rename_all` style: `serde_derive` 1.0.229's
/// `RenameRule::apply_to_field` (`internals/case.rs`), transcribed.
/// The identifier is read as `snake_case`; case changes are ASCII-only.
fn rename_field(field: &str, style: &str) -> String {
    let pascal = || {
        let mut pascal = String::new();
        let mut capitalize = true;
        for character in field.chars() {
            if character == '_' {
                capitalize = true;
            } else if capitalize {
                pascal.push(character.to_ascii_uppercase());
                capitalize = false;
            } else {
                pascal.push(character);
            }
        }
        pascal
    };
    match style {
        "UPPERCASE" | "SCREAMING_SNAKE_CASE" => field.to_ascii_uppercase(),
        "PascalCase" => pascal(),
        "camelCase" => lower_first(&pascal()),
        "kebab-case" => field.replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => field.to_ascii_uppercase().replace('_', "-"),
        // `lowercase` and `snake_case` are the identity for a field; an
        // unknown style is serde's to refuse.
        _ => field.to_owned(),
    }
}

/// A variant's identifier under a `rename_all` style: `serde_derive` 1.0.229's
/// `RenameRule::apply_to_variant` (`internals/case.rs`), transcribed.
/// The identifier is read as `PascalCase`, split before each uppercase letter.
pub(crate) fn rename_variant(variant: &str, style: &str) -> String {
    let snake = || {
        let mut snake = String::new();
        for (index, character) in variant.char_indices() {
            if index > 0 && character.is_uppercase() {
                snake.push('_');
            }
            snake.push(character.to_ascii_lowercase());
        }
        snake
    };
    match style {
        "lowercase" => variant.to_ascii_lowercase(),
        "UPPERCASE" => variant.to_ascii_uppercase(),
        "camelCase" => lower_first(variant),
        "snake_case" => snake(),
        "SCREAMING_SNAKE_CASE" => snake().to_ascii_uppercase(),
        "kebab-case" => snake().replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => snake().to_ascii_uppercase().replace('_', "-"),
        // `PascalCase` is the identity for a variant; an unknown style is
        // serde's to refuse, as for a field.
        _ => variant.to_owned(),
    }
}

/// `name` with its first character lowered in ASCII (serde panics on a
/// non-ASCII one, so that case is unobservable).
fn lower_first(name: &str) -> String {
    let mut characters = name.chars();
    characters.next().map_or_else(String::new, |first| {
        let mut lowered = String::from(first.to_ascii_lowercase());
        lowered.push_str(characters.as_str());
        lowered
    })
}

/// Whether a named field is in the object serde reads: not `skip` or
/// `skip_deserializing`, nor a flattened `PhantomData` (an unflattened one is
/// the `null` serde requires).
pub(super) fn is_described(field: &Field) -> bool {
    !(serde_flag(&field.attrs, &["skip", "skip_deserializing"])
        || (is_phantom(&field.ty) && is_flattened(field)))
}

/// The fields a schema describes, in declaration order: each one
/// [`is_described`] keeps.
pub(super) fn described_members(fields: &Fields) -> Vec<&Field> {
    fields.iter().filter(|field| is_described(field)).collect()
}

/// The field a `#[serde(transparent)]` struct is written through and the field
/// it is read through: each direction's single candidate, or `None` for none or
/// several, where serde refuses that direction's derive. Mirrors
/// `serde_derive`'s `allow_transparent`.
pub(super) fn transparent_picks(fields: &Fields) -> (Option<&Field>, Option<&Field>) {
    let pick = |excluded: &[&str]| {
        let mut candidates = fields
            .iter()
            .filter(|field| !is_phantom(&field.ty) && !serde_flag(&field.attrs, excluded));
        match (candidates.next(), candidates.next()) {
            (Some(only), None) => Some(only),
            _ => None,
        }
    };
    (
        pick(&["skip", "skip_serializing"]),
        pick(&["skip", "skip_deserializing", "default"]),
    )
}

/// The one field a `#[serde(transparent)]` struct is described by: the field
/// both directions pick, or the field of the one direction that picks one.
pub(super) fn transparent_member(fields: &Fields) -> Option<&Field> {
    match transparent_picks(fields) {
        (Some(written), Some(read)) => std::ptr::eq(written, read).then_some(written),
        (Some(only), None) | (None, Some(only)) => Some(only),
        (None, None) => None,
    }
}

/// Whether a type is a `PhantomData`, unwrapping invisible groups as
/// `serde_derive`'s `ungroup` does.
pub(super) fn is_phantom(ty: &Type) -> bool {
    let mut ty = ty;
    while let Type::Group(group) = ty {
        ty = &group.elem;
    }
    let Type::Path(path) = ty else {
        return false;
    };
    path.path
        .segments
        .last()
        .is_some_and(|segment| segment.ident == "PhantomData")
}

/// Whether serde leaves a member out in both directions: `#[serde(skip)]`, or
/// `skip_serializing` beside `skip_deserializing`.
pub(super) fn is_skipped_both_ways(attrs: &[syn::Attribute]) -> bool {
    serde_flag(attrs, &["skip"])
        || (serde_flag(attrs, &["skip_serializing"]) && serde_flag(attrs, &["skip_deserializing"]))
}

/// Whether a variant is a unit on the wire: declared as one, or a newtype
/// variant whose member serde skips both ways, which serde writes and reads as
/// a unit variant.
pub(super) fn is_unit_like(fields: &Fields) -> bool {
    match fields {
        Fields::Unit => true,
        Fields::Unnamed(unnamed) => {
            unnamed.unnamed.len() == 1 && is_skipped_both_ways(&unnamed.unnamed[0].attrs)
        }
        Fields::Named(_) => false,
    }
}

pub(super) fn is_flattened(field: &Field) -> bool {
    serde_flag(&field.attrs, &["flatten"])
}

/// Whether a field carries `#[schema(open)]`, at the `open` key.
pub(super) fn open_span(field: &Field) -> Option<Span> {
    let mut found = None;
    for attr in &field.attrs {
        if !attr.path().is_ident("schema") {
            continue;
        }
        // Shape errors in the list are `check_constraints`' to report.
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("open") {
                found = Some(meta.path.span());
                return Ok(());
            }
            skip_schema_value(&meta)
        });
    }
    found
}

/// Each `as = T` a field's `#[schema(...)]` lists, at its key, in the order
/// written; `check_constraints` refuses a second one.
pub(super) fn described_as_keys(field: &Field) -> Vec<(Span, Type)> {
    let mut found = Vec::new();
    for attr in &field.attrs {
        if !attr.path().is_ident("schema") {
            continue;
        }
        // Shape errors in the list are `check_constraints`' to report.
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("as") {
                found.push((meta.path.span(), meta.value()?.parse()?));
                return Ok(());
            }
            skip_schema_value(&meta)
        });
    }
    found
}

/// The type a field's `#[schema(as = T)]` describes it as, if it names one.
pub(super) fn described_as(field: &Field) -> Option<Type> {
    described_as_keys(field).pop().map(|(_, ty)| ty)
}

/// Each `via = path` a field's `#[schema(...)]` lists, at its key, in the
/// order written; `check_constraints` refuses a second one, and one without
/// an `as`.
pub(super) fn described_via_keys(field: &Field) -> Vec<(Span, syn::ExprPath)> {
    let mut found = Vec::new();
    for attr in &field.attrs {
        if !attr.path().is_ident("schema") {
            continue;
        }
        // Shape errors in the list are `check_constraints`' to report.
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("via") {
                found.push((meta.path.span(), meta.value()?.parse()?));
                return Ok(());
            }
            skip_schema_value(&meta)
        });
    }
    found
}

/// The function a field's `#[schema(as = T, via = path)]` converts it to `T`
/// through, if it names one.
pub(super) fn described_via(field: &Field) -> Option<syn::ExprPath> {
    described_via_keys(field).pop().map(|(_, path)| path)
}

/// The type a field's schema is resolved from: its `as`, else its own.
pub(super) fn described_type(field: &Field) -> Type {
    described_as(field).unwrap_or_else(|| field.ty.clone())
}

/// Skips one `#[schema(...)]` member: `as` takes a type, which `skip_value`'s
/// expression parse would refuse once it has generic arguments.
fn skip_schema_value(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
    if meta.path.is_ident("as") {
        let _: Type = meta.value()?.parse()?;
        return Ok(());
    }
    skip_value(meta)
}

/// The first of `keys` a `#[serde(...)]` list names, at the key.
pub(crate) fn serde_key_span(attrs: &[syn::Attribute], keys: &[&str]) -> Option<(String, Span)> {
    let mut found = None;
    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            let named = meta.path.get_ident().map(ToString::to_string);
            if let Some(key) = named.filter(|key| found.is_none() && keys.contains(&key.as_str())) {
                found = Some((key, meta.path.span()));
            }
            skip_value(&meta)
        });
    }
    found
}

pub(super) fn is_open(field: &Field) -> bool {
    open_span(field).is_some()
}

/// Whether a property must be present: not an `Option` and no field or
/// container `#[serde(default)]`. `skip_serializing_if` is not read here;
/// `reject_read_required_skip` refuses it on a required field.
pub(super) fn is_required(field: &Field, container: &Container) -> bool {
    wrapped(&field.ty, "Option").is_none()
        && !container.default
        && !serde_flag(&field.attrs, &["default"])
}

/// Whether any `#[serde(...)]` list names one of `keys`, with or without a
/// value.
pub(super) fn serde_flag(attrs: &[syn::Attribute], keys: &[&str]) -> bool {
    serde_key_span(attrs, keys).is_some()
}

/// Where serde takes the value it fills a missing member with.
pub(crate) enum DefaultFrom {
    /// A bare `default`: the type's `Default`.
    Default,
    /// `default = "path"`: what the function at `path` returns.
    Path(syn::ExprPath),
}

/// The `default` in a `#[serde(...)]` list, and where it takes its value.
pub(crate) fn serde_default(attrs: &[syn::Attribute]) -> Option<DefaultFrom> {
    let mut found = None;
    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident("default") {
                return skip_value(&meta);
            }
            found = Some(match string_value(&meta)? {
                Some(path) => DefaultFrom::Path(syn::parse_str(&path)?),
                None => DefaultFrom::Default,
            });
            Ok(())
        });
    }
    found
}

/// One constraint a field's `#[schema(...)]` declares.
pub(super) struct Bound {
    /// The `Constraints` field it fills, which is the attribute's own key.
    pub(super) key: syn::Ident,
    /// Its value, and nothing for the `unique_items` flag.
    pub(super) value: Option<BoundValue>,
}

/// What a [`Bound`] holds, as the expression the expansion writes.
pub(super) enum BoundValue {
    /// An `f64`, which every numeric JSON Schema bound is: a typed literal, or
    /// a block reading a `const` expression ([`number`]).
    Number(TokenStream2),
    /// A `u64` count: a typed literal, or a block reading a `const`
    /// expression ([`count`]).
    Count(TokenStream2),
    /// The `pattern`, as written.
    Pattern(LitStr),
    /// A `content_encoding` or `content_media_type`, as written: an annotation
    /// the check holds the field's kind to and nothing else.
    Annotation(LitStr),
    /// An `items(...)` or `values(...)`: the bounds each item or value is
    /// held to, in the order written.
    Each(Vec<Bound>),
}

impl ToTokens for BoundValue {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        match self {
            Self::Number(number) => number.to_tokens(tokens),
            Self::Count(count) => count.to_tokens(tokens),
            Self::Pattern(text) | Self::Annotation(text) => text.to_tokens(tokens),
            Self::Each(bounds) => constraints_of(bounds).to_tokens(tokens),
        }
    }
}

/// A field's `#[schema(...)]` constraints, in the order written; shared by
/// [`constraints`] and `check::value::value_checks` so both read the attribute alike.
pub(super) fn bounds(field: &Field) -> Vec<Bound> {
    let mut bounds = Vec::new();

    for attr in &field.attrs {
        if !attr.path().is_ident("schema") {
            continue;
        }
        // `check_constraints` already reported any malformed shape.
        let _ = attr.parse_nested_meta(|meta| read_bound(&meta, &mut bounds));
    }

    bounds
}

/// The constraint one `#[schema(...)]` member declares, pushed onto `bounds`;
/// an `items(...)` or `values(...)` reads its own list the same way.
fn read_bound(meta: &syn::meta::ParseNestedMeta<'_>, bounds: &mut Vec<Bound>) -> syn::Result<()> {
    let Some(key) = meta.path.get_ident() else {
        return skip_value(meta);
    };
    let name = key.to_string();

    // None is a constraint: `object_body` reads `open`,
    // `described_as` reads `as` and `described_via` reads `via`.
    if name == "open" {
        return Ok(());
    }
    if name == "as" || name == "via" {
        return skip_schema_value(meta);
    }

    if name == "unique_items" {
        bounds.push(Bound {
            key: key.clone(),
            value: None,
        });
        return Ok(());
    }

    if EACH.contains(&name.as_str()) {
        let mut each = Vec::new();
        meta.parse_nested_meta(|inner| read_bound(&inner, &mut each))?;
        bounds.push(Bound {
            key: key.clone(),
            value: Some(BoundValue::Each(each)),
        });
        return Ok(());
    }

    let written: Expr = meta.value()?.parse()?;
    let value = if NUMERIC.contains(&name.as_str()) {
        number(&name, &written).map(BoundValue::Number)
    } else if COUNTS.contains(&name.as_str()) {
        count(&name, &written).map(BoundValue::Count)
    } else if name == "pattern" {
        match as_literal(&written) {
            Some(Lit::Str(pattern)) => Some(BoundValue::Pattern(pattern)),
            _ => None,
        }
    } else if ANNOTATIONS.contains(&name.as_str()) {
        match as_literal(&written) {
            Some(Lit::Str(annotation)) => Some(BoundValue::Annotation(annotation)),
            _ => None,
        }
    } else {
        None
    };

    if let Some(value) = value {
        bounds.push(Bound {
            key: key.clone(),
            value: Some(value),
        });
    }
    Ok(())
}

/// A field's `#[schema(...)]` constraints, as a `Constraints` expression.
pub(crate) fn constraints(field: &Field) -> Option<TokenStream2> {
    let bounds = bounds(field);
    (!bounds.is_empty()).then(|| constraints_of(&bounds))
}

/// `bounds` as a `Constraints` expression. Built from `default` and assigned
/// into, as `Constraints` is `#[non_exhaustive]`.
fn constraints_of(bounds: &[Bound]) -> TokenStream2 {
    let assignments = bounds.iter().map(|Bound { key, value }| match value {
        None => quote! {
            constraints.#key = ::core::option::Option::Some(true);
        },
        Some(BoundValue::Pattern(text) | BoundValue::Annotation(text)) => quote! {
            constraints.#key = ::core::option::Option::Some(
                <::std::string::String as ::core::convert::From<_>>::from(#text),
            );
        },
        Some(each @ BoundValue::Each(_)) => quote! {
            constraints.#key = ::core::option::Option::Some(::std::boxed::Box::new(#each));
        },
        Some(value) => quote! {
            constraints.#key = ::core::option::Option::Some(#value);
        },
    });

    quote! {
        {
            let mut constraints =
                <::kynos::schema::constraints::Constraints as ::core::default::Default>::default();
            #(#assignments)*
            constraints
        }
    }
}

/// A numeric literal as an `f64` one, its digits kept as written: plain
/// decimal, since `check_constraints` refuses a suffix and any other base.
pub(super) fn as_float(literal: &Lit) -> Option<LitFloat> {
    let (digits, span) = match literal {
        Lit::Int(value) => (value.token().to_string(), value.span()),
        Lit::Float(value) => (value.token().to_string(), value.span()),
        _ => return None,
    };
    Some(LitFloat::new(&format!("{digits}f64"), span))
}

/// A `#[schema(...)]` value that is one literal, a negative number included,
/// looking through the invisible group a `macro_rules!` fragment arrives in;
/// `None` for any other expression.
pub(super) fn as_literal(value: &Expr) -> Option<Lit> {
    let mut value = value;
    while let Expr::Group(group) = value {
        value = &group.expr;
    }
    syn::parse2(value.to_token_stream()).ok()
}

/// A numeric bound `name`'s value as an `f64` expression: a literal as
/// [`as_float`] writes it, and anything else as a `const` that asserts the
/// value finite, since JSON has no NaN or infinity to write it as.
fn number(name: &str, value: &Expr) -> Option<TokenStream2> {
    if let Some(literal) = as_literal(value) {
        return as_float(&literal).map(|number| number.to_token_stream());
    }
    let refusal = format!(
        "`{name}` takes a finite number, as JSON writes one: NaN and infinity have no JSON form"
    );
    Some(quote_spanned! {value.span()=>
        {
            // The cast is the point: the bound is described as an `f64`. Any
            // binding of `#value` warns on parentheses the application wrote.
            #[allow(unused_parens, clippy::cast_lossless, clippy::cast_precision_loss)]
            const __KYNOS_BOUND: ::core::primitive::f64 = {
                let bound = ::kynos::__private::constraints::number_bound(#value)
                    as ::core::primitive::f64;
                ::core::assert!(bound.is_finite(), #refusal);
                bound
            };
            __KYNOS_BOUND
        }
    })
}

/// A count `name`'s value as a `u64` expression: a literal suffixed as one,
/// and anything else as a `const` that asserts the value a `u64`, which a
/// negative or wider integer is not.
fn count(name: &str, value: &Expr) -> Option<TokenStream2> {
    if let Some(literal) = as_literal(value) {
        return match literal {
            Lit::Int(count) => Some(
                LitInt::new(&format!("{}u64", count.base10_digits()), count.span())
                    .into_token_stream(),
            ),
            _ => None,
        };
    }
    let refusal =
        format!("`{name}` takes a whole number from 0 to 18446744073709551615, which a count is");
    // Every primitive integer widens into `i128` but `u128`, whose values past
    // `i128::MAX` wrap negative and are refused as they would be anyway.
    Some(quote_spanned! {value.span()=>
        {
            // The assertion bounds both casts, which `From` cannot do in a
            // `const`. Any binding of `#value` warns on parentheses the
            // application wrote.
            #[allow(
                unused_parens,
                clippy::cast_lossless,
                clippy::cast_possible_truncation,
                clippy::cast_possible_wrap,
                clippy::cast_sign_loss
            )]
            const __KYNOS_BOUND: ::core::primitive::u64 = {
                let bound = ::kynos::__private::constraints::count_bound(#value)
                    as ::core::primitive::i128;
                ::core::assert!(
                    0 <= bound && bound <= ::core::primitive::u64::MAX as ::core::primitive::i128,
                    #refusal
                );
                bound as ::core::primitive::u64
            };
            __KYNOS_BOUND
        }
    })
}
