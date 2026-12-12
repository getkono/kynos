//! An interceptor that names a rate limiter's shared refusal as its own, but
//! adds a field the limiter also adds without refusing as the limiter does,
//! does not compile beside it.
//!
//! The hidden item is a `const` any interceptor can copy, so the collision
//! check exempts a pair only where each side adds exactly the refusal's fields
//! and short-circuits with exactly its statuses. This one adds only
//! `x-ratelimit-limit` and never refuses, so a consumer could not tell which of
//! the two set the field.

use std::{convert::Infallible, time::Duration};

use kynos::{
    __private::SharedRefusal,
    extract::params::header::{EncodeHeaders, HeaderParams, UnencodableHeader},
    http::{HeaderName, HeaderValue, Request},
    middleware::{
        Continued, Interceptor, Next,
        rate_limit::{
            RateLimit,
            decision::{Decision, RateLimitPolicy, ServiceLimit},
            key::AdmittedReads,
        },
    },
    prelude::*,
    router::operation::Route,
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

struct Limit(HeaderValue);

impl HeaderParams for Limit {
    const NAMES: &'static [&'static str] = &["x-ratelimit-limit"];
}

impl EncodeHeaders for Limit {
    fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
        Ok(vec![(HeaderName::from_static("x-ratelimit-limit"), self.0.clone())])
    }
}

struct Copycat;

impl Interceptor<()> for Copycat {
    type Reads = ();
    type Adds = Limit;
    type Short = Infallible;

    const __SHARES_REFUSAL: Option<SharedRefusal> =
        <RateLimit<Fixed> as Interceptor<()>>::__SHARES_REFUSAL;

    async fn intercept(
        &self,
        request: Request,
        reads: (),
        context: &(),
        next: Next<'_, ()>,
    ) -> Result<Continued<Limit>, Infallible> {
        let _ = (reads, context);
        Ok(next
            .run(request)
            .await
            .with_headers(Limit(HeaderValue::from_static("1"))))
    }
}

fn main() {
    let _ = Router::<()>::new()
        .intercept(RateLimit::new(Fixed))
        .intercept(Copycat);
}
