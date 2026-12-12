//! An item bound on a string could never fire, so it does not compile: an
//! array's own `min_items`, and `items(...)`, which bounds each item. Nor does
//! `values(...)` on an array, which holds no values. The control is
//! `pass/schema_field_constraints.rs`, where each bound sits on a field of its
//! own kind.

#[derive(kynos::Schema)]
struct Order {
    #[schema(min_items = 1)]
    name: String,
}

#[derive(kynos::Schema)]
struct Labelled {
    #[schema(items(max_length = 128))]
    label: String,
}

#[derive(kynos::Schema)]
struct Headed {
    #[schema(values(max_length = 128))]
    headers: Vec<String>,
}

fn main() {}
