use serde_json::json;

use super::may_hold_blocker;
use crate::model::schema::Schema;

/// A schema holding no 3.2 member is ruled out before it is serialized, which
/// is all the typed reading is for.
#[test]
fn a_schema_holding_no_three_two_member_is_ruled_out() {
    for schema in [
        json!(true),
        json!({"$ref": "#/components/schemas/Order"}),
        json!({"type": "object", "properties": {"id": {"type": "string"}}}),
        json!({"xml": {"name": "order"}}),
        // A holder without its member, and the member without its holder.
        json!({"x-vendor": {"nodeType": "element"}}),
        json!({"x-vendor": {"xml": {"name": "order"}}}),
        json!({"x-vendor": [{"xml": {"name": "order"}}, 1, "xml"]}),
        json!({"x-vendor": {"element": {"nodeType": "element"}}}),
        json!({"items": {"x-vendor": {"xml": "nodeType"}}}),
    ] {
        let read: Schema = serde_json::from_value(schema.clone()).expect("a schema");
        assert!(!may_hold_blocker(&read), "{schema}");
    }
}
