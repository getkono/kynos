//! The values the two content annotations take: `content_encoding` one of the
//! encodings JSON Schema points to, and `content_media_type` an RFC 9110 media
//! type.

use syn::LitStr;

use crate::derive::common::non_token_message;

/// A `content_encoding`'s value, which JSON Schema takes from the RFCs it
/// points to.
pub(super) fn check_encoding(encoding: &LitStr) -> syn::Result<()> {
    if ENCODINGS.contains(&encoding.value().as_str()) {
        return Ok(());
    }
    Err(syn::Error::new(
        encoding.span(),
        format!(
            "{:?} is not an encoding `contentEncoding` names: JSON Schema takes them from \
             RFC 4648 and RFC 2045, which are `base16`, `base32`, `base32hex`, `base64`, \
             `base64url` and `quoted-printable`, written in lowercase. A string carrying \
             its content unencoded needs no key",
            encoding.value()
        ),
    ))
}

/// A `content_media_type`'s value, which must be a media type.
pub(super) fn check_media_type(media_type: &LitStr) -> syn::Result<()> {
    if is_media_type(&media_type.value()) {
        return Ok(());
    }
    Err(syn::Error::new(
        media_type.span(),
        format!(
            "{:?} is not a media type, which `contentMediaType` must be: a type and a \
             subtype, each a token, joined by `/` and optionally followed by `; name=value` \
             parameters, as in `image/png` or `text/plain; charset=utf-8` (RFC 9110 \
             section 8.3.1)",
            media_type.value()
        ),
    ))
}

/// The `contentEncoding` values JSON Schema 2020-12 (validation, section 8.3)
/// points to: RFC 4648's, and RFC 2045's sections 6.7 and 6.8.
const ENCODINGS: &[&str] = &[
    "base16",
    "base32",
    "base32hex",
    "base64",
    "base64url",
    "quoted-printable",
];

/// Whether `value` is RFC 9110's `media-type` (section 8.3.1):
/// `type "/" subtype *( OWS ";" OWS [ parameter ] )`, each `parameter` a
/// `token "=" ( token / quoted-string )`.
fn is_media_type(value: &str) -> bool {
    const OWS: [char; 2] = [' ', '\t'];
    let token = |text: &str| non_token_message(text, "", "").is_none();

    let end = value.find([';', ' ', '\t']).unwrap_or(value.len());
    let Some((kind, subtype)) = value[..end].split_once('/') else {
        return false;
    };
    if !token(kind) || !token(subtype) {
        return false;
    }

    let mut rest = &value[end..];
    while !rest.is_empty() {
        let Some(after) = rest.trim_start_matches(OWS).strip_prefix(';') else {
            return false;
        };
        rest = after.trim_start_matches(OWS);
        // An empty parameter, which the grammar's `[ parameter ]` allows.
        if rest.is_empty() || rest.starts_with(';') {
            continue;
        }
        let Some((name, after)) = rest.split_once('=') else {
            return false;
        };
        if !token(name) {
            return false;
        }
        rest = if let Some(quoted) = after.strip_prefix('"') {
            let Some(after) = after_quoted_string(quoted) else {
                return false;
            };
            after
        } else {
            let end = after.find([';', ' ', '\t']).unwrap_or(after.len());
            if !token(&after[..end]) {
                return false;
            }
            &after[end..]
        };
    }
    true
}

/// What follows a `quoted-string` (RFC 9110 section 5.6.4) whose opening quote
/// has been read, or `None` where it never closes or holds a control character.
fn after_quoted_string(text: &str) -> Option<&str> {
    let mut characters = text.char_indices();
    while let Some((index, character)) = characters.next() {
        let character = match character {
            '"' => return Some(&text[index + 1..]),
            '\\' => characters.next()?.1,
            other => other,
        };
        if character.is_ascii_control() && character != '\t' {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests;
