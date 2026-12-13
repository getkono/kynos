//! Two rate limiters of one spelling, naming one problem type, compose on
//! one route, at one scope or at two.
//!
//! They answer the same 429 with the same fields, so a consumer has nothing to
//! tell apart. The first router is the control for
//! `antipattern/rate_limits_naming_different_problem_types_collide.rs`, which
//! differs only in the problem type the group's limiter names.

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
    router::{
        group::{Group, SafeMethods},
        operation::Route,
    },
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

fn main() {
    let _ = Router::<()>::new()
        .intercept(RateLimit::new(Fixed).problem_type::<Throttled>())
        .group(Group::new("/reads").intercept(RateLimit::new(Fixed).problem_type::<Throttled>()));

    // At one scope, and scoped to methods, under `about:blank`.
    let _ = Router::<()>::new()
        .intercept(RateLimit::new(Fixed))
        .intercept(RateLimit::new(Fixed))
        .group(Group::new("/reads").intercept_when(SafeMethods, RateLimit::new(Fixed)));
}
