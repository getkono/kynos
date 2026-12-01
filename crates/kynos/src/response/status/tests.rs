/// A location arrives from four spellings, and the URI is the reason the type
/// exists.
///
/// `relative_uri` returns an `http::Uri`, and neither that type nor `String`
/// belongs to Kynos — so without a type of its own here, the sanctioned way to
/// name another operation could not be handed to the three constructors that
/// take a location.
mod a_location_takes_every_spelling {
    use crate::response::status::{Accepted, Created, Location, Redirect};

    #[test]
    fn the_four_spellings_agree() {
        let uri: crate::http::Uri = "/users/42".parse().expect("a valid reference");
        let literal = Location::from_static("/users/42");

        assert_eq!(literal, Location::from(uri));
        assert_eq!(
            literal,
            Location::try_from(String::from("/users/42")).expect("a field value")
        );
        assert_eq!(
            literal,
            "/users/42".parse::<Location>().expect("a field value")
        );
    }

    /// Every way back out is the reference as it was written, borrowed or
    /// owned.
    #[test]
    fn the_reference_is_read_back_as_written() {
        for location in [
            Location::from_static("/users/42?as=a%20b"),
            Location::try_from(String::from("/users/42?as=a%20b")).expect("a field value"),
        ] {
            assert_eq!(location.to_string(), "/users/42?as=a%20b");
            assert_eq!(location.into_inner(), "/users/42?as=a%20b");
        }
    }

    #[test]
    fn a_typed_uri_reaches_a_created_response() {
        let uri: crate::http::Uri = "/users/42".parse().expect("a valid reference");
        let created = Created::at(uri, ());

        assert_eq!(created.location.as_str(), "/users/42");
    }

    #[test]
    fn a_typed_uri_reaches_an_accepted_response() {
        let uri: crate::http::Uri = "/imports/7".parse().expect("a valid reference");
        let accepted = Accepted::at(uri, ());

        assert_eq!(accepted.location.as_str(), "/imports/7");
    }

    #[test]
    fn a_typed_uri_reaches_a_redirect() {
        let uri: crate::http::Uri = "/users".parse().expect("a valid reference");
        let redirect = Redirect::<303>::to(uri);

        assert_eq!(redirect.location.as_str(), "/users");
    }

    /// A `Location` field value is a URI reference, which includes relative
    /// forms that only mean something against the request URI. Rejecting one
    /// here would refuse a value the specification permits.
    #[test]
    fn a_relative_reference_is_not_refused() {
        assert_eq!(Location::from_static("../sibling").as_str(), "../sibling");
    }
}

/// A `Location` is a field value by construction (RFC 9110 §5.5).
///
/// `Created`, `Redirect` and `Accepted::at` declare the header `required`, so
/// a value that cannot be sent must never reach them: refused where it is
/// made, rather than dropped where it is sent.
mod a_location_is_a_field_value {
    use crate::{
        http::header,
        response::{
            IntoResponse,
            status::{Created, Location, Redirect},
        },
    };

    /// Each would forge or truncate the message, or be stripped on receipt:
    /// a control character, DEL, and whitespace at either end.
    const REFUSED: &[&str] = &["/a\nb", "/a\rb", "/a\0b", "/a\u{7f}b", " /a", "/a\t"];

    /// Field values that are not URI references are still sent as written;
    /// grammar beyond the field is the caller's.
    const SENT: &[&str] = &["", "/a b", "/a\tb", "/caf\u{e9}"];

    #[test]
    fn a_value_that_is_not_a_field_value_is_refused() {
        for &value in REFUSED {
            assert!(Location::try_from(value).is_err(), "{value:?}");
            assert!(Location::try_from(value.to_owned()).is_err(), "{value:?}");
            assert!(value.parse::<Location>().is_err(), "{value:?}");
        }
    }

    #[test]
    #[should_panic(expected = "a `Location` is a field value")]
    fn a_literal_that_is_not_a_field_value_panics() {
        let _ = Location::from_static("/a\nb");
    }

    /// `From<Uri>` cannot refuse, so every URI `http` parses must already be
    /// a field value, raw UTF-8 and the quotes and braces it tolerates
    /// included.
    #[test]
    fn every_uri_is_a_field_value() {
        let uri: crate::http::Uri = "/caf\u{e9}/\"{}\"?q=\u{e9}"
            .parse()
            .expect("a URI http tolerates");

        let location = Location::from(uri);

        assert_eq!(crate::response::status::validate(location.as_str()), Ok(()));
    }

    #[test]
    fn every_accepted_value_is_sent_as_written() {
        for &value in SENT {
            let location = Location::try_from(value).expect("a field value");

            let created = Created::at(location.clone(), ()).into_response();
            let redirect = Redirect::<303>::to(location).into_response();

            for response in [created, redirect] {
                assert_eq!(
                    response
                        .headers()
                        .get(header::LOCATION)
                        .map(crate::http::HeaderValue::as_bytes),
                    Some(value.as_bytes()),
                    "{value:?}"
                );
            }
        }
    }
}

/// Every status a wrapper fixes, produced and declared.
///
/// The two halves at once, because a wrapper's whole purpose is that they
/// cannot come apart: a `Created<T>` that sent 201 and declared 200 would
/// be a response no consumer could handle, and neither half alone would
/// notice.
mod a_wrapper_produces_and_declares_one_status {
    use crate::{
        extract::body::text::Text,
        http::{StatusCode, header},
        response::{
            IntoResponse, Responses,
            status::{Accepted, Created, Location, NoContent, Redirect},
        },
        schema::registry::Registry,
    };

    /// The statuses a type declares, as the keys a consumer would read.
    fn declared<T: Responses>() -> Vec<String> {
        let mut registry = Registry::new();
        T::responses(&mut registry)
            .responses
            .keys()
            .cloned()
            .collect()
    }

    /// The representations a type declares under one status.
    ///
    /// The keys alone say which statuses exist and nothing about what each
    /// carries, so a wrapper that lost the body's representation while
    /// re-keying it would satisfy every assertion above.
    fn representations<T: Responses>(status: u16) -> Vec<String> {
        let mut registry = Registry::new();
        T::responses(&mut registry)
            .get(status)
            .and_then(kynos_openapi::RefOr::as_item)
            .map(|response| response.content.keys().cloned().collect())
            .unwrap_or_default()
    }

    #[test]
    fn no_content_sends_204_and_no_body() {
        let response = NoContent.into_response();

        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert!(response.headers().is_empty(), "{:?}", response.headers());
        assert!(http_body::Body::is_end_stream(response.body()));
        assert_eq!(http_body::Body::size_hint(response.body()).exact(), Some(0));
        assert_eq!(declared::<NoContent>(), ["204"]);
    }

    #[test]
    fn created_sends_201_and_says_where() {
        let response = Created::at(Location::from_static("/users/42"), Text("body".to_owned()))
            .into_response();

        assert_eq!(response.status(), StatusCode::CREATED);
        assert_eq!(
            response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok()),
            Some("/users/42")
        );

        // The wrapped body's own 200 is gone: a `Created<T>` sends 201, and
        // leaving the 200 behind would declare a response the type cannot
        // produce.
        assert_eq!(declared::<Created<Text>>(), ["201"]);
        // Re-keyed with its representation, not merely re-keyed.
        assert_eq!(representations::<Created<Text>>(201), ["text/plain"]);
    }

    #[test]
    fn accepted_sends_202_and_keeps_the_body() {
        let response = Accepted::new(Text("body".to_owned())).into_response();

        assert_eq!(response.status(), StatusCode::ACCEPTED);
        // No `Location`: 202 says the work has not finished, so there is
        // nothing yet to point at.
        assert!(response.headers().get(header::LOCATION).is_none());
        assert_eq!(declared::<Accepted<Text>>(), ["202"]);
        assert_eq!(representations::<Accepted<Text>>(202), ["text/plain"]);
        // Nor declared: the type names no monitor, so a declared `Location`
        // would promise a header that is never sent.
        assert!(location_declared::<Accepted<Text>>(202).is_none());
    }

    #[test]
    fn accepted_at_sends_202_and_points_at_its_monitor() {
        let response =
            Accepted::at(Location::from_static("/jobs/7"), Text("body".to_owned())).into_response();

        assert_eq!(response.status(), StatusCode::ACCEPTED);
        assert_eq!(
            response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok()),
            Some("/jobs/7")
        );
        assert_eq!(declared::<Accepted<Text, Location>>(), ["202"]);
        assert_eq!(
            representations::<Accepted<Text, Location>>(202),
            ["text/plain"]
        );
        // Required, as `Created`'s is: the type admits no value without one.
        assert_eq!(
            location_declared::<Accepted<Text, Location>>(202)
                .and_then(|location| location.required),
            Some(true)
        );
    }

    /// The `Location` header a type declares under one status, if any.
    fn location_declared<T: Responses>(status: u16) -> Option<kynos_openapi::Header> {
        let mut registry = Registry::new();
        T::responses(&mut registry)
            .get(status)
            .and_then(kynos_openapi::RefOr::as_item)
            .and_then(|response| response.headers.get("Location"))
            .and_then(kynos_openapi::RefOr::as_item)
            .cloned()
    }

    /// A `$ref` 200 beside a 404, the 200 first.
    struct AReferenced200BeforeA404;

    impl Responses for AReferenced200BeforeA404 {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            let _ = registry;
            kynos_openapi::Responses::new()
                .with_pattern(
                    kynos_openapi::StatusPattern::Code(200),
                    kynos_openapi::Ref::new("#/components/responses/Found").into(),
                )
                .with(404, kynos_openapi::Response::new("no such thing"))
        }
    }

    /// A `$ref` 200 the wrapper cannot re-key stays where the body put it;
    /// only the wrapper's own status is appended.
    #[test]
    fn a_referenced_200_keeps_its_place() {
        assert_eq!(
            declared::<Created<AReferenced200BeforeA404>>(),
            ["200", "404", "201"]
        );
        assert_eq!(
            declared::<Accepted<AReferenced200BeforeA404>>(),
            ["200", "404", "202"]
        );
    }

    /// Every code the witness admits, over the whole set.
    ///
    /// A closed enumeration, so all five rather than a sample: the ones a
    /// sample would skip are 301 and 308, which differ from the other three
    /// in whether a client may rewrite the method — the one thing a caller
    /// picks a redirect code for. The description is asserted exactly for the
    /// same reason: it is where a consumer reads that difference.
    #[test]
    fn every_witnessed_redirect_code_is_the_one_it_sends() {
        fn case<const CODE: u16>(description: &str)
        where
            (): crate::response::status::ValidRedirectCode<CODE>,
        {
            let response =
                Redirect::<CODE>::to(Location::from_static("/elsewhere")).into_response();

            assert_eq!(response.status().as_u16(), CODE);
            assert_eq!(
                response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|value| value.to_str().ok()),
                Some("/elsewhere")
            );
            assert_eq!(declared::<Redirect<CODE>>(), [CODE.to_string()]);

            let mut registry = Registry::new();
            let responses = <Redirect<CODE> as Responses>::responses(&mut registry);
            assert_eq!(
                responses
                    .get(CODE)
                    .and_then(kynos_openapi::RefOr::as_item)
                    .and_then(|response| response.description.as_deref()),
                Some(description),
                "{CODE}"
            );
        }

        case::<301>("the resource has a new permanent URI, given by `Location`");
        case::<302>("the resource is temporarily at the URI given by `Location`");
        case::<303>(
            "the response to this request is at the URI given by `Location`, retrieved with GET",
        );
        case::<307>("the resource is temporarily at `Location`; the method is preserved on replay");
        case::<308>(
            "the resource has a new permanent URI in `Location`; the method survives replay",
        );
    }

    /// The witness, counted against the cases above.
    #[test]
    fn every_witnessed_redirect_code_has_a_case() {
        const SOURCE: &str = include_str!("../status.rs");
        /// The codes `case` is called with above.
        const WITNESSED: [&str; 5] = ["301", "302", "303", "307", "308"];
        // Spelled in two pieces, so this file's own text cannot match it.
        const NEEDLE: &str = concat!("impl ValidRedirect", "Code<");

        let declared: Vec<&str> = SOURCE
            .split(NEEDLE)
            .skip(1)
            .filter_map(|rest| rest.split_once('>').map(|(code, _)| code.trim()))
            .collect();

        assert_eq!(
            declared, WITNESSED,
            "`status.rs` witnesses one set of redirect codes and the cases another"
        );
    }

    /// A redirect declares `Location` as a header a client must be able to
    /// read, because a redirect without one names nowhere to go.
    #[test]
    fn a_redirect_declares_the_location_it_sends() {
        let mut registry = Registry::new();
        let responses = <Redirect<303> as Responses>::responses(&mut registry);

        assert!(
            responses.responses["303"]
                .as_item()
                .expect("an inline response")
                .headers
                .contains_key("Location")
        );
    }
}

/// What a wrapper declares for a body that never described a 200.
///
/// `Created<T>` and `Accepted<T>` overwrite the status on whatever
/// `T::into_response` produced unless it is a 4xx or 5xx, so `T`'s
/// representation reaches the wire under the wrapper's status whichever other
/// key `T` filed it under. Declaring nothing
/// there is a description of an empty response over a body -- exactly what
/// `assert_conformance` reports as "the description declares no content, but a
/// 35-byte body was sent".
///
/// What the wrapper may carry across is bounded by the count: exactly one
/// response outside 4xx and 5xx, because that one is the whole of what the
/// body sends under the wrapper's status and anything more is several
/// exchanges arriving under a single key.
///
/// The bodies here are hand-written rather than derived, because `Responses`
/// is the whole of what the wrapper reads and a derive would put the macro
/// crate between the assertion and the rule. The arrangement they stand in for
/// exists in the tree already: `tests/derives.rs`'s `CreateReply` declares a
/// 201 carrying a `User` and a 409 carrying nothing, so `Accepted<CreateReply>`
/// is an `Accepted` over a body that never described a 200 -- and, its 409
/// going out under its own status, one whose 201 is the representation the
/// wrapper takes.
mod a_wrapper_declares_the_body_it_forwards {
    use crate::{
        http::{Response, StatusCode, body::Body, header},
        response::{
            IntoResponse, Responses,
            status::{Accepted, Created, Location},
        },
        schema::registry::Registry,
    };

    /// The representations a type declares under one status.
    fn representations<T: Responses>(status: u16) -> Vec<String> {
        let mut registry = Registry::new();
        T::responses(&mut registry)
            .get(status)
            .and_then(kynos_openapi::RefOr::as_item)
            .map(|response| response.content.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn json(description: &str, registry: &mut Registry) -> kynos_openapi::Response {
        kynos_openapi::Response::with_content(
            description,
            "application/json",
            kynos_openapi::MediaType::new(registry.resolve::<String>()),
        )
    }

    /// One response, filed under a status of the body's own choosing.
    ///
    /// The shape `#[derive(Reply)]` produces for a single variant naming its
    /// own status. One response is the whole of what the body sends, so the
    /// wrapper re-describing it promises nothing a value of the body withholds.
    struct OneRepresentation;

    impl Responses for OneRepresentation {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new().with(201, json("the resource as stored", registry))
        }
    }

    /// A representation beside a status carrying none.
    ///
    /// The shape `#[derive(Reply)]` produces for `{204: none, 206: content}`.
    /// Both variants reach the wire under the wrapper's status, so the two
    /// entries are two different exchanges under one key -- and only one of
    /// them carries a representation.
    struct ARepresentationAndABodilessStatus;

    impl Responses for ARepresentationAndABodilessStatus {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new()
                .with(204, kynos_openapi::Response::new("it was replaced"))
                .with(206, json("a range of it", registry))
        }
    }

    /// The bodiless half of the type above, which is the half a wrapper's
    /// declaration has to survive: `Created<T>` overwrites the 204 with 201 and
    /// forwards this body unchanged, so the exchange is a 201 carrying neither
    /// octets nor a `Content-Type`.
    impl IntoResponse for ARepresentationAndABodilessStatus {
        fn into_response(self) -> Response {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::NO_CONTENT;
            response
        }
    }

    /// Two representations, so which one a wrapper would take is a guess.
    ///
    /// The shape a `Reply` enum with two content-bearing variants produces. No
    /// composition Kynos ships reaches it: `Ranged<T>`, `RangedParts<T>` and
    /// `Delivery<M>` all declare a 200, so a wrapper over one of them re-keys
    /// that 200 instead of ever asking what else the body declared.
    struct TwoRepresentations;

    impl Responses for TwoRepresentations {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new()
                .with(203, json("it, as a proxy transformed it", registry))
                .with(206, json("a range of it", registry))
        }
    }

    /// One representation, under an error status.
    ///
    /// A body answering 4xx or 5xx keeps its own status under the wrapper, so
    /// nothing this body declares is ever sent as the wrapper's status.
    struct OnlyAnError;

    impl Responses for OnlyAnError {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new().with(409, json("what is already there", registry))
        }
    }

    /// A representation beside an error, which goes out under its own status.
    ///
    /// The shape `#[derive(Reply)]` produces for `{206: content, 416: content}`:
    /// only the 206 reaches the wrapper's status, so it is the one response
    /// the wrapper's status sends.
    struct ARepresentationBesideAnError;

    impl Responses for ARepresentationBesideAnError {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new()
                .with(206, json("a range of it", registry))
                .with(416, json("the range is unsatisfiable", registry))
        }
    }

    /// One response, carrying nothing.
    ///
    /// The shape a `Reply` enum with a single bodiless variant produces, and
    /// the body a wrapper must not invent a representation for.
    struct NoRepresentationAtAll;

    impl Responses for NoRepresentationAtAll {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            let _ = registry;
            kynos_openapi::Responses::new().with(204, kynos_openapi::Response::new("it was done"))
        }
    }

    /// No response at all, which is what a body declaring nothing hands over.
    struct NothingDeclared;

    impl Responses for NothingDeclared {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            let _ = registry;
            kynos_openapi::Responses::new()
        }
    }

    /// The one response, filed under `default` rather than under a status.
    struct SoleRepresentationUnderDefault;

    impl Responses for SoleRepresentationUnderDefault {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new().with_default(json("whatever it answers with", registry))
        }
    }

    /// One response, and it is a `$ref` whose content this module cannot read.
    struct OnlyAReference;

    impl Responses for OnlyAReference {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            let _ = registry;
            kynos_openapi::Responses::new().with_pattern(
                kynos_openapi::StatusPattern::Code(203),
                kynos_openapi::Ref::new("#/components/responses/Transformed").into(),
            )
        }
    }

    #[test]
    fn created_takes_the_one_representation_the_body_declares() {
        assert_eq!(
            representations::<Created<OneRepresentation>>(201),
            ["application/json"]
        );
    }

    #[test]
    fn accepted_takes_the_one_representation_the_body_declares() {
        assert_eq!(
            representations::<Accepted<OneRepresentation>>(202),
            ["application/json"]
        );
    }

    /// The other half of the rule, which is what keeps it from guessing.
    ///
    /// Two content-bearing statuses and no 200: any choice between them would
    /// be the wrapper inventing a representation the body never promised for
    /// that status, so it declares none and the description stays honest about
    /// knowing nothing.
    #[test]
    fn a_body_declaring_two_representations_leaves_the_wrapper_empty() {
        assert_eq!(
            representations::<Created<TwoRepresentations>>(201),
            [] as [String; 0]
        );
    }

    /// A 4xx or 5xx goes out under its own status, so a representation
    /// declared there is not one the wrapper's status ever sends.
    #[test]
    fn a_sole_error_is_not_carried_onto_the_wrappers_status() {
        assert_eq!(
            representations::<Created<OnlyAnError>>(201),
            [] as [String; 0]
        );
        assert_eq!(
            representations::<Accepted<OnlyAnError>>(202),
            [] as [String; 0]
        );
    }

    /// For the same reason an error is not a second response the wrapper's
    /// status sends, so it leaves the one representation that is to be taken.
    #[test]
    fn an_error_beside_a_representation_does_not_hide_it() {
        assert_eq!(
            representations::<Created<ARepresentationBesideAnError>>(201),
            ["application/json"]
        );
    }

    /// A body with nothing to carry across leaves the wrapper declaring
    /// nothing, which is what the wrapper then sends.
    ///
    /// Two ways to have nothing: one response carrying no content, and no
    /// response at all. Both are the honest empty declaration rather than the
    /// disagreement above, and neither is reached by any composition in the
    /// tree -- so this is what says the fallback stays out of their way.
    #[test]
    fn a_body_with_no_representation_leaves_the_wrapper_empty() {
        assert_eq!(
            representations::<Created<NoRepresentationAtAll>>(201),
            [] as [String; 0]
        );
        assert_eq!(
            representations::<Created<NothingDeclared>>(201),
            [] as [String; 0]
        );
    }

    /// A `default` is the body's response for every status it did not name, so
    /// it is as much a thing the body puts on the wire as a keyed one -- and
    /// when it is the only one, it is what the wrapper's status sends.
    #[test]
    fn a_sole_default_is_the_representation_the_wrapper_takes() {
        assert_eq!(
            representations::<Created<SoleRepresentationUnderDefault>>(201),
            ["application/json"]
        );
    }

    /// A `$ref` names a response the document holds elsewhere, so whether it
    /// carries content is not a question this module can answer -- and a
    /// representation the wrapper cannot read is one it cannot promise.
    #[test]
    fn a_sole_reference_leaves_the_wrapper_empty() {
        assert_eq!(
            representations::<Created<OnlyAReference>>(201),
            [] as [String; 0]
        );
    }

    /// A representation is the wrapper's to declare only where every value it
    /// wraps sends one.
    ///
    /// `{204: none, 409: content}` holds one content-bearing response and no
    /// 200, so counting content-bearing responses alone finds "nothing to
    /// choose between" and carries `application/json` onto the 201. The value
    /// below is the other variant: it reaches the wire as a 201 with no
    /// `Content-Type` and no octets, under a description promising a JSON
    /// document. `assert_conformance` reports that pair as "no `Content-Type`
    /// was sent, but the description declares application/json" -- the
    /// disagreement in the direction the wrapper is meant to close, not open.
    #[test]
    fn a_bodiless_status_beside_a_representation_leaves_the_wrapper_empty() {
        let sent = Created::at(
            Location::from_static("/things/1"),
            ARepresentationAndABodilessStatus,
        )
        .into_response();

        assert_eq!(sent.status(), StatusCode::CREATED);
        assert!(
            sent.headers().get(header::CONTENT_TYPE).is_none(),
            "the bodiless variant reaches 201 carrying no representation"
        );
        assert!(
            representations::<Created<ARepresentationAndABodilessStatus>>(201).is_empty(),
            "the wrapper declares a representation the bodiless variant never sends"
        );
    }
}

/// A body that already declares the status its wrapper fixes.
///
/// The wrapper knows the status and what the status *means*; the body knows
/// what it sends. Where the two meet on one key the body's half is the one
/// that cannot be reconstructed, so it is the one that survives -- and the
/// wrapper adds only what it contributes itself.
///
/// The shape is `#[derive(Reply)]`'s: a variant naming 201 beside a variant
/// naming 409, which is what an operation that either creates or conflicts
/// writes. `crates/kynos/tests/derives.rs` already declares it.
mod a_wrapper_keeps_what_the_body_declared_for_its_own_status {
    use crate::{
        http::{Response, StatusCode, body::Body, header},
        response::{
            IntoResponse, Responses,
            status::{Accepted, Created, Location},
        },
        schema::registry::Registry,
    };

    fn declared<T: Responses>(status: u16) -> kynos_openapi::Response {
        let mut registry = Registry::new();
        T::responses(&mut registry)
            .get(status)
            .and_then(kynos_openapi::RefOr::as_item)
            .cloned()
            .unwrap_or_else(|| panic!("a response is declared for {status}"))
    }

    fn json(description: &str, registry: &mut Registry) -> kynos_openapi::Response {
        kynos_openapi::Response::with_content(
            description,
            "application/json",
            kynos_openapi::MediaType::new(registry.resolve::<String>()),
        )
    }

    /// `{201: content, 409: content}` -- the wrapper's own status, beside one
    /// the wrapper never touches.
    struct CreateReply;

    impl Responses for CreateReply {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new()
                .with(201, json("the user as created", registry))
                .with(409, json("that email is already registered", registry))
        }
    }

    /// A value of `CreateReply` is its 409, as the derive's `Conflict`
    /// variant sends it.
    impl IntoResponse for CreateReply {
        fn into_response(self) -> Response {
            let mut response = Response::new(Body::from("that email is already registered"));
            *response.status_mut() = StatusCode::CONFLICT;
            response
        }
    }

    /// The same shape one status along, for `Accepted<T>`.
    struct AcceptReply;

    impl Responses for AcceptReply {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new()
                .with(202, json("the job as queued", registry))
                .with(409, json("a job is already running", registry))
        }
    }

    /// One response, under a wildcard rather than a status.
    ///
    /// `4XX` is a range, so it is a claim about no single status -- and a
    /// wrapper that took it would declare an error representation as what its
    /// 201 sends.
    struct SoleWildcard;

    impl Responses for SoleWildcard {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new().with_pattern(
                kynos_openapi::StatusPattern::ClientError,
                kynos_openapi::RefOr::Item(json("something the client did", registry)),
            )
        }
    }

    /// One response carrying a required header beside its representation.
    struct SoleResponseWithAHeader;

    impl Responses for SoleResponseWithAHeader {
        fn responses(registry: &mut Registry) -> kynos_openapi::Responses {
            kynos_openapi::Responses::new().with(
                203,
                json("it, as a proxy transformed it", registry).with_header(
                    "X-Trace",
                    kynos_openapi::Header::new(kynos_openapi::Schema::of_type(
                        kynos_openapi::model::schema::types::SchemaType::String,
                    ))
                    .required(true),
                ),
            )
        }
    }

    #[test]
    fn the_representation_the_body_declared_survives() {
        let created = declared::<Created<CreateReply>>(201);

        assert_eq!(
            created.content.keys().collect::<Vec<_>>(),
            ["application/json"],
            "the body's 201 carried a representation and the wrapper replaced it"
        );
    }

    /// The description too, and this is the half a re-key would silently drop:
    /// "the user as created" is the sentence an author wrote for this exact
    /// status, and "the resource was created" is the generic one.
    #[test]
    fn the_description_the_body_declared_survives() {
        assert_eq!(
            declared::<Created<CreateReply>>(201).description.as_deref(),
            Some("the user as created")
        );
    }

    /// What the wrapper does contribute still arrives: `Location` is the
    /// wrapper's own statement and no body declares it.
    #[test]
    fn the_wrappers_own_header_is_added_to_the_kept_entry() {
        assert!(
            declared::<Created<CreateReply>>(201)
                .headers
                .contains_key("Location")
        );
    }

    /// A status the wrapper does not fix was never its to touch.
    #[test]
    fn the_bodys_other_status_is_left_alone() {
        let conflict = declared::<Created<CreateReply>>(409);

        assert_eq!(
            conflict.content.keys().collect::<Vec<_>>(),
            ["application/json"]
        );
        assert_eq!(
            conflict.description.as_deref(),
            Some("that email is already registered")
        );
    }

    /// And on the wire: a body answering 4xx keeps its status, and with
    /// nothing created there is no `Location` to send.
    #[test]
    fn the_bodys_conflict_is_sent_as_a_conflict() {
        let sent = Created::at(Location::from_static("/users/1"), CreateReply).into_response();

        assert_eq!(sent.status(), StatusCode::CONFLICT);
        assert!(sent.headers().get(header::LOCATION).is_none());
    }

    #[test]
    fn accepted_keeps_what_the_body_declared_for_202() {
        let accepted = declared::<Accepted<AcceptReply>>(202);

        assert_eq!(
            accepted.content.keys().collect::<Vec<_>>(),
            ["application/json"]
        );
        assert_eq!(accepted.description.as_deref(), Some("the job as queued"));
    }

    /// A wildcard is a range rather than a claim about one status, so there is
    /// nothing in it the wrapper's single status may borrow.
    #[test]
    fn a_sole_wildcard_is_not_a_representation_the_wrapper_takes() {
        assert!(declared::<Created<SoleWildcard>>(201).content.is_empty());
    }

    /// The re-key arm carries content, headers and links by reusing the whole
    /// response; the carry-over arm reached for the content alone, so a header
    /// the body declares required went undeclared while the body still sent it.
    #[test]
    fn a_carried_over_response_brings_its_headers() {
        assert!(
            declared::<Created<SoleResponseWithAHeader>>(201)
                .headers
                .contains_key("X-Trace")
        );
    }
}

/// A body that failed to render answers with its own error status.
///
/// RFC 9457 §3.1.2 requires a problem's `status` member to match the status
/// actually sent, and a 201 over a failed body would also claim a resource
/// RFC 9110 §15.3.2 says was created when nothing was.
#[cfg(feature = "json")]
mod a_failed_body_keeps_its_status {
    use crate::{
        extract::body::json::Json,
        http::{Response, StatusCode, header},
        response::{
            IntoResponse,
            status::{Accepted, Created, Location},
        },
    };

    /// A value serde cannot write, so `Json` answers with a 500 problem.
    struct Unserializable;

    impl serde::Serialize for Unserializable {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("this value cannot be written"))
        }
    }

    fn assert_problem(response: &Response) {
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/problem+json")
        );
    }

    #[test]
    fn created_sends_the_failure_and_no_location() {
        let response =
            Created::at(Location::from_static("/x"), Json(Unserializable)).into_response();

        assert_problem(&response);
        // Nothing was created, so there is nothing to point at.
        assert!(response.headers().get(header::LOCATION).is_none());
    }

    #[test]
    fn accepted_sends_the_failure() {
        assert_problem(&Accepted::new(Json(Unserializable)).into_response());
    }

    #[test]
    fn accepted_at_sends_the_failure_and_no_location() {
        let response =
            Accepted::at(Location::from_static("/jobs/7"), Json(Unserializable)).into_response();

        assert_problem(&response);
        // Nothing was accepted, so there is no monitor to point at.
        assert!(response.headers().get(header::LOCATION).is_none());
    }
}
