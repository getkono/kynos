use super::IntoResponse;
use crate::http::{Request, Response, StatusCode, body::Body};

/// A rejection of an application's own, which writes one form of itself.
struct Refused;

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::IM_A_TEAPOT;
        response
    }
}

/// A rejection that overrides neither half of the served form answers a routed
/// request with the response it writes anywhere else.
#[test]
fn a_rejection_with_no_served_form_answers_with_its_own_response() {
    let (parts, _) = Request::new(Body::empty()).into_parts();

    assert_eq!(
        Refused.__into_response_for(&parts).status(),
        StatusCode::IM_A_TEAPOT
    );
}
