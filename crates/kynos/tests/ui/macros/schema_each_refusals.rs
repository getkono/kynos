//! `items(...)` and `values(...)` list only the bounds each item or value is
//! held to, so a key describing the field itself is refused inside one, and
//! so is a list naming no bound.
//!
//! The control is `pass/schema_field_constraints.rs`, where each list names
//! bounds and `as` would sit beside it.

#[derive(kynos::Schema)]
struct Described {
    #[schema(items(as = String))]
    labels: Vec<String>,
}

#[derive(kynos::Schema)]
struct Empty {
    #[schema(values())]
    headers: std::collections::BTreeMap<String, String>,
}

fn main() {}
