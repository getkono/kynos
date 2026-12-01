//! How a case policy spells a derived `operationId`, and which responses a
//! status range reaches.

use kynos_openapi::{Header, RefOr, Response, Responses, Schema, StatusPattern};

use super::{OperationCx, OperationIdCase};
use crate::schema::registry::Registry;

/// A header declared on a range reaches each code inside the range and the
/// range itself, and no response outside it.
#[test]
fn a_header_on_a_range_reaches_only_the_responses_it_covers() {
    let mut responses = Responses::new();
    for code in [200, 299, 304, 404] {
        responses = responses.with(code, Response::new("a code"));
    }
    for range in [StatusPattern::Success, StatusPattern::ClientError] {
        responses = responses.with_pattern(range, RefOr::Item(Response::new("a range")));
    }

    let mut registry = Registry::default();
    let mut operation = OperationCx::new(&mut registry);
    operation.add_responses(&responses);
    operation.add_response_header(
        StatusPattern::Success,
        "X-Total",
        &Header::new(Schema::any()),
    );

    let mut carrying: Vec<String> = operation
        .finish()
        .responses
        .responses
        .into_iter()
        .filter(|(_, response)| {
            matches!(response, RefOr::Item(response) if response.headers.contains_key("X-Total"))
        })
        .map(|(status, _)| status)
        .collect();
    carrying.sort_unstable();
    assert_eq!(carrying, ["200", "299", "2XX"]);
}

/// Each case joins the words `_` separates, keeping every letter but a word's
/// first as written, and leaves the identifier alone as written.
#[test]
fn each_case_joins_the_words_an_underscore_separates() {
    let cases: [(&str, [&str; 3]); 6] = [
        ("get_user", ["get_user", "getUser", "GetUser"]),
        ("head_file", ["head_file", "headFile", "HeadFile"]),
        ("list", ["list", "list", "List"]),
        ("get_v2_items", ["get_v2_items", "getV2Items", "GetV2Items"]),
        // The rest of a word is not lowered: `HTTP` was written so.
        (
            "get_HTTP_status",
            ["get_HTTP_status", "getHTTPStatus", "GetHTTPStatus"],
        ),
        // An asset's identifier, from a prefix and a path.
        (
            "asset_css_main_css",
            ["asset_css_main_css", "assetCssMainCss", "AssetCssMainCss"],
        ),
    ];
    for (id, [as_written, lower, upper]) in cases {
        assert_eq!(OperationIdCase::AsWritten.apply(id), as_written, "{id}");
        assert_eq!(OperationIdCase::LowerCamel.apply(id), lower, "{id}");
        assert_eq!(OperationIdCase::UpperCamel.apply(id), upper, "{id}");
    }
}

/// An underscore at either end or doubled separates no word, and one that is
/// all underscores keeps its spelling rather than becoming empty, which no
/// `operationId` may be.
#[test]
fn an_underscore_that_separates_no_word_is_dropped() {
    assert_eq!(OperationIdCase::LowerCamel.apply("_get__user_"), "getUser");
    assert_eq!(OperationIdCase::UpperCamel.apply("Get_user"), "GetUser");
    assert_eq!(OperationIdCase::LowerCamel.apply("Get_user"), "getUser");
    assert_eq!(OperationIdCase::LowerCamel.apply("__"), "__");
}
