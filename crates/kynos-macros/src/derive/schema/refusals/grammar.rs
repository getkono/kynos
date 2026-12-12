//! The `#[schema(...)]` grammar: every key a field may carry, and what each
//! takes. A key outside it, a qualified key, and a key written twice on one
//! field, across lists too, are refused.

mod content;

use proc_macro2::Span;
use syn::{DeriveInput, Expr, Field, Fields, Lit, LitStr, Type, spanned::Spanned};

use crate::derive::attribute::{Keys, key_name};
use crate::derive::schema::{
    COUNTS, EACH, NUMERIC,
    attributes::{
        as_literal, described_as_keys, described_via_keys, is_flattened, is_phantom, open_span,
    },
    container::Container,
    flatten::internally_tagged_payloads,
    members::field_groups,
};

/// Keys written alone, with no value.
const FLAGS: &[&str] = &["unique_items", "open"];

/// Keys bounding an object's members, which a flattened field does not own.
const OBJECT_BOUNDS: &[&str] = &["min_properties", "max_properties", "values"];

/// Validates every `#[schema(...)]` in the input, before any code is emitted,
/// so [`constraints`](crate::derive::schema::attributes::constraints) need not.
pub(super) fn check_constraints(input: &DeriveInput, container: &Container) -> syn::Result<()> {
    let payloads = internally_tagged_payloads(input, container);
    for group in field_groups(input) {
        let named = match group {
            Fields::Named(named) => &named.named,
            Fields::Unnamed(unnamed) => &unnamed.unnamed,
            Fields::Unit => continue,
        };

        // One `unevaluatedProperties` per object, so one `open` field per group.
        let mut opened: Option<Span> = None;

        for field in named {
            // A second `as` or `via` is left to `check_described_as`, which
            // says why one field takes one of each.
            let mut keys =
                Keys::new("is already set, and a field's `#[schema(...)]` takes each key once")
                    .except(|key| key == "as" || key == "via");
            let flattened = is_flattened(field);
            for attr in &field.attrs {
                if attr.path().is_ident("schema") {
                    attr.parse_nested_meta(|meta| {
                        keys.read(&meta.path)?;
                        if flattened && OBJECT_BOUNDS.contains(&key_name(&meta.path).as_str()) {
                            return Err(syn::Error::new(
                                meta.path.span(),
                                "a flattened field is no one object: serde writes its members \
                                 into the object carrying it, which the parent's schema \
                                 describes, so a bound on the field's own members would \
                                 describe nothing. Bound a named field holding the map, or \
                                 drop `#[serde(flatten)]`",
                            ));
                        }
                        check_constraint(&meta)
                    })?;
                }
            }
            let payload = payloads.iter().any(|payload| std::ptr::eq(*payload, field));
            check_described_as(field, payload)?;

            let Some(span) = open_span(field) else {
                continue;
            };

            if !is_flattened(field) {
                return Err(syn::Error::new(
                    span,
                    "`#[schema(open)]` says what a flattened field contributes to the object \
                     carrying it, and only a flattened field has anything to contribute: an \
                     ordinary field is one property, whose own schema already states what it \
                     admits. Add `#[serde(flatten)]`, or drop the attribute",
                ));
            }

            if opened.is_some() {
                return Err(syn::Error::new(
                    span,
                    "`#[schema(open)]` may appear once per container object: it supplies that \
                     object's `unevaluatedProperties`, which is one keyword, so a second open \
                     field could only overwrite what the first one said. Merge the two maps, or \
                     give one of them a named field of its own",
                ));
            }

            opened = Some(span);
        }
    }
    Ok(())
}

/// A field's `as`: written once, and never where serde does not write the
/// field as one value of its type; and its `via`: written once, and only
/// beside an `as`. `payload` marks an internally tagged newtype variant's
/// payload, whose members serde writes beside the tag.
fn check_described_as(field: &Field, payload: bool) -> syn::Result<()> {
    let keys = described_as_keys(field);
    let vias = described_via_keys(field);

    if let Some((again, _)) = vias.get(1) {
        return Err(syn::Error::new(
            *again,
            "`via` may appear once per field: it names the one function the field converts \
             through, so a second `via` could only overwrite the first. Keep the one that \
             gives what serde writes",
        ));
    }

    let Some((span, _)) = keys.first() else {
        return match vias.first() {
            Some((via, _)) => Err(syn::Error::new(
                *via,
                "`via` names the function converting a field into the type its `as` describes \
                 it as, and this field has no `as`: its check already runs on its own type. \
                 Add `as = T` for the type `via` returns, or drop the key",
            )),
            None => Ok(()),
        };
    };

    if let Some((again, _)) = keys.get(1) {
        return Err(syn::Error::new(
            *again,
            "`as` may appear once per field: a field is described as one type, so a second \
             `as` could only overwrite the first. Keep the one the wire carries",
        ));
    }

    if is_flattened(field) {
        return Err(syn::Error::new(
            *span,
            "`as` describes a field as one value of another type, and a flattened field is no \
             one value: serde writes its members into the object carrying it. Describe the \
             flattened type itself, or drop `#[serde(flatten)]`",
        ));
    }

    if payload {
        return Err(syn::Error::new(
            *span,
            "`as` describes a field as one value of another type, and an internally tagged \
             newtype variant's payload is no one value: serde writes its members beside the \
             tag, as it does a flattened field's. Describe the payload type itself",
        ));
    }

    if is_phantom(&field.ty) {
        return Err(syn::Error::new(
            *span,
            "`as` describes a field as another type, and a `PhantomData` is the `null` serde \
             writes and reads for it, whatever it is described as. Drop the key",
        ));
    }

    Ok(())
}

/// Why the check cannot enforce `pattern`, if it cannot. Gated arms in one
/// function so its mutant is compiled and tested under `all_features`.
fn enforceable(pattern: &LitStr) -> Result<(), String> {
    #[cfg(feature = "pattern")]
    {
        crate::derive::schema::pattern::translate(&pattern.value()).map(drop)
    }
    #[cfg(not(feature = "pattern"))]
    {
        let _ = pattern;
        Err(
            "`pattern` is enforced by a regular expression engine, which `kynos` compiles in \
             only under its `pattern` feature. Enable it, or drop the key: a bound nothing \
             checks would be described as though something did"
                .to_owned(),
        )
    }
}

/// One `key` or `key = value` inside a field's `#[schema(...)]`.
pub(super) fn check_constraint(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
    // A qualified key matches no key below, so the last refusal names it.
    let name = key_name(&meta.path);
    let span = meta.path.span();

    if name == "format" {
        return Err(syn::Error::new(
            span,
            "`format` says what a value *is*, which follows from its type rather than from the \
             field carrying it. Use a type that already claims the format -- `uuid::Uuid` behind \
             the `uuid1` feature, a date or time type behind `time-chrono04` or `time-jiff02`, \
             a decimal behind `decimal-rust1` or `decimal-big04` -- or give the value a newtype \
             claiming it, `#[schema(string, format = \"...\")]` where its `FromStr` and \
             `Display` carry it as text. `pattern` is here if what you meant is a \
             constraint on this field rather than a claim about the type",
        ));
    }

    if FLAGS.contains(&name.as_str()) {
        // A flag: `= false` would only restate the key's absence.
        return if meta.input.peek(syn::Token![=]) {
            Err(syn::Error::new(
                span,
                format!("`{name}` is a flag; write it alone, or leave it out"),
            ))
        } else {
            Ok(())
        };
    }

    // A bound that is no literal is a `const` expression, which the expansion
    // asserts in range at compile time.
    if NUMERIC.contains(&name.as_str()) {
        let value: Expr = meta.value()?.parse()?;
        return as_literal(&value).map_or(Ok(()), |literal| check_number(&name, &literal));
    }

    if COUNTS.contains(&name.as_str()) {
        let value: Expr = meta.value()?.parse()?;
        return as_literal(&value).map_or(Ok(()), |literal| check_count(&name, &literal));
    }

    if name == "pattern" {
        let pattern: LitStr = meta.value()?.parse()?;
        return enforceable(&pattern).map_err(|reason| syn::Error::new(pattern.span(), reason));
    }

    if name == "content_encoding" {
        return content::check_encoding(&meta.value()?.parse()?);
    }

    if name == "content_media_type" {
        return content::check_media_type(&meta.value()?.parse()?);
    }

    if EACH.contains(&name.as_str()) {
        return check_each(meta, &name);
    }

    if name == "as" {
        let _: Type = meta.value()?.parse()?;
        return Ok(());
    }

    if name == "via" {
        let _: syn::ExprPath = meta.value()?.parse()?;
        return Ok(());
    }

    Err(syn::Error::new(
        span,
        format!(
            "`{name}` is not part of the `#[schema(...)]` grammar, which is the keys of \
             `kynos::schema::constraints::Constraints`: `minimum`, `maximum`, \
             `exclusive_minimum`, `exclusive_maximum`, `multiple_of`, `min_length`, \
             `max_length`, `pattern`, `min_items`, `max_items`, `unique_items`, \
             `min_properties`, `max_properties`, `content_encoding` and \
             `content_media_type`, and `items(...)` and `values(...)`, which list them for \
             each item or value; plus `open`, which says a flattened field's members are \
             not named, `as = T`, which describes a field as the type `T`, and `via = path`, \
             which names the function converting it into that `T`"
        ),
    ))
}

/// An `items(...)` or `values(...)`: a list of the field grammar's
/// constraints, at least one, each written once.
fn check_each(meta: &syn::meta::ParseNestedMeta<'_>, name: &str) -> syn::Result<()> {
    let each = if name == "items" { "item" } else { "value" };
    let mut keys = Keys::new(format!(
        "is already set, and `{name}(...)` takes each key once"
    ));
    // An empty list is syn's to refuse: it expects a nested attribute.
    meta.parse_nested_meta(|inner| {
        let key = keys.read(&inner.path)?;
        if ["open", "as", "via"].contains(&key.as_str()) {
            return Err(syn::Error::new(
                inner.path.span(),
                format!(
                    "`{key}` says how the field itself is described, and `{name}(...)` lists \
                     only the bounds each {each} is held to. Write it beside `{name}(...)`, not \
                     inside it"
                ),
            ));
        }
        check_constraint(&inner)
    })
}

/// A count `name`'s literal value: a whole number within `u64`.
fn check_count(name: &str, literal: &Lit) -> syn::Result<()> {
    match literal {
        Lit::Int(value) => value.base10_parse::<u64>().map(|_| ()),
        other => Err(syn::Error::new(
            other.span(),
            format!(
                "`{name}` takes a non-negative whole number: a literal, or a `const` expression \
                 of a primitive integer type"
            ),
        )),
    }
}

/// A numeric bound `name`'s literal value: a number, written in plain decimal, since
/// [`as_float`](crate::derive::schema::attributes::as_float) emits it as
/// written with `f64` appended.
fn check_number(name: &str, literal: &Lit) -> syn::Result<()> {
    let (token, suffix, digits) = match literal {
        Lit::Int(value) => (value.token(), value.suffix(), value.base10_digits()),
        Lit::Float(value) => (value.token(), value.suffix(), value.base10_digits()),
        other => {
            return Err(syn::Error::new(
                other.span(),
                format!(
                    "`{name}` takes a number: a literal, or a `const` expression of a primitive \
                     number type"
                ),
            ));
        }
    };
    let token = token.to_string();
    let based = ["0x", "0o", "0b"]
        .iter()
        .any(|base| token.starts_with(base));
    if suffix.is_empty() && !based {
        return Ok(());
    }
    Err(syn::Error::new(
        literal.span(),
        format!(
            "`{name}` takes a plain decimal number, as a JSON Schema bound is written: a type \
             suffix or a `0x`, `0o` or `0b` base says nothing the bound can carry. Write it as \
             `{digits}`"
        ),
    ))
}
