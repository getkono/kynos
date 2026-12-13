//! Two rate limiters naming different problem types do not compile on one
//! route.
//!
//! Each answers a 429 carrying its own type, so a consumer meeting one could
//! not tell which limiter replied. Two naming the same type compose, as
//! `pass/rate_limits_sharing_a_refusal_compose.rs` shows.

use std::time::Duration;

use kynos::{
    error::problem::ProblemType,
    http::Request,
    middleware::rate_limit::{
        RateLimit,
        decision::{Decision, RateLimitPolicy, ServiceLimit},
        key::AdmittedReads,
    },
    prelude::*,
    router::{group::Group, operation::Route},
};

struct Fixed;

impl RateLimitPolicy<()> for Fixed {
    fn reads_admitted(&self) -> AdmittedReads {
        AdmittedReads::none()
    }

    async fn check(&self, _: &Request, _: Route<'_>, _: &()) -> Decision {
        Decision::allow(ServiceLimit::new("fixed", 10, 9, Duration::from_secs(1)))
    }
}

struct Throttled;

impl ProblemType for Throttled {
    const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/throttled");
}

struct Overdrawn;

impl ProblemType for Overdrawn {
    const TYPE_URI: Option<&'static str> = Some("https://errors.example.com/overdrawn");
}

fn main() {
    let _ = Router::<()>::new()
        .intercept(RateLimit::new(Fixed).problem_type::<Throttled>())
        .group(Group::new("/reads").intercept(RateLimit::new(Fixed).problem_type::<Overdrawn>()));
}
