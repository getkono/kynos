use std::task::{Context, Waker};

use bytes::Bytes;

use super::RequestBody;

/// Once its first octets are sent, or where there are none, a stalled body
/// says nothing more: an empty chunk would have the framing ask again at once,
/// which spins rather than stalls.
#[test]
fn a_body_stalled_after_nothing_is_pending_on_its_first_poll() {
    let mut context = Context::from_waker(Waker::noop());
    let mut body = RequestBody::StalledAfter(Bytes::new());

    assert!(body.poll_chunk(&mut context).is_pending());
}
