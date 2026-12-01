use proc_macro2::Span;

use super::admit_deprecated;

/// The version described decides, whichever one this build describes.
#[test]
fn a_deprecation_is_admitted_exactly_where_the_model_has_its_field() {
    assert!(admit_deprecated(Span::call_site(), true).is_ok());
    let error = admit_deprecated(Span::call_site(), false).expect_err("3.1 has no such field");
    assert!(
        error.to_string().contains("enable the `openapi32` feature"),
        "{error}"
    );
}
