use super::Callback;
use crate::model::paths::item::PathItem;

/// Extensions count, as for a Responses Object.
#[test]
fn a_callback_is_empty_only_when_it_holds_neither_a_path_item_nor_an_extension() {
    assert!(Callback::new().is_empty());

    let declared = Callback::new().with("{$request.body#/url}", PathItem::new());
    assert!(!declared.is_empty());

    let mut extended = Callback::new();
    extended.extensions.insert("x-retries", 3);
    assert!(!extended.is_empty());
}

#[test]
fn a_callback_that_is_not_a_map_is_refused_by_what_it_should_have_been() {
    let error = serde_json::from_value::<Callback>(serde_json::json!(["not a map"]))
        .expect_err("a Callback Object is a map");

    assert_eq!(
        error.to_string(),
        "invalid type: sequence, expected a map of runtime expressions to path items"
    );
}
