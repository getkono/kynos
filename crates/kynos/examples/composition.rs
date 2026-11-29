//! Assembling a router from parts, and where a tag comes from.
//!
//! Run it without the JSON codec, since no body here is a codec's: the one
//! body, `/ready`'s 503 problem document, is the framework's own:
//!
//! ```text
//! cargo run -p kynos --example composition --no-default-features \
//!   --features openapi31,macros,server,http1
//! ```
//!
//! Seven things are worth noticing:
//!
//! * **Scope in the document matches scope in the router, exactly.** A group's
//!   prefix joins each path beneath it, its tag lands on each operation, and
//!   its interceptors contribute to each description. Nobody maintains that by
//!   hand, which is why attaching authentication to a group documents it
//!   correctly on every operation underneath.
//! * **A tag is a type.** `#[derive(Tag)]` on a unit struct, so a misspelling
//!   is a compile error rather than a second tag in the emitted document. It
//!   can be applied at four scopes, and they add rather than override. Each
//!   scope registers the tag's metadata as well as its name, which is why
//!   `Admin` reaches the document's `tags` from the attribute on
//!   `suspend_user` and from nowhere else.
//! * **`nest` and `merge` differ in whether a prefix is introduced.** `nest`
//!   puts a whole router under a path; `merge` unions two operation sets at the
//!   same level. Neither can produce a path the description cannot express.
//! * **The panic policy is in the type.** `catch_panics` returns a differently
//!   parameterised `Router`, so whether an operation has a recovery boundary is
//!   decided at compile time and its 500 is contributed for the same reason.
//! * **An interceptor can cover one operation.** `get_user.intercept(..)`
//!   inside `routes!` gives that operation its own deadline without a group of
//!   its own, so groups stay one per resource. `Endpoints::from_routes` lets a
//!   function return those operations, interceptor and all, and the group they
//!   are mounted in keeps it out of its type: `users` returns `Group<()>`.
//! * **A link knows where its target was mounted.** `suspend_user` extracts a
//!   `Link<get_user>` and redirects through it, so the `/users` prefix only
//!   the group names reaches the `Location`. A link to an operation the router
//!   does not mount fails `validate` and `build`, which is also why the admin
//!   router is only ever validated nested.
//! * **Readiness leaves before the listeners do.** `/ready` answers from the
//!   `Readiness` extractor, which reads not-ready from the first shutdown
//!   signal, while `deregistration_delay` keeps the server accepting for five
//!   more seconds. A load balancer probing `/ready` stops routing here before
//!   any connection is refused; only then does the drain begin.
//!
//! `api` returns the finished router sealed. Every `intercept` changes the
//! router's type parameters, so they are not worth spelling out; `Sealed<()>`
//! names only the context, keeps what `validate`, `openapi` and `build` need,
//! and `main` describes and builds the one value.
//!
//! `EndpointBuilder` is the escape hatch for a route set that is not known at
//! compile time. It is deliberately weaker: it cannot check that a handler's
//! path parameters match its path template, because at that point the template
//! is a value rather than a literal.

use std::{net::Ipv4Addr, time::Duration};

use kynos::{
    extract::link::Link,
    middleware::limits::timeout::Timeout,
    openapi::{Method, PathTemplate},
    prelude::*,
    router::{
        endpoint::{builder::EndpointBuilder, set::Endpoints},
        policy::{FallbackPolicy, TrailingSlashPolicy},
        sealed::Sealed,
    },
    server::Server,
    server::{lifecycle::Readiness, shutdown::Shutdown},
};

/// Everything a consumer does with their own account.
///
/// With no `name`, a tag is its own identifier — so there is no string to
/// misspell in the first place.
#[derive(Tag)]
struct Users;

/// Operational endpoints, which a consumer never calls.
#[derive(Tag)]
#[tag(name = "ops", description = "Health and readiness")]
struct Ops;

/// Everything an administrator does.
#[derive(Tag)]
#[tag(name = "admin", description = "Restricted to staff")]
struct Admin;

/// Reports liveness.
#[kynos::get("/live", tag = Ops)]
async fn live() -> NoContent {
    NoContent
}

/// Why `/ready` refuses: the server has been told to shut down.
#[derive(Debug, thiserror::Error, ApiError)]
#[error("the server is shutting down")]
#[problem(status = 503)]
struct NotReady;

/// Reports readiness.
///
/// The fourth tag scope: written on the attribute, so it is a fact about the
/// operation rather than about what encloses it — and the only one readable
/// without building a router, as `EndpointMeta::TAGS`.
#[kynos::get("/ready", tag = Ops)]
async fn ready(readiness: Readiness) -> Result<NoContent, NotReady> {
    if readiness.is_ready() {
        Ok(NoContent)
    } else {
        Err(NotReady)
    }
}

/// Lists users.
///
/// Untagged here: the group it is mounted in supplies `Users`, which is the
/// scope the tag actually belongs to.
#[kynos::get("/", catch_panics)]
async fn list_users() -> NoContent {
    NoContent
}

/// Fetches one user.
#[kynos::get("/{id}")]
async fn get_user(Path(path): Path<UserPath>) -> NoContent {
    println!("reading {}", path.id);
    NoContent
}

/// What `/{id}` captures.
#[allow(dead_code)]
#[derive(Schema, PathParams)]
struct UserPath {
    id: u64,
}

/// Suspends a user, and points the client at the user it suspended.
///
/// `operation` takes the method as an argument; it is the same as `#[patch]`
/// here. It accepts only a method the router can mount: one of the eight
/// OpenAPI 3.1 names, such as `PATCH`, or `QUERY` under the `openapi32`
/// feature. Any other method — `PROPFIND`, `LOCK` — is a compile error.
#[kynos::operation(method = "PATCH", path = "/{id}/suspension", tag = Admin)]
async fn suspend_user(user: Link<get_user>, Path(path): Path<UserPath>) -> Redirect<303> {
    println!("suspending {}", path.id);
    // `/users/{id}`: this router never names `/users`, the group does.
    Redirect::to(user.uri(path))
}

/// A router that knows nothing about where it will be mounted.
///
/// This is what makes a subsystem reusable: it declares its own paths relative
/// to nothing, and `nest` decides where they land.
fn admin_router() -> Router<()> {
    // No `.tag::<Admin>()`: `suspend_user` names it on its own attribute, which
    // is enough to put `admin` on the operation *and* its description in the
    // document's `tags`.
    Router::<()>::new().mount(kynos::routes![suspend_user])
}

/// A router assembled from a builder rather than from attributes.
///
/// Reach for this only when the route set is not known at compile time.
fn dynamic_router() -> Router<()> {
    let endpoint = EndpointBuilder::new(
        Method::Get,
        PathTemplate::parse("/version").expect("valid path"),
        version,
    )
    .operation_id("getVersion")
    .summary("The running build")
    .tag::<Ops>()
    .deprecated();

    Router::<()>::new().mount(endpoint)
}

/// Reports the running build.
async fn version() -> NoContent {
    NoContent
}

/// The user operations, as the resource's module would hand them out: a named
/// type a function can return, still carrying the one operation's own
/// interceptor for the mount site to check.
fn user_routes() -> Endpoints<(), kynos::stack![Timeout]> {
    // The fifth scope an interceptor has: one operation.
    Endpoints::from_routes(kynos::routes![
        list_users,
        get_user.intercept(Timeout::new(Duration::from_secs(2)))
    ])
}

/// The users resource. A group is the recommended unit of API structure, one
/// per resource, and the second tag scope, with the prefix that joins each path
/// beneath.
///
/// `Group<()>` names what the group applies and nothing its operations hold, so
/// giving an operation another interceptor changes no signature here.
fn users() -> Group<()> {
    Group::new("/users").tag::<Users>().mount(user_routes())
}

/// The whole API, as one value both the document and the service come from.
fn api() -> Sealed<()> {
    Router::<()>::new()
        // The first tag scope: everything in this router, whatever else it
        // also carries.
        .tag::<Ops>()
        .group(users())
        // `nest` introduces a prefix; the nested router did not know it.
        .nest("/admin", admin_router())
        // `merge` does not; the two operation sets union at this level.
        .merge(dynamic_router())
        .mount(kynos::routes![live, ready])
        // A problem document rather than an empty body, so a client sees why.
        .not_found(FallbackPolicy::Problem)
        .method_not_allowed(FallbackPolicy::Problem)
        // 308 rather than 301, so the method and body survive the replay.
        .trailing_slashes(TrailingSlashPolicy::Redirect)
        .seal()
}

#[tokio::main]
async fn main() -> kynos::Result<()> {
    let router = api();

    // Worth an integration test of its own: this catches the mistakes that only
    // show up across a whole API, such as a duplicated `operationId` or two
    // paths differing only in variable name.
    for violation in router.validate()? {
        println!("{violation}");
    }

    let document = router.openapi()?;
    println!("{}", document.to_json()?);

    Server::new(router.build(())?)
        .bind((Ipv4Addr::UNSPECIFIED, 3000))
        .graceful_shutdown(Shutdown::signals())
        // Out of rotation for five seconds, then up to twenty to drain: the
        // two add up, inside a 30-second termination window.
        .deregistration_delay(Duration::from_secs(5))
        .shutdown_timeout(Duration::from_secs(20))
        .serve()
        .await?;
    Ok(())
}
