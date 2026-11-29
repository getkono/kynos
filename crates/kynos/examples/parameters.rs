//! Everything a handler can read from a request head, including a hand-written
//! extractor.
//!
//! Run it with cookie parameters on:
//!
//! ```text
//! cargo run -p kynos --example parameters --features cookie
//! ```
//!
//! Five things are worth noticing:
//!
//! * **Every argument declares itself.** There is no `Request`, no `HeaderMap`,
//!   no `Body`. An operation cannot read something its description never
//!   mentions, because the only way in is a type that says what it reads.
//! * **Some arguments declare that they read nothing.** `MatchedPath` and
//!   `ConnectInfo` implement `Describe` with an empty body. That is a claim a
//!   reviewer can see, not a step somebody skipped: a consumer cannot observe
//!   either of them, so the description must not mention them.
//! * **Three header names are refused.** `Accept`, `Content-Type` and
//!   `Authorization` are compile errors in a `HeaderParams` group, because the
//!   specification says a parameter definition for them is ignored — a claim no
//!   consumer will honour is worse than no claim. The diagnostic names the
//!   right tool for each.
//! * **A parameter is one value.** Each field is a `ParamValue`: read with
//!   `FromStr`, written with `Display`, and described by a schema that is not
//!   an object or an array. `UserId` below derives `FromStr` and `Display`
//!   through the integer it wraps, and `Order` derives them from the names its
//!   schema lists, which its `UnitEnum` exposes as `as_str` and `VARIANTS`.
//!   `Release` is two numbers travelling as one string, described as that
//!   string by `#[schema(string)]` and carried by its own `FromStr`. A
//!   query `Vec<T>` is the one list, of `ParamValue` items:
//!   repeated pairs by default, or one comma-separated pair under
//!   `#[param(explode = false)]`. `#[param(default = ...)]` gives an absent
//!   parameter its value, and `#[param(flatten)]` shares a group, such as
//!   `Paging`, between the groups that page. A route of one variable takes
//!   its `ParamValue` alone, as `delete_user`'s `Path<UserId>` does.
//! * **A hand-written extractor is a first-class one.** `ApiVersion` below
//!   implements the same two traits the derives implement. Nothing about the
//!   derived path is privileged, which is what makes the rule "every argument
//!   describes itself" enforceable rather than aspirational.

// The traits are written as an application writes them, with `async fn`,
// where a body that happens not to wait would otherwise be a `ready`.
#![allow(clippy::unused_async_trait_impl)]

use std::net::Ipv4Addr;

use kynos::{
    extract::{
        FromRequestParts,
        connection::{ConnectInfo, MatchedPath},
        describe::Describe,
        params::{cookie::Cookies, header::Headers},
    },
    http::Parts,
    openapi::{Parameter, ParameterIn},
    prelude::*,
    router::operation::OperationCx,
    schema::{UnitEnum, registry::Registry},
    server::Server,
};
use serde::{Deserialize, Serialize};

/// A user of the service.
#[derive(Schema, Serialize, Deserialize)]
struct User {
    id: u64,
    name: String,
}

/// A user's identifier, as a path carries it.
///
/// A newtype rather than a bare `u64`, so a handler cannot pass some other
/// number where a user is meant. It is still one integer on the wire, which is
/// what `ParamValue` asks it to promise: the derive reads and writes it
/// through the `u64`. Its schema is written by hand, inline as a bare `u64`'s
/// rather than a component of its own.
#[derive(kynos::ParamValue)]
struct UserId(u64);

impl Schema for UserId {
    fn schema(registry: &mut Registry) -> kynos::openapi::Schema {
        u64::schema(registry)
    }
}

/// What `/users/{id}` captures.
#[allow(dead_code)]
#[derive(Schema, PathParams)]
struct UserPath {
    /// A path parameter's name must match the template's variable, and the
    /// derive checks that against `EndpointMeta::PATH_VARIABLES` at compile
    /// time rather than at startup.
    id: UserId,
}

/// Which way a list runs.
///
/// Derived rather than written out: `Display` writes `asc` and `desc`, the
/// names the schema's `enum` lists, and `FromStr` reads exactly those, so the
/// description and the decoder cannot drift apart.
#[allow(dead_code)]
#[derive(Schema, Serialize, Deserialize, kynos::ParamValue)]
#[serde(rename_all = "lowercase")]
enum Order {
    Asc,
    Desc,
}

/// A release, `<major>.<minor>`, as a query carries it.
///
/// Two numbers that travel as one string, so its schema is that string:
/// `#[schema(string)]` describes the text `Display` writes and `FromStr` reads,
/// bounded and illustrated on the type, and `ParamValue` keeps both impls.
#[derive(Schema, kynos::ParamValue)]
#[schema(string, max_length = 11, examples("1.2"))]
struct Release {
    major: u32,
    minor: u32,
}

impl std::fmt::Display for Release {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl std::str::FromStr for Release {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (major, minor) = text.split_once('.').ok_or("no `.` between two numbers")?;
        Ok(Self {
            major: major
                .parse()
                .map_err(|_| "the major version is no number")?,
            minor: minor
                .parse()
                .map_err(|_| "the minor version is no number")?,
        })
    }
}

/// How many users a page holds when the client does not say.
const DEFAULT_PER_PAGE: u32 = 20;

/// How any list is paged, declared once and flattened into each group that
/// pages.
#[allow(dead_code)]
#[derive(QueryParams)]
struct Paging {
    /// Optional, because the type is.
    after: Option<u64>,

    /// `rename` is what lets a Rust name and a wire name differ without either
    /// being written twice. Both derives read serde's `rename` too, so a type
    /// that already carries one does not repeat itself. An absent `per_page`
    /// binds the default, which the description states beside the bounds it
    /// is checked against when the router is built.
    #[param(rename = "per_page", default = DEFAULT_PER_PAGE)]
    #[schema(minimum = 1, maximum = 100)]
    per: u32,
}

/// How the user list is paged and filtered.
#[allow(dead_code)]
#[derive(QueryParams)]
struct Page {
    /// `after` and `per_page`, decoded and described by `Paging` itself.
    #[param(flatten)]
    paging: Paging,

    /// Refused with the names it accepts when it is none of them.
    order: Option<Order>,

    /// Every pair named `tag`, `?tag=a&tag=b`; empty when there is none.
    tag: Vec<String>,

    /// One pair of comma-separated orders, `?sort=asc,desc`.
    #[param(explode = false)]
    sort: Vec<Order>,

    /// Users seen since a release, `?since=1.2`.
    since: Option<Release>,
}

/// Conditional-request headers.
///
/// A group rather than one argument per header, so the operation's parameter
/// list and the handler's destructuring come from a single declaration.
#[allow(dead_code)]
#[derive(HeaderParams)]
struct Conditional {
    #[header(rename = "If-None-Match")]
    if_none_match: Option<String>,

    #[header(rename = "If-Modified-Since")]
    if_modified_since: Option<String>,
}

/// A session cookie that is *not* a credential.
///
/// A cookie carrying credentials is a `SecurityScheme`, not a parameter, which
/// is why there is no whole-jar extractor to reach for. This one carries a
/// display preference.
#[allow(dead_code)]
#[derive(kynos::CookieParams)]
struct Preferences {
    #[cookie(rename = "ui_theme")]
    theme: String,
}

/// The API version a client asked for, read from a custom header.
///
/// Hand-written to show that the derives are a convenience rather than a
/// privilege: this implements exactly the two traits they implement, and a
/// handler cannot tell the difference.
///
/// Header-based versioning is a documented anti-pattern — it hides the version
/// from a URL, a cache key and a browser address bar. This is here as the
/// mechanism, not as a recommendation.
struct ApiVersion(u32);

impl<C: Sync> FromRequestParts<C> for ApiVersion {
    /// The rejection is where the operation's 400 comes from. An extractor
    /// never lists its own failure responses; `Handler::describe` unions them,
    /// which is why one cannot be forgotten.
    type Rejection = kynos::error::rejection::HeaderRejection;

    async fn from_request_parts(parts: &mut Parts, context: &C) -> Result<Self, Self::Rejection> {
        let _ = context;

        // Absent, non-ASCII and unparseable are one rejection, because the
        // operation documents one 400 and a client can act on all three the
        // same way.
        let invalid = |detail: &str| kynos::error::rejection::HeaderRejection::Invalid {
            name: "X-Api-Version".to_owned(),
            detail: detail.to_owned(),
        };

        let value = parts
            .headers
            .get("X-Api-Version")
            .ok_or_else(|| invalid("the header is required"))?;

        value
            .to_str()
            .map_err(|_| invalid("the value is not ASCII"))?
            .parse()
            .map(Self)
            .map_err(|_| invalid("the value is not a version number"))
    }
}

impl Describe for ApiVersion {
    fn describe(operation: &mut OperationCx<'_>) {
        let schema = <u32 as kynos::schema::Schema>::schema(operation.registry());
        let mut parameter = Parameter::new("X-Api-Version", ParameterIn::Header, schema);
        parameter.description = Some("The API version this client was written against".to_owned());
        parameter.required = Some(true);
        operation.add_parameter(parameter);
    }
}

/// Fetches one user.
///
/// Seven arguments, and the description lists exactly the eleven things a
/// consumer can observe: one path variable, six query parameters, two
/// conditional headers, one cookie and one custom header. `MatchedPath` and `ConnectInfo`
/// contribute nothing, by saying so.
#[kynos::get("/users/{id}")]
#[allow(clippy::too_many_arguments)]
async fn get_user(
    Path(path): Path<UserPath>,
    Query(page): Query<Page>,
    Headers(conditional): Headers<Conditional>,
    Cookies(preferences): Cookies<Preferences>,
    version: ApiVersion,
    matched: MatchedPath,
    peer: ConnectInfo,
) -> Json<User> {
    // `matched` is the `paths` key with its `{}` intact, never the request's
    // own path, which is what makes it a bounded metric label.
    println!("v{} from {} for {}", version.0, peer.0, matched.0);
    // A derived enum's wire name, borrowed rather than formatted.
    let order = page.order.as_ref().map_or("unordered", UnitEnum::as_str);
    println!("listed {order}");
    let _ = (page, conditional, preferences);

    Json(User {
        id: path.id.0,
        name: "Ada Lovelace".to_owned(),
    })
}

/// Removes one user.
///
/// A route of one variable takes the value alone: `Path<UserId>` reads `{id}`
/// with no one-field group, and the description names the parameter after the
/// variable. A template of two variables beside it is a compile error.
#[kynos::delete("/users/{id}")]
async fn delete_user(Path(id): Path<UserId>) -> NoContent {
    println!("removed {}", id.0);
    NoContent
}

#[tokio::main]
async fn main() -> kynos::Result<()> {
    let router = Router::<()>::new().mount(kynos::routes![get_user, delete_user]);

    let document = router.openapi()?;
    println!("{}", document.to_json()?);

    Server::new(router.build(())?)
        .bind((Ipv4Addr::UNSPECIFIED, 3000))
        .serve()
        .await?;
    Ok(())
}
