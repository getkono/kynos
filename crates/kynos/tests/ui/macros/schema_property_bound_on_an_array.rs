//! A property bound on an array could never fire, so it does not compile. The
//! control is `pass/schema_field_constraints.rs`, where `max_properties`
//! sits on a map.

#[derive(kynos::Schema)]
struct Webhook {
    #[schema(max_properties = 8)]
    headers: Vec<String>,
}

fn main() {}
