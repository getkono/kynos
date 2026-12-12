//! A flattened map's members are written into the object carrying it, which
//! the parent's schema describes, so a bound on the map's own members would
//! describe nothing and is refused.
//!
//! The control is `pass/schema_field_constraints.rs`, where the same bound
//! sits on a named field holding the map.

use std::collections::BTreeMap;

#[derive(kynos::Schema, serde::Serialize)]
struct Webhook {
    url: String,
    #[serde(flatten)]
    #[schema(open, max_properties = 8)]
    headers: BTreeMap<String, String>,
}

fn main() {}
