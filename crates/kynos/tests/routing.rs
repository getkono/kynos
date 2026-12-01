//! Routes the router declines, and the ones it does not.
//!
//! This closes anti-pattern 3 in
//! [`tests/ui/PENDING.md`](ui/PENDING.md). It is an integration case rather
//! than a `trybuild` pair because the refusal is a *run-time* one with no
//! diagnostic text of its own: `PathTemplate::parse` accepts `{*path}` on
//! purpose, since a variable name is unconstrained in OpenAPI and an externally
//! authored description holding one has to round-trip. The narrower rule
//! belongs where routes are registered, and that is where it is.
//!
//! Each refusal is paired with the control that differs in exactly the property
//! under test, for the reason `PENDING.md` gives: a negative that cannot be
//! paired with a control asserts nothing.

#![cfg(all(feature = "macros", feature = "json"))]

use kynos::{
    Error, Router,
    extract::params::path::Path,
    handler::Handler,
    openapi::{Method as OpenApiMethod, PathTemplate, SpecError, Violation},
    response::status::NoContent,
    router::{endpoint::builder::EndpointBuilder, error::RouterError, group::Group},
};

/// What `/files/{path}` captures.
#[derive(kynos::Schema, kynos::PathParams)]
struct FilePath {
    path: String,
}

/// What `/reports/{year}/{month}` captures.
#[derive(kynos::Schema, kynos::PathParams)]
struct ReportPath {
    year: u32,
    month: u32,
}

/// The handler each refused template is mounted with.
///
/// It declares the variables the *accepted* templates name, so a refusal below
/// is the path template being refused and never the handler failing to match
/// it — the two are separate checks and this file is about one of them.
async fn a_file(Path(_): Path<FilePath>) -> NoContent {
    NoContent
}

async fn a_report(Path(_): Path<ReportPath>) -> NoContent {
    NoContent
}

/// Mounts `template` on `handler` under `prefix`, and reports what building
/// said.
macro_rules! mounting {
    ($template:expr, $handler:expr) => {
        Router::<()>::new()
            .mount(EndpointBuilder::<(), _, _>::new(
                OpenApiMethod::Get,
                PathTemplate::parse($template).expect("a parsable path template"),
                $handler,
            ))
            .build(())
            .map(|_| ())
    };
}

/// The `pattern` of the one `OpaqueRoute` a result carries, if that is what it
/// is.
fn opaque_route(result: Result<(), Error>) -> Option<String> {
    match result {
        Err(Error::Invalid { violations }) => sole_opaque_route(&violations),
        _ => None,
    }
}

/// The same, over the violations `validate` reports rather than raises.
fn sole_opaque_route(violations: &[Violation<RouterError>]) -> Option<String> {
    match violations {
        [violation] => match &violation.error {
            RouterError::Spec(SpecError::OpaqueRoute { pattern }) => Some(pattern.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// A catch-all matches a set of paths no single template describes, so the
/// description could not say what the service serves.
#[test]
fn a_catch_all_route_is_refused() {
    assert_eq!(
        opaque_route(mounting!("/files/{*path}", a_file)).as_deref(),
        Some("/files/{*path}")
    );
}

/// `path!` is the template written, so one mounts where a parsed one does.
#[test]
fn a_path_literal_is_the_template_it_spells() {
    let template: PathTemplate = kynos::path!("/reports/{year}/{month}");
    assert_eq!(
        Ok(template),
        PathTemplate::parse("/reports/{year}/{month}").map_err(|error| error.to_string())
    );
}

/// The control: one variable spanning one segment is the ordinary case.
#[test]
fn a_single_segment_variable_is_accepted() {
    assert!(mounting!("/files/{path}", a_file).is_ok());
}

/// Two variables in one segment is a shape the matcher cannot take apart —
/// nothing says where the first ends.
#[test]
fn two_variables_in_one_segment_are_refused() {
    assert_eq!(
        opaque_route(mounting!("/reports/{year}{month}", a_report)).as_deref(),
        Some("/reports/{year}{month}")
    );
}

/// The control: the same two variables, one segment each.
#[test]
fn two_variables_in_two_segments_are_accepted() {
    assert!(mounting!("/reports/{year}/{month}", a_report).is_ok());
}

/// The refusal survives composition, because a prefix is applied before the
/// check rather than after it.
#[test]
fn a_catch_all_reached_through_a_prefix_is_still_refused() {
    let refused = Router::<()>::new()
        .group(
            Group::<()>::new("/v1").mount(EndpointBuilder::<(), _, _>::new(
                OpenApiMethod::Get,
                PathTemplate::parse("/files/{*path}").expect("a parsable path template"),
                a_file,
            )),
        )
        .build(())
        .map(|_| ());

    assert_eq!(opaque_route(refused).as_deref(), Some("/v1/files/{*path}"));
}

/// Mounts `method template` on `handler`.
fn at<H: Handler<(), A>, A>(
    method: OpenApiMethod,
    template: &str,
    handler: H,
) -> EndpointBuilder<(), H, A> {
    EndpointBuilder::<(), _, _>::new(
        method,
        PathTemplate::parse(template).expect("a parsable path template"),
        handler,
    )
}

/// What `/files/{name}` captures, under a name `FilePath` does not use.
#[derive(kynos::Schema, kynos::PathParams)]
struct FileName {
    name: String,
}

async fn a_named_file(Path(_): Path<FileName>) -> NoContent {
    NoContent
}

/// The violations a refused build carries.
fn refusal(result: Result<(), Error>) -> Vec<Violation<RouterError>> {
    match result {
        Err(Error::Invalid { violations }) => violations,
        Err(other) => panic!("refused for another reason: {other}"),
        Ok(()) => panic!("built"),
    }
}

/// One operation per method and path: a second `GET /files/{path}` would have
/// no `paths` slot of its own, so the build refuses rather than serving one of
/// the two.
///
/// It is reported as the duplicate operation it is, not as two templates
/// differing in variable names: there is one template here, with one variable.
#[test]
fn mounting_one_method_on_one_path_twice_fails_the_build() {
    let violations = refusal(
        Router::<()>::new()
            .mount(at(OpenApiMethod::Get, "/files/{path}", a_file))
            .mount(at(OpenApiMethod::Get, "/files/{path}", a_file))
            .build(())
            .map(|_| ()),
    );

    let [violation] = violations.as_slice() else {
        panic!("one violation: {violations:#?}");
    };
    assert_eq!(
        violation.error,
        RouterError::DuplicateOperation {
            method: OpenApiMethod::Get,
            path: "/files/{path}".to_owned(),
        }
    );
    assert_eq!(
        violation.to_string(),
        "error at #/paths/~1files~1{path}/get: operation `GET /files/{path}` is described \
         more than once; a path item holds one operation per method"
    );

    // The control: the same path under a second method is a second operation.
    assert!(
        Router::<()>::new()
            .mount(at(OpenApiMethod::Get, "/files/{path}", a_file))
            .mount(at(OpenApiMethod::Delete, "/files/{path}", a_file))
            .build(())
            .is_ok()
    );
}

/// `/files/{path}.txt` and `/files/v{name}` are two different templates, but
/// the match table has no rule for which one `/files/v1.txt` reaches, so it
/// cannot hold both. Every entry point reports that, under the second key.
#[test]
fn two_templates_the_matcher_cannot_order_fail_every_entry_point() {
    let router = || {
        Router::<()>::new()
            .mount(at(OpenApiMethod::Get, "/files/{path}.txt", a_file))
            .mount(at(OpenApiMethod::Get, "/files/v{name}", a_named_file))
    };
    let expected = "error at #/paths/~1files~1v{name}: `/files/v{name}` conflicts with \
                    `/files/{path}.txt` in the router's match table";

    let reported = router().validate().expect("a describable router");
    let [violation] = reported.as_slice() else {
        panic!("one violation: {reported:#?}");
    };
    assert_eq!(
        violation.error,
        RouterError::RouteConflict {
            pattern: "/files/v{name}".to_owned(),
            existing: "/files/{path}.txt".to_owned(),
        }
    );
    assert_eq!(violation.to_string(), expected);

    let violations = refusal(router().build(()).map(|_| ()));
    let [violation] = violations.as_slice() else {
        panic!("one violation: {violations:#?}");
    };
    assert_eq!(violation.to_string(), expected);

    // The control: two suffixes are a combination the matcher orders.
    assert!(
        Router::<()>::new()
            .mount(at(OpenApiMethod::Get, "/files/{path}.txt", a_file))
            .mount(at(OpenApiMethod::Get, "/files/{name}.csv", a_named_file))
            .build(())
            .is_ok()
    );
}

/// `/files/{path}` and `/files/{name}` match exactly the same requests, so the
/// second is refused as a duplicate of the first.
#[test]
fn two_templates_differing_only_in_variable_names_fail_the_build() {
    let violations = refusal(
        Router::<()>::new()
            .mount(at(OpenApiMethod::Get, "/files/{path}", a_file))
            .mount(at(OpenApiMethod::Get, "/files/{name}", a_named_file))
            .build(())
            .map(|_| ()),
    );

    let [violation] = violations.as_slice() else {
        panic!("one violation: {violations:#?}");
    };
    assert_eq!(
        violation.error,
        RouterError::Spec(SpecError::DuplicatePathTemplate {
            template: "/files/{name}".to_owned(),
            existing: "/files/{path}".to_owned(),
        })
    );
    assert_eq!(
        violation.to_string(),
        "error at #/paths/~1files~1{name}: path `/files/{name}` is the same path as \
         `/files/{path}`; templates that differ only in variable name are identical"
    );

    // The control: the same two variables behind different literals.
    assert!(
        Router::<()>::new()
            .mount(at(OpenApiMethod::Get, "/files/{path}", a_file))
            .mount(at(OpenApiMethod::Get, "/folders/{name}", a_named_file))
            .build(())
            .is_ok()
    );
}

/// Every entry point that assembles a description sees it, not only `build`.
///
/// A router that `validate` called clean and `build` refused would be a router
/// whose description could be published and never served. `validate` *reports*
/// where the others raise, which is the one difference between them.
#[test]
fn every_entry_point_reports_an_unroutable_path() {
    let router = || {
        Router::<()>::new().mount(EndpointBuilder::<(), _, _>::new(
            OpenApiMethod::Get,
            PathTemplate::parse("/files/{*path}").expect("a parsable path template"),
            a_file,
        ))
    };

    let reported = router().validate().expect("a validatable router");
    assert_eq!(
        sole_opaque_route(&reported).as_deref(),
        Some("/files/{*path}")
    );

    assert_eq!(
        opaque_route(router().openapi().map(|_| ())).as_deref(),
        Some("/files/{*path}")
    );
    assert_eq!(
        opaque_route(router().build(()).map(|_| ())).as_deref(),
        Some("/files/{*path}")
    );
}

/// Declares one route-attributed `GET` handler per `name => path`.
///
/// `tt` rather than `literal`: a `literal` fragment reaches the attribute
/// wrapped in an invisible group, which its grammar does not unwrap.
macro_rules! operations {
    ($($name:ident => $path:tt),+ $(,)?) => {
        $(
            #[kynos::get($path)]
            async fn $name() -> NoContent {
                NoContent
            }
        )+
    };
}

operations! {
    r00 => "/r00", r01 => "/r01", r02 => "/r02", r03 => "/r03",
    r04 => "/r04", r05 => "/r05", r06 => "/r06", r07 => "/r07",
    r08 => "/r08", r09 => "/r09", r10 => "/r10", r11 => "/r11",
    r12 => "/r12", r13 => "/r13", r14 => "/r14", r15 => "/r15",
    r16 => "/r16", r17 => "/r17", r18 => "/r18", r19 => "/r19",
    r20 => "/r20", r21 => "/r21", r22 => "/r22", r23 => "/r23",
    r24 => "/r24", r25 => "/r25", r26 => "/r26", r27 => "/r27",
    r28 => "/r28", r29 => "/r29", r30 => "/r30", r31 => "/r31",
    r32 => "/r32", r33 => "/r33", r34 => "/r34", r35 => "/r35",
    r36 => "/r36", r37 => "/r37", r38 => "/r38", r39 => "/r39",
}

/// The paths a router describes, sorted.
fn described(router: &Router<()>) -> Vec<String> {
    let document = router.openapi().expect("a describable router");
    let mut paths: Vec<String> = document.paths.items.keys().cloned().collect();
    paths.sort_unstable();
    paths
}

/// `/r00` to `/r{count - 1}`.
fn numbered(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("/r{index:02}")).collect()
}

/// One `routes!` takes past the widest tuple `IntoEndpoints` is implemented
/// for, and every operation reaches the description.
#[test]
fn routes_takes_more_than_sixteen_operations() {
    let seventeen = Router::<()>::new().mount(kynos::routes![
        r00, r01, r02, r03, r04, r05, r06, r07, r08, r09, r10, r11, r12, r13, r14, r15, r16,
    ]);
    assert_eq!(described(&seventeen), numbered(17));

    let forty = Router::<()>::new().mount(kynos::routes![
        r00, r01, r02, r03, r04, r05, r06, r07, r08, r09, r10, r11, r12, r13, r14, r15, r16, r17,
        r18, r19, r20, r21, r22, r23, r24, r25, r26, r27, r28, r29, r30, r31, r32, r33, r34, r35,
        r36, r37, r38, r39,
    ]);
    assert_eq!(described(&forty), numbered(40));
}

/// A member past the sixteenth keeps its own interceptor, so the nested
/// tuple's stacks combine as a flat one's do.
#[test]
fn a_member_past_the_sixteenth_keeps_its_interceptor() {
    // A probe covering an operation whatever its handler reads.
    use kynos::middleware::limits::concurrency::Concurrency;

    let router = Router::<()>::new().mount(kynos::routes![
        r00,
        r01,
        r02,
        r03,
        r04,
        r05,
        r06,
        r07,
        r08,
        r09,
        r10,
        r11,
        r12,
        r13,
        r14,
        r15,
        r16.intercept(Concurrency::new(std::num::NonZeroUsize::MIN)),
    ]);
    let document = router.openapi().expect("a describable router");
    let limited = document.paths.items["/r16"].get.as_ref().expect("a GET");
    let unlimited = document.paths.items["/r15"].get.as_ref().expect("a GET");

    assert!(limited.responses.responses.contains_key("503"));
    assert!(!unlimited.responses.responses.contains_key("503"));
}

// --- Operations a function hands out ---------------------------------------

use kynos::middleware::limits::{concurrency::Concurrency, timeout::Timeout};
use kynos::router::endpoint::set::Endpoints;

/// Three operations, two carrying an interceptor of their own, as a module
/// returns them. The return type is the witness that the list reads in the
/// order `routes!` names the members.
fn collected() -> Endpoints<(), kynos::stack![Concurrency, Timeout]> {
    Endpoints::from_routes(kynos::routes![
        r00,
        r01.intercept(Concurrency::new(std::num::NonZeroUsize::MIN)),
        r02.intercept(Timeout::new(std::time::Duration::from_secs(1))),
    ])
}

/// What `from_routes` collects is mounted as the `routes!` would have been:
/// every operation, each with its own interceptor and no other.
#[test]
fn operations_collected_from_routes_keep_their_own_interceptors() {
    let collected = collected();
    assert_eq!(collected.len(), 3);

    // The router's type carries the two, so the check runs where it is mounted.
    let router = Router::<()>::new().group(Group::new("/").mount(collected));
    let document = router.openapi().expect("a describable router");
    let mut paths: Vec<String> = document.paths.items.keys().cloned().collect();
    paths.sort_unstable();
    assert_eq!(paths, numbered(3));

    for (path, status) in [("/r00", None), ("/r01", Some("503")), ("/r02", Some("408"))] {
        let operation = document.paths.items[path].get.as_ref().expect("a GET");
        for declared in ["503", "408"] {
            assert_eq!(
                operation.responses.responses.contains_key(declared),
                status == Some(declared),
                "{path}: {declared}"
            );
        }
    }
}

/// An interceptor-free set carries the empty list, so it is named
/// `Endpoints<C>` and leaves a group's type as it was.
#[test]
fn operations_collected_without_interceptors_carry_none() {
    let collected: Endpoints<()> = Endpoints::from_routes(kynos::routes![r00, r01]);
    let group: Group<()> = Group::new("/").mount(collected);

    assert_eq!(described(&Router::<()>::new().group(group)), numbered(2));
}
