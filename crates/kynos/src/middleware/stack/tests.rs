use std::convert::Infallible;

use super::{
    Both, Cons, Declared, Flatten, InterceptorList, When, header_names_disjoint, statuses_disjoint,
    unscoped,
};
use crate::{
    __private::SharedRefusal,
    http::Request,
    middleware::{Continued, Interceptor, Next, catch_panic::Propagate},
    router::{
        error::Overlap,
        group::{Group, SafeMethods},
    },
};

/// An interceptor that collides with nothing, one distinct type per `N`.
struct Noop<const N: u8>;

impl<const N: u8> Interceptor<()> for Noop<N> {
    type Reads = ();
    type Adds = ();
    type Short = Infallible;

    async fn intercept(
        &self,
        request: Request,
        reads: (),
        context: &(),
        next: Next<'_, ()>,
    ) -> Result<Continued, Infallible> {
        let _ = (reads, context);
        Ok(next.run(request).await)
    }
}

/// Two types are one. Checked while this compiles, so it has no body.
fn same<A: Is<B>, B>() {}

trait Is<T> {}
impl<T> Is<T> for T {}

/// `stack!` is written outermost first and expands innermost first.
#[test]
fn a_stack_is_named_in_mount_order() {
    struct Outer;
    struct Middle;
    struct Inner;

    same::<crate::stack![], ()>();
    same::<crate::stack![Outer], Cons<Outer, ()>>();
    same::<crate::stack![Outer, Middle, Inner,], Cons<Inner, Cons<Middle, Cons<Outer, ()>>>>();
}

/// A tuple's stack is the one its elements' `intercept` calls build, laid on
/// top of what was already mounted.
#[test]
fn a_tuple_stacks_its_elements_in_order_onto_the_existing_stack() {
    type Mounted = Cons<Noop<9>, ()>;

    same::<<(Noop<0>,) as InterceptorList<(), ()>>::Stack, crate::stack![Noop<0>]>();
    same::<
        <(Noop<0>, Noop<1>) as InterceptorList<(), Mounted>>::Stack,
        crate::stack![Noop<9>, Noop<0>, Noop<1>],
    >();
    same::<<() as InterceptorList<(), Mounted>>::Stack, Mounted>();
}

/// `intercept_all` returns the group `intercept` per element would, at both
/// ends of the arity list.
#[test]
fn intercept_all_is_the_sequence_of_intercept_calls() {
    type Sixteen = crate::stack![
        Noop<0>,
        Noop<1>,
        Noop<2>,
        Noop<3>,
        Noop<4>,
        Noop<5>,
        Noop<6>,
        Noop<7>,
        Noop<8>,
        Noop<9>,
        Noop<10>,
        Noop<11>,
        Noop<12>,
        Noop<13>,
        Noop<14>,
        Noop<15>,
    ];

    let one: Group<(), Propagate, crate::stack![Noop<0>]> =
        Group::new("/a").intercept_all((Noop::<0>,));
    let chained: Group<(), Propagate, crate::stack![Noop<0>, Noop<1>]> =
        Group::new("/a").intercept(Noop::<0>).intercept(Noop::<1>);
    let all: Group<(), Propagate, crate::stack![Noop<0>, Noop<1>]> =
        Group::new("/a").intercept_all((Noop::<0>, Noop::<1>));
    let widest: Group<(), Propagate, Sixteen> = Group::new("/a").intercept_all((
        Noop::<0>, Noop::<1>, Noop::<2>, Noop::<3>, Noop::<4>, Noop::<5>, Noop::<6>, Noop::<7>,
        Noop::<8>, Noop::<9>, Noop::<10>, Noop::<11>, Noop::<12>, Noop::<13>, Noop::<14>,
        Noop::<15>,
    ));

    let _ = (one, chained, all, widest);
}

#[test]
fn a_shared_header_is_not_disjoint() {
    assert!(header_names_disjoint(&["x-a"], &["x-b", "x-c"]));
    assert!(!header_names_disjoint(&["x-a", "x-b"], &["X-B"]));
    assert!(header_names_disjoint(&[], &["x-a"]));
}

#[test]
fn a_shared_status_is_not_disjoint() {
    assert!(statuses_disjoint(&[413], &[503, 504]));
    assert!(!statuses_disjoint(&[429, 503], &[503]));

    // An interceptor that never short-circuits collides with nothing,
    // which is what lets any number of them compose.
    assert!(statuses_disjoint(&[], &[503]));
}

#[test]
fn the_checks_are_usable_in_const_context() {
    // The whole point: these run while the program is compiled, which is
    // what lets `Router::intercept` reject a collision there rather than
    // when the router is built.
    const {
        assert!(header_names_disjoint(&["x-a"], &["x-b"]));
        assert!(statuses_disjoint(&[413], &[504]));
        assert!(!header_names_disjoint(&["x-a"], &["X-A"]));
    }
}

/// What every mount site of an interceptor value forces while the program is
/// compiled: the value covers every method it is mounted over.
#[test]
fn an_interceptor_covering_every_method_is_mounted_as_a_value() {
    const { unscoped::<(), Noop<0>>() }
}

/// Run here rather than at compile time, where it would fail the build: one
/// that claims fewer methods is refused, or the collision check would compare
/// it with less than it runs beside.
#[test]
#[should_panic(expected = "an interceptor covers every operation it is mounted over")]
fn an_interceptor_claiming_fewer_methods_is_refused_as_a_value() {
    unscoped::<(), When<SafeMethods, Noop<0>>>();
}

/// An empty stack folds away rather than accumulating.
///
/// The property `Router::mount` rests on: `routes![a]` carries `()` and
/// `routes![b, c]` carries `Both<(), ()>`, so mounting operations that hold no
/// interceptor has to leave the router's type exactly as it was. Asserted by
/// type equality, which is checked while this compiles -- `flattens_to` has no
/// body because there is nothing to run.
#[test]
fn an_empty_stack_flattens_away() {
    fn flattens_to<A: Flatten<S, Out = B>, B, S>() {}

    struct Left;
    struct Right;

    flattens_to::<(), (), ()>();
    flattens_to::<Both<(), ()>, (), ()>();
    flattens_to::<Both<Both<(), ()>, ()>, (), ()>();

    // A carried stack survives, and lands in front of what was already there.
    flattens_to::<Cons<Left, ()>, Cons<Left, ()>, ()>();
    flattens_to::<Cons<Left, ()>, Cons<Left, Cons<Right, ()>>, Cons<Right, ()>>();

    // `Both` concatenates rather than nesting, so two mounted scopes become
    // one list for a later interceptor to be compared against.
    flattens_to::<Both<Cons<Left, ()>, Cons<Right, ()>>, Cons<Left, Cons<Right, ()>>, ()>();
}

/// What `declared` would read off an interceptor adding `adds` and answering
/// with `statuses`.
fn declared(adds: &'static [&'static str], statuses: &'static [u16]) -> Declared {
    Declared {
        name: "test",
        adds,
        statuses,
        shares: None,
    }
}

/// What `declared` would read off a rate limiter writing `fields` and
/// refusing under `problem_type`.
fn limiter(fields: &'static [&'static str], problem_type: Option<&'static str>) -> Declared {
    Declared {
        shares: Some(SharedRefusal::new(fields, &[429], problem_type)),
        ..declared(fields, &[429])
    }
}

/// Two limiters sharing a refusal claim nothing apart: the same fields, in
/// any case, and the same problem type, `about:blank` being none. Differing in
/// either, they overlap as any two interceptors would.
#[test]
fn two_limiters_overlap_only_where_their_refusals_differ() {
    const LEGACY: &[&str] = &["x-ratelimit-limit", "x-ratelimit-remaining"];
    const SHOUTED: &[&str] = &["X-RateLimit-Limit", "X-RateLimit-Remaining"];
    const STRUCTURED: &[&str] = &["ratelimit", "ratelimit-policy"];
    const THROTTLED: Option<&str> = Some("https://errors.example.com/throttled");

    for (left, right) in [
        (limiter(LEGACY, None), limiter(LEGACY, None)),
        (limiter(LEGACY, None), limiter(SHOUTED, None)),
        (limiter(LEGACY, None), limiter(LEGACY, Some("about:blank"))),
        (limiter(LEGACY, THROTTLED), limiter(LEGACY, THROTTLED)),
    ] {
        assert_eq!(left.overlap(&right), None, "{left:?} and {right:?}");
    }

    assert_eq!(
        limiter(LEGACY, THROTTLED).overlap(&limiter(LEGACY, None)),
        Some(Overlap::Header("x-ratelimit-limit".to_owned()))
    );
    assert_eq!(
        limiter(LEGACY, None).overlap(&limiter(LEGACY, THROTTLED)),
        Some(Overlap::Header("x-ratelimit-limit".to_owned()))
    );
    // As long as the other, so only the bytes tell them apart.
    assert_eq!(
        limiter(LEGACY, THROTTLED).overlap(&limiter(
            LEGACY,
            Some("https://errors.example.com/throttlex")
        )),
        Some(Overlap::Header("x-ratelimit-limit".to_owned()))
    );
    assert_eq!(
        limiter(LEGACY, None).overlap(&limiter(LEGACY, Some("about:blanc"))),
        Some(Overlap::Header("x-ratelimit-limit".to_owned()))
    );
    assert_eq!(
        limiter(LEGACY, None).overlap(&limiter(STRUCTURED, None)),
        Some(Overlap::Status(429))
    );
    assert_eq!(
        limiter(LEGACY, None).overlap(&limiter(&LEGACY[..1], None)),
        Some(Overlap::Header("x-ratelimit-limit".to_owned()))
    );
    // A limiter's refusal is shared with limiters alone.
    assert_eq!(
        limiter(LEGACY, None).overlap(&declared(LEGACY, &[])),
        Some(Overlap::Header("x-ratelimit-limit".to_owned()))
    );
}

/// An interceptor naming a limiter's shared refusal, which any interceptor can
/// copy, is exempt only where it claims exactly that refusal: each of its
/// fields, and its statuses. Claiming less or more, it overlaps as any other.
#[test]
fn a_copied_refusal_exempts_only_the_refusal_it_names() {
    const LEGACY: &[&str] = &["x-ratelimit-limit", "x-ratelimit-remaining"];
    let copy = |adds, statuses| Declared {
        shares: limiter(LEGACY, None).shares,
        ..declared(adds, statuses)
    };

    for other in [
        copy(&LEGACY[..1], &[429]),
        copy(
            &["x-ratelimit-limit", "x-ratelimit-remaining", "x-other"],
            &[429],
        ),
        copy(LEGACY, &[]),
        copy(LEGACY, &[429, 503]),
    ] {
        assert_eq!(
            limiter(LEGACY, None).overlap(&other),
            Some(Overlap::Header("x-ratelimit-limit".to_owned())),
            "{other:?}"
        );
    }
    assert_eq!(
        copy(&[], &[429]).overlap(&limiter(LEGACY, None)),
        Some(Overlap::Status(429))
    );
    assert_eq!(
        copy(&["x-other"], &[503]).overlap(&copy(&["x-other"], &[503])),
        Some(Overlap::Header("x-other".to_owned()))
    );
}

/// The run-time half of the rule `CompatibleWith` asserts: a shared response
/// header, compared without case as RFC 9110 names fields, or a shared status
/// is an overlap, and reading the same request header is not.
#[test]
fn two_declarations_overlap_on_a_header_or_a_status() {
    assert_eq!(
        declared(&["x-request-id"], &[]).overlap(&declared(&["X-Request-Id"], &[])),
        Some(Overlap::Header("x-request-id".to_owned()))
    );
    assert_eq!(
        declared(&[], &[408, 413]).overlap(&declared(&[], &[413])),
        Some(Overlap::Status(413))
    );
    // The header is reported first, as `CompatibleWith` asserts it first.
    assert_eq!(
        declared(&["etag"], &[412]).overlap(&declared(&["etag"], &[412])),
        Some(Overlap::Header("etag".to_owned()))
    );

    assert_eq!(
        declared(&["x-a"], &[413]).overlap(&declared(&["x-b"], &[408])),
        None
    );
}
