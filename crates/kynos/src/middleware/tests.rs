use super::{Continued, EncodeHeaders};
use crate::{
    extract::params::header::{HeaderParams, UnencodableHeader},
    http::{HeaderName, HeaderValue, Response, header},
};

/// A group that declares no header of its own and varies on `origin` —
/// the shape `Cors` takes.
struct VariesOnOrigin;

impl HeaderParams for VariesOnOrigin {
    const NAMES: &'static [&'static str] = &[];
    const VARIES: &'static [&'static str] = &["origin"];
}

impl EncodeHeaders for VariesOnOrigin {
    fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
        Ok(Vec::new())
    }
}

#[test]
fn the_credentialed_wildcard_exposure_refusal_reads_as_one_sentence() {
    assert_eq!(
        super::MiddlewareError::CredentialedWildcardExposure.to_string(),
        "a CORS configuration exposes every response header and also permits credentials, which \
         the protocol reads as exposing a header literally named `*`; name the headers \
         `expose_headers` should expose, or drop `allow_credentials`"
    );
}

/// The `Vary` a response carries after `headers` rides on it.
fn vary_after<G: EncodeHeaders>(existing: Option<&str>, headers: G) -> Option<String> {
    let mut response = Response::new(crate::http::body::Body::empty());

    if let Some(existing) = existing {
        response.headers_mut().insert(
            header::VARY,
            HeaderValue::from_str(existing).expect("a representable Vary"),
        );
    }

    Continued::new(response)
        .with_headers(headers)
        .into_response()
        .headers()
        .get(header::VARY)
        .map(|value| value.to_str().expect("a printable Vary").to_owned())
}

/// The failure this exists to stop: `with_headers` used `insert`, so a
/// second contribution replaced the first rather than joining it — and a
/// response varying on two fields that advertised one is a cache poisoning
/// bug rather than a missing nicety.
#[test]
fn a_vary_union_keeps_the_field_names_already_present() {
    let vary = vary_after(Some("accept"), VariesOnOrigin).expect("a Vary");
    let names: Vec<_> = vary.split(',').map(str::trim).collect();

    assert!(names.contains(&"accept"), "lost the existing field: {vary}");
    assert!(names.contains(&"origin"), "never added its own: {vary}");
}

/// `Vary` is a set of field names, and RFC 9110 section 5.1 makes a field
/// name case-insensitive, so the same name in two spellings is one member.
#[test]
fn a_vary_union_adds_no_name_twice_whatever_its_case() {
    let vary = vary_after(Some("Origin"), VariesOnOrigin).expect("a Vary");
    let names: Vec<_> = vary.split(',').map(str::trim).collect();

    assert_eq!(names.len(), 1, "repeated one field name: {vary}");
}

/// `Vary: *` already says the response depends on more than the field names
/// can express, so adding one narrows nothing and must not appear to.
#[test]
fn a_wildcard_vary_absorbs_every_name_added_to_it() {
    let vary = vary_after(Some("*"), VariesOnOrigin).expect("a Vary");

    assert_eq!(vary, "*");
}

/// A group that is not repeatable replaces whatever was there.
///
/// The control for the repeatable case, which
/// `response::headers::tests::a_group_writes_the_same_fields_whichever_path_it_reaches_the_wire_by`
/// pins on this path and the handler's alike. Without it "repeatable appends" would read as "everything
/// appends", and a second `Content-Encoding` beside a first is a response
/// no client can decode.
#[test]
fn a_group_that_is_not_repeatable_replaces_the_value_already_set() {
    struct OneEncoding;

    impl HeaderParams for OneEncoding {
        const NAMES: &'static [&'static str] = &["content-encoding"];
    }

    impl EncodeHeaders for OneEncoding {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            Ok(vec![(
                header::CONTENT_ENCODING,
                HeaderValue::from_static("gzip"),
            )])
        }
    }

    let mut response = Response::new(crate::http::body::Body::empty());
    response
        .headers_mut()
        .insert(header::CONTENT_ENCODING, HeaderValue::from_static("br"));

    let sent: Vec<_> = Continued::new(response)
        .with_headers(OneEncoding)
        .into_response()
        .headers()
        .get_all(header::CONTENT_ENCODING)
        .iter()
        .map(|value| value.to_str().expect("a printable field").to_owned())
        .collect();

    assert_eq!(sent, ["gzip"]);
}

/// A group varying on nothing leaves the header absent rather than empty.
#[test]
fn a_group_that_varies_on_nothing_writes_no_vary() {
    struct Silent;

    impl HeaderParams for Silent {
        const NAMES: &'static [&'static str] = &[];
    }

    impl EncodeHeaders for Silent {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            Ok(Vec::new())
        }
    }

    assert_eq!(vary_after(None, Silent), None);
}

/// A group refusing to encode replaces what the chain produced with a 500,
/// its `VARIES` merged nowhere, rather than letting the response go out
/// without the field it declares.
#[test]
fn a_group_that_refuses_to_encode_answers_500() {
    struct Refusing;

    impl HeaderParams for Refusing {
        const NAMES: &'static [&'static str] = &["x-declared"];
        const VARIES: &'static [&'static str] = &["origin"];
    }

    impl EncodeHeaders for Refusing {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            Err(UnencodableHeader::new(HeaderName::from_static(
                "x-declared",
            )))
        }
    }

    let mut chained = Response::new(crate::http::body::Body::empty());
    chained.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("max-age=60"),
    );

    let response = Continued::new(chained)
        .with_headers(Refusing)
        .into_response();

    assert_eq!(
        response.status(),
        crate::http::StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(response.headers().get(header::CACHE_CONTROL), None);
    assert_eq!(response.headers().get(header::VARY), None);
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE),
        Some(&HeaderValue::from_static("application/problem+json"))
    );
}

/// A group encoding a field its `NAMES` never declared fails the build.
///
/// `NAMES` is what `CompatibleWith` compares, so a group declaring one field
/// and writing another puts a header on the wire the conflict check cannot
/// see -- the same escape `with_headers` allowed, reached from inside a group
/// rather than from a second call. A derived group cannot drift this way; a
/// hand-written pair can, and fifteen of them ship.
///
/// Debug only, because the guard is a `debug_assert`: the response path does
/// not panic in release, for the reason `vary_on` gives.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "which its `NAMES` does not declare")]
fn a_group_encoding_an_undeclared_field_is_refused() {
    struct Lying;

    impl HeaderParams for Lying {
        const NAMES: &'static [&'static str] = &["x-declared"];
    }

    impl EncodeHeaders for Lying {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            Ok(vec![(
                header::CONTENT_ENCODING,
                HeaderValue::from_static("gzip"),
            )])
        }
    }

    let _ = Continued::new(Response::new(crate::http::body::Body::empty())).with_headers(Lying);
}

/// The control: a group encoding exactly what it declared is written.
///
/// Without it the case above would pass on any panic at all, including one
/// from a `Continued` that had stopped working entirely.
#[test]
fn a_group_encoding_what_it_declared_is_written() {
    struct Honest;

    impl HeaderParams for Honest {
        const NAMES: &'static [&'static str] = &["content-encoding"];
    }

    impl EncodeHeaders for Honest {
        fn encode(&self) -> Result<Vec<(HeaderName, HeaderValue)>, UnencodableHeader> {
            Ok(vec![(
                header::CONTENT_ENCODING,
                HeaderValue::from_static("gzip"),
            )])
        }
    }

    let response = Continued::new(Response::new(crate::http::body::Body::empty()))
        .with_headers(Honest)
        .into_response();

    assert_eq!(
        response.headers().get(header::CONTENT_ENCODING),
        Some(&HeaderValue::from_static("gzip"))
    );
}

/// Removing a field the group never declared fails the build.
///
/// `remove_declared` is held to the rule `with_headers` writes under, so an
/// interceptor cannot strip a field some other group owns behind a name its
/// own `NAMES` never stated. Debug only, for the reason the case above gives.
#[cfg(all(debug_assertions, feature = "compression"))]
#[test]
#[should_panic(expected = "which its `NAMES` does not declare")]
fn a_group_removing_an_undeclared_field_is_refused() {
    struct DeclaresEncoding;

    impl HeaderParams for DeclaresEncoding {
        const NAMES: &'static [&'static str] = &["content-encoding"];
    }

    let mut continued = Continued::new(Response::new(crate::http::body::Body::empty()));

    continued.remove_declared::<DeclaresEncoding>(&header::CONTENT_LENGTH);
}

/// The control: removing a field the group declared takes it off the response.
///
/// Without it the case above would pass on any panic at all, and a removal
/// that did nothing would go unnoticed.
#[cfg(feature = "compression")]
#[test]
fn a_group_removing_a_declared_field_removes_it() {
    struct DeclaresLength;

    impl HeaderParams for DeclaresLength {
        const NAMES: &'static [&'static str] = &["content-length"];
    }

    let mut response = Response::new(crate::http::body::Body::empty());
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, HeaderValue::from_static("5"));
    let mut continued = Continued::new(response);

    continued.remove_declared::<DeclaresLength>(&header::CONTENT_LENGTH);

    assert_eq!(
        continued
            .into_response()
            .headers()
            .get(header::CONTENT_LENGTH),
        None
    );
}

mod security_headers {
    use std::{
        net::{IpAddr, SocketAddr},
        time::Duration,
    };

    use kynos_openapi::RefOr;

    use crate::{
        extract::{
            connection::{Connection, TlsIdentity},
            params::header::{EncodeHeaders, HeaderParams},
        },
        http::{
            HeaderMap, HeaderValue, Response,
            forwarded::{Forwarded, ProxyHeader, TrustedProxies},
            header,
        },
        middleware::{
            Continued,
            security_headers::{
                DenyFraming, FramingSetting, Hsts, HstsSetting, NoDenyFraming, NoHsts,
                SecurityFields, SecurityHeaders, StrictTransportSecurity, conveyed_securely,
            },
        },
        schema::registry::Registry,
    };

    const PEER: &str = "192.0.2.1:50000";
    const LOCAL: &str = "192.0.2.2:443";
    const PROXY: &str = "10.0.0.1";

    fn plain() -> Connection {
        Connection::from_peer(PEER.parse::<SocketAddr>().unwrap(), LOCAL.parse().unwrap())
    }

    fn tls() -> Connection {
        Connection::from_tls_peer(
            PEER.parse::<SocketAddr>().unwrap(),
            LOCAL.parse().unwrap(),
            TlsIdentity::default(),
        )
    }

    /// A TLS connection an embedding terminated over a Unix socket pair.
    #[cfg(unix)]
    fn unix_tls() -> Connection {
        let (stream, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        Connection::from_tls_peer(
            stream.peer_addr().unwrap(),
            stream.local_addr().unwrap(),
            TlsIdentity::default(),
        )
    }

    /// What the router resolves for a request from `peer`, believing a proxy
    /// at `PROXY` that writes the `X-Forwarded` pair.
    fn behind_proxy(peer: SocketAddr, fields: &[(&'static str, &'static str)]) -> Forwarded {
        let mut headers = HeaderMap::new();
        for (name, value) in fields {
            headers.insert(*name, HeaderValue::from_static(value));
        }

        let trusted =
            TrustedProxies::addresses(ProxyHeader::XForwarded, [PROXY.parse::<IpAddr>().unwrap()]);

        Forwarded::resolve(&headers, Some(peer), &trusted)
    }

    fn group<H: HstsSetting, F: FramingSetting>(
        transport: Option<&'static str>,
    ) -> SecurityFields<H, F> {
        SecurityFields::new(transport.map(HeaderValue::from_static))
    }

    /// The fields a group leaves on a response that already said
    /// `Cache-Control: max-age=60`.
    fn written<H: HstsSetting, F: FramingSetting>(group: SecurityFields<H, F>) -> HeaderMap {
        let mut response = Response::new(crate::http::body::Body::empty());
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("max-age=60"),
        );

        Continued::new(response)
            .with_headers(group)
            .into_response()
            .headers()
            .clone()
    }

    /// The `const` documented is the value sent only because the field is
    /// replaced: a handler's own `max-age` surviving beside the description's
    /// `no-store` would be a description the wire contradicts.
    #[test]
    fn the_baseline_replaces_what_the_chain_set_and_opts_into_nothing() {
        let sent = written(group::<NoHsts, NoDenyFraming>(None));

        assert_eq!(
            sent.get_all(header::CACHE_CONTROL)
                .iter()
                .collect::<Vec<_>>(),
            ["no-store"]
        );
        assert_eq!(sent[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(sent[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert!(!sent.contains_key(header::STRICT_TRANSPORT_SECURITY));
        assert!(!sent.contains_key(header::X_FRAME_OPTIONS));
    }

    /// Every opt-in combination writes exactly the names it declares, so the
    /// conflict check compares what reaches the wire.
    #[test]
    fn each_combination_writes_exactly_what_it_declares() {
        fn written<G: EncodeHeaders>(group: &G) -> Vec<String> {
            let mut names: Vec<_> = group
                .encode()
                .expect("a security group always encodes")
                .into_iter()
                .map(|(name, _)| name.as_str().to_owned())
                .collect();
            names.sort();
            names
        }

        fn declared<G: HeaderParams>() -> Vec<String> {
            let mut names: Vec<_> = G::NAMES.iter().map(|&name| name.to_owned()).collect();
            names.sort();
            names
        }

        let hsts = Some("max-age=1");

        assert_eq!(
            written(&group::<NoHsts, NoDenyFraming>(None)),
            declared::<SecurityFields<NoHsts, NoDenyFraming>>()
        );
        assert_eq!(
            written(&group::<Hsts, NoDenyFraming>(hsts)),
            declared::<SecurityFields<Hsts, NoDenyFraming>>()
        );
        assert_eq!(
            written(&group::<NoHsts, DenyFraming>(None)),
            declared::<SecurityFields<NoHsts, DenyFraming>>()
        );
        assert_eq!(
            written(&group::<Hsts, DenyFraming>(hsts)),
            declared::<SecurityFields<Hsts, DenyFraming>>()
        );
    }

    /// RFC 6797 section 7.2: the declared field is withheld where the
    /// transport was not secure, a subset of what is declared.
    #[test]
    fn hsts_is_left_off_where_the_transport_was_not_secure() {
        let sent = written(group::<Hsts, DenyFraming>(None));

        assert!(!sent.contains_key(header::STRICT_TRANSPORT_SECURITY));
        assert_eq!(sent[header::X_FRAME_OPTIONS], "DENY");
    }

    #[test]
    fn an_hsts_policy_renders_whole_seconds_and_its_directive() {
        assert_eq!(
            StrictTransportSecurity::max_age(Duration::from_secs(31_536_000)).value(),
            "max-age=31536000"
        );
        assert_eq!(
            StrictTransportSecurity::max_age(Duration::from_millis(1_999))
                .include_subdomains()
                .value(),
            "max-age=1; includeSubDomains"
        );
        assert_eq!(
            StrictTransportSecurity::max_age(Duration::ZERO).value(),
            "max-age=0"
        );
    }

    /// The decision RFC 6797 section 7.2 turns on: a trusted hop's scheme
    /// first, the socket's TLS only where the socket peer is the client, and
    /// nothing for a request no socket carried.
    #[test]
    fn a_secure_transport_is_the_clients_own() {
        let peer: SocketAddr = PEER.parse().unwrap();
        let from_proxy: SocketAddr = format!("{PROXY}:50000").parse().unwrap();
        let direct = Forwarded::resolve(&HeaderMap::new(), Some(peer), &TrustedProxies::none());
        // What a dual-stack `[::]` listener hands over for the same IPv4 client.
        let mapped_peer: SocketAddr = "[::ffff:192.0.2.1]:50000".parse().unwrap();
        let mapped_tls =
            Connection::from_tls_peer(mapped_peer, LOCAL.parse().unwrap(), TlsIdentity::default());
        let mapped_direct = Forwarded::resolve(
            &HeaderMap::new(),
            Some(mapped_peer),
            &TrustedProxies::none(),
        );

        let cases = [
            ("no socket", None, None, false),
            ("plain socket", None, Some(plain()), false),
            ("TLS socket", None, Some(tls()), true),
            (
                "TLS socket, nobody trusted",
                Some(direct.clone()),
                Some(tls()),
                true,
            ),
            (
                "plain socket, nobody trusted",
                Some(direct),
                Some(plain()),
                false,
            ),
            (
                "TLS socket from an IPv4-mapped peer, nobody trusted",
                Some(mapped_direct),
                Some(mapped_tls),
                true,
            ),
            (
                "a trusted hop says https over a plain socket",
                Some(behind_proxy(
                    from_proxy,
                    &[
                        ("x-forwarded-for", "203.0.113.9"),
                        ("x-forwarded-proto", "https"),
                    ],
                )),
                Some(plain()),
                true,
            ),
            (
                "a trusted hop says http over a TLS socket",
                Some(behind_proxy(
                    from_proxy,
                    &[
                        ("x-forwarded-for", "203.0.113.9"),
                        ("x-forwarded-proto", "http"),
                    ],
                )),
                Some(tls()),
                false,
            ),
            (
                "a trusted hop names a client and no scheme over a TLS socket",
                Some(behind_proxy(
                    from_proxy,
                    &[("x-forwarded-for", "203.0.113.9")],
                )),
                Some(tls()),
                false,
            ),
        ];

        #[cfg(unix)]
        let cases = cases.into_iter().chain([(
            // No IP peer, so the TLS cannot be shown to be the client's own.
            "TLS socket over Unix, nobody trusted",
            Some(Forwarded::resolve(
                &HeaderMap::new(),
                None,
                &TrustedProxies::none(),
            )),
            Some(unix_tls()),
            false,
        )]);

        for (case, forwarded, connection, secure) in cases {
            assert_eq!(
                conveyed_securely(forwarded.as_ref(), connection.as_ref()),
                secure,
                "{case}"
            );
        }
    }

    /// Each fixed field is described as the one value it carries, and as
    /// always present; HSTS, withheld over plain transport, is not required.
    #[test]
    fn each_fixed_field_is_described_as_its_constant() {
        let headers = SecurityFields::<Hsts, DenyFraming>::response_headers(&mut Registry::new());

        let described = |name: &str| match headers.get(name) {
            Some(RefOr::Item(header)) => serde_json::to_value(header).unwrap(),
            other => panic!("{name} is not an inline header: {other:?}"),
        };

        for (name, value) in [
            ("Cache-Control", "no-store"),
            ("Referrer-Policy", "no-referrer"),
            ("X-Content-Type-Options", "nosniff"),
            ("X-Frame-Options", "DENY"),
        ] {
            let header = described(name);
            let schema = &header["content"]["text/plain"]["schema"];
            assert_eq!(header["required"], true, "{name}");
            assert_eq!(schema["type"], "string", "{name}");
            assert_eq!(schema["const"], value, "{name}");
        }

        let hsts = described("Strict-Transport-Security");
        assert_eq!(hsts.get("required"), None);
        assert_eq!(hsts["content"]["text/plain"]["schema"]["type"], "string");
        assert_eq!(headers.len(), 5);
    }

    /// Clones and prints an interceptor named only by its setting traits.
    fn cloned_and_printed<H: HstsSetting, F: FramingSetting>(
        headers: &SecurityHeaders<H, F>,
    ) -> String {
        format!("{:?}", headers.clone())
    }

    /// Code generic over the settings clones and prints as code naming them
    /// does, and the print still says what was opted into.
    #[test]
    fn a_generic_interceptor_clones_and_prints() {
        let baseline = cloned_and_printed(&SecurityHeaders::new());
        let both = cloned_and_printed(
            &SecurityHeaders::new()
                .strict_transport_security(StrictTransportSecurity::max_age(Duration::from_secs(
                    60,
                )))
                .deny_framing(),
        );

        assert!(baseline.starts_with("SecurityHeaders"), "{baseline}");
        assert!(baseline.contains("transport: None"), "{baseline}");
        assert!(both.contains("max-age=60"), "{both}");
        assert!(both.contains("::Hsts, "), "{both}");
        assert!(both.contains("::DenyFraming)"), "{both}");
    }

    #[test]
    fn the_baseline_describes_no_opt_in() {
        let headers =
            SecurityFields::<NoHsts, NoDenyFraming>::response_headers(&mut Registry::new());

        let mut names: Vec<_> = headers.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["Cache-Control", "Referrer-Policy", "X-Content-Type-Options"]
        );
    }
}

/// What the one box a layer costs per request holds.
///
/// Widths are read off the box itself, so they are the bytes allocated. Each
/// bound is a relation to `size_of::<Request>()` rather than a recorded width,
/// since both move with the platform and the toolchain together.
mod box_width {
    use std::{convert::Infallible, future::Future, pin::Pin};

    use crate::{
        http::{Request, Response, body::Body},
        middleware::{
            Continued, Interceptor, Next,
            erased::{ErasedInterceptor, ErasedTerminal},
        },
    };

    struct Empty;

    impl ErasedTerminal<()> for Empty {
        fn call<'a>(
            &'a self,
            request: Request,
            context: &'a (),
        ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
            let _ = (request, context);
            Box::pin(async { Response::new(Body::empty()) })
        }
    }

    /// An interceptor written the plain way, as an `async fn` forwarding the
    /// request it was handed.
    struct Forwarding;

    impl Interceptor<()> for Forwarding {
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

    /// The width of the box `interceptor` costs a request.
    fn boxed<I: Interceptor<()>>(interceptor: &I) -> usize {
        let terminal = Empty;
        let intercepted = ErasedInterceptor::<()>::intercept(
            interceptor,
            Request::new(Body::empty()),
            &(),
            Next::new(&[], &terminal, &(), None),
        );

        size_of_val(&*intercepted)
    }

    /// An `async fn` keeps the request it was handed for as long as it runs,
    /// and the box holds that and the rest of the chain: neither the erasure
    /// nor `Next::run` keeps another copy. Once read as four requests and more.
    #[test]
    fn a_layer_boxes_no_copy_of_the_request_beyond_its_interceptors_own() {
        let request = size_of::<Request>();
        let width = boxed(&Forwarding);

        assert!(
            width < 2 * request,
            "a forwarding interceptor boxes {width} bytes, a {request}-byte \
             request twice over; the erasure or `Next::run` is holding a copy \
             of the request beside the interceptor's own"
        );
    }

    /// The built-ins that only read the request before the chain runs do it
    /// before building their future, which then holds what they read and the
    /// rest of the chain, and no request at all.
    #[test]
    fn a_built_in_reading_the_request_before_the_chain_boxes_none_of_it() {
        let request = size_of::<Request>();
        let widths = [
            (
                "RequestId",
                boxed(&crate::middleware::request_id::RequestId::new()),
            ),
            (
                "SecurityHeaders",
                boxed(&crate::middleware::security_headers::SecurityHeaders::new()),
            ),
            (
                "Cors",
                boxed(&crate::middleware::cors::Cors::new().allow_origins(["https://a.example"])),
            ),
        ];
        #[cfg(feature = "cookie")]
        let set_cookies = Some((
            "SetCookies",
            boxed(&crate::middleware::cookies::SetCookies::new(Vec::<
                crate::response::cookie::Cookie,
            >::new(
            ))),
        ));
        #[cfg(not(feature = "cookie"))]
        let set_cookies = None;

        for (name, width) in widths.into_iter().chain(set_cookies) {
            assert!(
                width < request,
                "{name} boxes {width} bytes, more than the {request}-byte \
                 request it should have finished reading before the chain ran"
            );
        }
    }

    /// The encoder and the drain's buffer come to kilobytes, and are boxed
    /// apart, by an encode alone; a response `Compression` declines costs it
    /// the layer's box and nothing more.
    #[cfg(feature = "compression")]
    #[test]
    fn compression_boxes_under_a_kibibyte_unless_it_encodes() {
        let width = boxed(&crate::middleware::compression::Compression::new());

        assert!(
            width < 1024,
            "Compression boxes {width} bytes on every request, encoded or not; \
             an encoder's state is inline in the layer's future again"
        );
    }
}

/// The `Arc` and `Box` forwarding impls, held to every hook the trait
/// declares.
mod forwarding {
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };

    use crate::{
        http::{Method, Request, Response, body::Body},
        middleware::{Abandonment, Completion, Exchange, Observer},
        router::operation::Route,
    };

    /// The hooks [`drive`] calls, in its order.
    const HOOKS: [&str; 6] = [
        "on_request",
        "on_response",
        "on_abandoned",
        "on_complete",
        "on_disconnect",
        "on_panic",
    ];

    /// Records each hook it hears, so a wrapper that let the default no-op
    /// answer one in its place shows as a missing name. The log is shared, so
    /// it stays readable once the recorder is erased into a wrapper.
    struct Recorder(Arc<Mutex<Vec<&'static str>>>);

    impl Recorder {
        fn hear(&self, hook: &'static str) {
            self.0.lock().expect("an unpoisoned log").push(hook);
        }
    }

    impl Observer<()> for Recorder {
        fn on_request(&self, _: &Request, _: Option<Route<'_>>, (): &()) {
            self.hear("on_request");
        }

        fn on_response(&self, _: &Exchange<'_>, (): &()) {
            self.hear("on_response");
        }

        fn on_abandoned(&self, _: &Abandonment<'_>, (): &()) {
            self.hear("on_abandoned");
        }

        fn on_complete(&self, _: Option<Route<'_>>, _: &Completion, (): &()) {
            self.hear("on_complete");
        }

        fn on_disconnect(&self, _: Option<Route<'_>>, _: Duration, (): &()) {
            self.hear("on_disconnect");
        }

        fn on_panic(&self, _: &(dyn std::any::Any + Send), _: Option<Route<'_>>, (): &()) {
            self.hear("on_panic");
        }
    }

    /// Calls every hook on `observer` once, in [`HOOKS`]' order.
    fn drive(observer: &impl Observer<()>) {
        let request = Request::new(Body::empty());
        let response = Response::new(Body::empty());
        let route = Route::new("/", "op", kynos_openapi::Method::Get);

        observer.on_request(&request, Some(route), &());
        observer.on_response(
            &Exchange::new(&Method::GET, &response, Some(route), Duration::ZERO),
            &(),
        );
        observer.on_abandoned(
            &Abandonment::new(&Method::GET, Some(route), Duration::ZERO),
            &(),
        );
        observer.on_complete(Some(route), &Completion::new(Duration::ZERO, 0), &());
        observer.on_disconnect(Some(route), Duration::ZERO, &());
        observer.on_panic(&(), Some(route), &());
    }

    /// Each wrapper, sized and erased, reaches the inner observer through
    /// every hook — the defaults would compile in a forgotten one's place.
    #[test]
    fn arc_and_box_forward_every_hook() {
        type Erased = dyn Observer<()>;
        /// Wraps a recorder one way and drives it.
        type Wrapped = (&'static str, fn(Recorder));

        let wrappers: [Wrapped; 4] = [
            ("Arc<O>", |inner| drive(&Arc::new(inner))),
            ("Arc<dyn Observer>", |inner| {
                drive(&(Arc::new(inner) as Arc<Erased>));
            }),
            ("Box<O>", |inner| drive(&Box::new(inner))),
            ("Box<dyn Observer>", |inner| {
                drive(&(Box::new(inner) as Box<Erased>));
            }),
        ];

        for (wrapper, run) in wrappers {
            let log = Arc::new(Mutex::new(Vec::new()));
            run(Recorder(Arc::clone(&log)));

            assert_eq!(
                *log.lock().expect("an unpoisoned log"),
                HOOKS,
                "{wrapper} let a hook's default answer in place of the inner observer's"
            );
        }
    }

    /// [`HOOKS`], counted against the trait's own declaration, so a hook
    /// added to `Observer` fails here until [`drive`] calls it — and with it
    /// the case above, until both wrappers forward it.
    #[test]
    fn every_observer_hook_is_driven() {
        const SOURCE: &str = include_str!("mod.rs");

        let (_, trait_onwards) = SOURCE
            .split_once("pub trait Observer<C>")
            .expect("the trait's declaration");
        let (body, _) = trait_onwards
            .split_once("\n}\n")
            .expect("the trait's closing brace");
        let declared = body
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("fn "))
            .filter_map(|signature| signature.split_once('(').map(|(name, _)| name))
            .collect::<Vec<_>>();

        assert_eq!(
            declared, HOOKS,
            "`Observer` declares one set of hooks and the forwarding case drives another"
        );
    }
}
