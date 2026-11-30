use super::{Info, License};

#[test]
fn info_serializes_only_the_required_fields_when_bare() {
    let json = serde_json::to_string(&Info::new("Orders", "1.0.0")).expect("serializable");
    assert_eq!(json, r#"{"title":"Orders","version":"1.0.0"}"#);
}

#[test]
fn a_license_serializes_only_the_link_it_carries() {
    let json = serde_json::to_string(&License::spdx("MIT", "MIT")).expect("serializable");
    assert_eq!(json, r#"{"name":"MIT","identifier":"MIT"}"#);
}

#[test]
fn a_license_setting_both_links_does_not_deserialize() {
    let error = serde_json::from_value::<License>(serde_json::json!({
        "name": "MIT",
        "identifier": "MIT",
        "url": "https://example.com/LICENSE",
    }))
    .expect_err("`identifier` and `url` are mutually exclusive");

    assert_eq!(
        error.to_string(),
        "`identifier` and `url` are mutually exclusive on a License Object"
    );
}

/// A license points at its terms one way at most, and answers for that one.
#[test]
fn a_license_answers_only_for_the_link_it_carries() {
    for (license, identifier, url) in [
        (License::named("Custom"), None, None),
        (License::spdx("Custom", "MIT"), Some("MIT"), None),
        (
            License::with_url("Custom", "https://example.com/LICENSE"),
            None,
            Some("https://example.com/LICENSE"),
        ),
    ] {
        assert_eq!(license.name(), "Custom");
        assert_eq!(license.identifier(), identifier, "{license:?}");
        assert_eq!(license.url(), url, "{license:?}");
    }
}
