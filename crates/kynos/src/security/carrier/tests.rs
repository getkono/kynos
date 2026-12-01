use std::net::{Ipv4Addr, SocketAddr};

use bytes::Bytes;

use super::presented::{MalformedReason, Presented};
use super::{KeyLocation, api_key, basic, bearer, http_scheme, peer_certificates};
use crate::error::rejection::AuthRejection;
use crate::extract::connection::{Connection, TlsIdentity};
use crate::http::{HeaderName, HeaderValue, Parts, Request, header::AUTHORIZATION};

/// Asserts a reader found `case` malformed for `reason`, and that its default
/// refusal is the 401 every reader's is: one whose challenge is left for the
/// guard to fill in, never a 403.
#[track_caller]
pub(super) fn assert_malformed<T>(read: Presented<T>, reason: MalformedReason, case: &str) {
    let Presented::Malformed(malformed) = read else {
        panic!("{case} must be malformed");
    };
    assert_eq!(malformed.reason(), reason, "{case}");
    assert!(
        matches!(
            malformed.into_rejection(),
            AuthRejection::Unauthenticated { challenge: None }
        ),
        "{case} must be refused with an unchallenged 401"
    );
}

/// A request head carrying `value` as its `Authorization`.
fn authorized(value: &str) -> Parts {
    let mut request = Request::new(crate::http::body::Body::empty());
    request.headers_mut().insert(
        AUTHORIZATION,
        HeaderValue::from_str(value).expect("a printable field"),
    );
    request.into_parts().0
}

/// A request head with no fields at all.
fn bare() -> Parts {
    Request::new(crate::http::body::Body::empty())
        .into_parts()
        .0
}

// --- Bearer, RFC 6750 section 2.1 -----------------------------------------

#[test]
fn a_bearer_token_is_everything_after_the_scheme() {
    let head = authorized("Bearer eyJhbGciOiJIUzI1NiJ9.e30.sig");
    let token = bearer(&head).require().expect("present");

    assert_eq!(token.as_str(), "eyJhbGciOiJIUzI1NiJ9.e30.sig");
    assert_eq!(token.into_inner(), "eyJhbGciOiJIUzI1NiJ9.e30.sig");
}

/// RFC 9110 section 11.1 makes the scheme name case-insensitive.
///
/// The failure this rules out is the one every hand-rolled authenticator has:
/// `strip_prefix("Bearer ")` silently ignores a client that wrote `bearer`.
#[test]
fn a_bearer_token_is_read_whatever_case_the_scheme_was_written_in() {
    for spelling in ["Bearer", "bearer", "BEARER", "BeArEr"] {
        let head = authorized(&format!("{spelling} abc"));
        assert_eq!(
            bearer(&head).require().expect("present").as_str(),
            "abc",
            "{spelling}"
        );
    }
}

#[test]
fn no_authorization_field_is_absence_rather_than_failure() {
    assert!(matches!(bearer(&bare()), Presented::Absent));
}

/// A credential for another scheme is malformed, not absent.
///
/// Reporting absence would let `MaybeAuth` wave through a request that
/// presented something nobody checked.
#[test]
fn a_credential_for_another_scheme_is_malformed_rather_than_ignored() {
    let other = MalformedReason::OtherScheme;
    assert_malformed(
        bearer(&authorized("Basic dXNlcjpwYXNz")),
        other,
        "Basic to bearer",
    );
    assert_malformed(basic(&authorized("Bearer abc")), other, "Bearer to basic");
    assert_malformed(
        http_scheme(&authorized("Bearer abc"), "negotiate"),
        other,
        "Bearer to negotiate",
    );
}

#[test]
fn a_bearer_scheme_with_no_token_is_not_a_credential() {
    let bad = MalformedReason::BadCredentials;
    assert_malformed(bearer(&authorized("Bearer ")), bad, "a scheme and a space");
    assert_malformed(bearer(&authorized("Bearer")), bad, "a scheme alone");
}

/// RFC 6750 section 2.1: the token is a `b64token`, so a value outside that
/// grammar is a malformed credential rather than one for the authenticator.
#[test]
fn a_bearer_token_outside_the_b64token_grammar_is_malformed() {
    for value in [
        "Bearer a b",
        "Bearer a,b",
        "Bearer \"abc\"",
        "Bearer =abc",
        "Bearer ab=c",
        "Bearer a\tb",
    ] {
        assert_malformed(
            bearer(&authorized(value)),
            MalformedReason::BadCredentials,
            value,
        );
    }
}

/// Every `b64token` character, and trailing `=` padding, reaches the
/// authenticator as sent.
#[test]
fn every_b64token_character_is_read() {
    let token = "AZaz09-._~+/==";
    let head = authorized(&format!("Bearer {token}"));

    assert_eq!(bearer(&head).require().expect("present").as_str(), token);
}

// --- Basic, RFC 7617 -------------------------------------------------------

#[test]
fn basic_credentials_split_at_the_first_colon() {
    // `dXNlcjpwYTpzcw==` is `user:pa:ss`.
    let head = authorized("Basic dXNlcjpwYTpzcw==");
    let credentials = basic(&head).require().expect("present");

    assert_eq!(credentials.username(), "user");
    assert_eq!(
        credentials.password(),
        "pa:ss",
        "a password may hold a colon; a user-id may not"
    );
}

#[test]
fn an_empty_password_is_a_password() {
    // `dXNlcjo=` is `user:`.
    let credentials = basic(&authorized("Basic dXNlcjo="))
        .require()
        .expect("present");

    assert_eq!(credentials.into_parts(), ("user".to_owned(), String::new()));
}

/// One case per way `basic` finds what is not a basic credential malformed,
/// counted against its source; the field-level ones are `parse`'s to count.
#[test]
fn every_malformed_basic_credential_is_classified() {
    const SOURCE: &str = include_str!("mod.rs");

    let bad = MalformedReason::BadCredentials;
    let cases = [
        (
            "a different scheme",
            "Bearer abc",
            MalformedReason::OtherScheme,
        ),
        ("base64 that does not decode", "Basic !!!!", bad),
        // `/w==` is the byte 0xff, which is not UTF-8.
        ("bytes that are not UTF-8", "Basic /w==", bad),
        // `dXNlcm5hbWU=` is `username`, with no colon.
        ("no colon at all", "Basic dXNlcm5hbWU=", bad),
    ];

    for (description, field, reason) in cases {
        assert_malformed(
            basic(&authorized(field)),
            reason,
            &format!("{description}: {field:?}"),
        );
    }

    // Empty credentials decode to an empty user-pass, which has no colon.
    assert_malformed(basic(&authorized("Basic")), bad, "a scheme alone");

    let start = SOURCE.find("pub fn basic(").expect("`basic` is defined");
    let end = SOURCE
        .find("pub fn http_scheme(")
        .expect("`http_scheme` follows it");
    let refusals = SOURCE[start..end]
        .matches("malformed(MalformedReason::")
        .count();
    assert_eq!(
        refusals,
        cases.len(),
        "`basic` refuses {refusals} way(s) and {} have a case",
        cases.len()
    );
}

// --- An arbitrary HTTP scheme ---------------------------------------------

#[test]
fn an_arbitrary_scheme_yields_both_halves() {
    let head = authorized("Negotiate YIIB...");
    let read = http_scheme(&head, "negotiate").require().expect("present");

    assert_eq!(read.scheme(), "Negotiate", "the spelling the client used");
    assert_eq!(read.credentials(), "YIIB...");
}

/// RFC 9110 section 11.4: `credentials = auth-scheme [ 1*SP ( token68 /
/// #auth-param ) ]`, so a scheme alone is a credential the authenticator
/// judges, not a malformed field.
#[test]
fn a_scheme_alone_reaches_the_authenticator_with_empty_credentials() {
    let read = http_scheme(&authorized("Negotiate"), "negotiate")
        .require()
        .expect("present");

    assert_eq!(read.scheme(), "Negotiate");
    assert_eq!(read.credentials(), "");
}

// --- API keys --------------------------------------------------------------

#[test]
fn a_header_api_key_is_read_from_the_field_the_scheme_named() {
    let mut request = Request::new(crate::http::body::Body::empty());
    request.headers_mut().insert(
        HeaderName::from_static("x-api-key"),
        HeaderValue::from_static("k-123"),
    );
    let head = request.into_parts().0;

    let key = api_key(&head, KeyLocation::Header, "x-api-key")
        .require()
        .expect("present");
    assert_eq!(key.as_str(), "k-123");
}

#[test]
fn a_header_api_key_named_authorization_is_refused_in_every_build() {
    for name in ["Authorization", "authorization", "AUTHORIZATION"] {
        for head in [authorized("Bearer k-123"), bare()] {
            assert_malformed(
                api_key(&head, KeyLocation::Header, name),
                MalformedReason::ReservedField,
                &format!("{name} as an API key field"),
            );
        }
    }
}

/// A header key that was sent and is not visible ASCII is present and
/// malformed, not absent.
#[test]
fn a_header_api_key_that_is_not_ascii_is_refused() {
    let mut request = Request::new(crate::http::body::Body::empty());
    request.headers_mut().insert(
        HeaderName::from_static("x-api-key"),
        HeaderValue::from_bytes(b"k-\xff").expect("obs-text is a legal value"),
    );
    let head = request.into_parts().0;

    assert_malformed(
        api_key(&head, KeyLocation::Header, "x-api-key"),
        MalformedReason::NotText,
        "an obs-text header key",
    );
}

/// A header key sent in two fields is refused, as two `Authorization` fields
/// are: choosing either would let an appending proxy pick the credential.
#[test]
fn a_header_api_key_sent_twice_is_refused() {
    let mut request = Request::new(crate::http::body::Body::empty());
    for key in ["k-client", "k-proxy"] {
        request.headers_mut().append(
            HeaderName::from_static("x-api-key"),
            HeaderValue::from_static(key),
        );
    }
    let head = request.into_parts().0;

    assert_malformed(
        api_key(&head, KeyLocation::Header, "x-api-key"),
        MalformedReason::Repeated,
        "a header key sent in two fields",
    );
}

/// A key whose header field or cookie the request does not carry is absent,
/// which `MaybeAuth` reads as anonymity.
#[test]
fn a_header_or_cookie_api_key_the_request_does_not_carry_is_absent() {
    let mut request = Request::new(crate::http::body::Body::empty());
    request.headers_mut().insert(
        HeaderName::from_static("x-other"),
        HeaderValue::from_static("k-123"),
    );
    request.headers_mut().insert(
        crate::http::header::COOKIE,
        HeaderValue::from_static("other=s-42"),
    );
    let head = request.into_parts().0;

    for (location, name) in [
        (KeyLocation::Header, "x-api-key"),
        (KeyLocation::Cookie, "session"),
    ] {
        for head in [&head, &bare()] {
            assert!(
                matches!(api_key(head, location, name), Presented::Absent),
                "{location:?}"
            );
        }
    }
}

#[test]
fn a_query_api_key_is_percent_decoded() {
    let mut request = Request::new(crate::http::body::Body::empty());
    *request.uri_mut() = "/reports?api_key=k%20123&other=1"
        .parse()
        .expect("a legal target");
    let head = request.into_parts().0;

    let key = api_key(&head, KeyLocation::Query, "api_key")
        .require()
        .expect("present");
    assert_eq!(
        key.as_str(),
        "k 123",
        "a key is a value, so its encoding is not part of it"
    );
}

/// A request head whose target is `target`.
fn targeting(target: &str) -> Parts {
    let mut request = Request::new(crate::http::body::Body::empty());
    *request.uri_mut() = target.parse().expect("a legal target");
    request.into_parts().0
}

/// An API key `in: query` is a query parameter, so it is read with form rules,
/// as `references/3.1.2.md` requires of every `in: query` parameter: an
/// unescaped `+` is a space, and a literal plus arrives as `%2B`.
#[test]
fn a_query_api_key_reads_plus_as_a_space() {
    for (raw, expected) in [("a+b", "a b"), ("a%2Bb", "a+b"), ("a%20b", "a b")] {
        let head = targeting(&format!("/reports?api_key={raw}"));
        let key = api_key(&head, KeyLocation::Query, "api_key")
            .require()
            .expect("present");
        assert_eq!(key.as_str(), expected, "{raw}");
    }
}

/// A key named by two pairs is refused as a header key sent twice is: choosing
/// either would let whatever appends a pair pick the credential, and a proxy,
/// cache key or log reading the other could disagree about who was presented.
/// The count decides before any value is read, so neither an empty value nor
/// one that is not UTF-8 hides the repeat.
#[test]
fn a_query_api_key_named_by_two_pairs_is_refused() {
    for target in [
        "/reports?api_key=first&api_key=second",
        "/reports?api_key=same&api_key=same",
        "/reports?api_key=first&other=1&api_key=second",
        "/reports?api_key=first&api%5Fkey=second",
        "/reports?api_key&api_key=second",
        "/reports?api_key=first&api_key",
        "/reports?api_key=%FF&api_key=second",
        "/reports?api_key=first&api_key=%FF",
    ] {
        assert_malformed(
            api_key(&targeting(target), KeyLocation::Query, "api_key"),
            MalformedReason::Repeated,
            target,
        );
    }
}

/// A key named by one pair is read from it, whatever else the target holds.
#[test]
fn a_query_api_key_named_by_one_pair_is_read() {
    let head = targeting("/reports?api_key");
    let key = api_key(&head, KeyLocation::Query, "api_key")
        .require()
        .expect("present");
    assert_eq!(key.as_str(), "", "a pair with no `=` has an empty value");

    let head = targeting("/reports?api_key=%FF&other=1");
    assert_malformed(
        api_key(&head, KeyLocation::Query, "api_key"),
        MalformedReason::NotText,
        "a value that is not UTF-8",
    );

    let head = targeting("/reports?api_key_2=a&api_key=k&API_KEY=b");
    let key = api_key(&head, KeyLocation::Query, "api_key")
        .require()
        .expect("present");
    assert_eq!(
        key.as_str(),
        "k",
        "only a pair named exactly the key counts"
    );
}

#[test]
fn a_query_api_key_the_target_does_not_carry_is_absent() {
    let mut request = Request::new(crate::http::body::Body::empty());
    *request.uri_mut() = "/reports?other=1".parse().expect("a legal target");
    let head = request.into_parts().0;

    assert!(matches!(
        api_key(&head, KeyLocation::Query, "api_key"),
        Presented::Absent
    ));
}

#[test]
fn a_cookie_api_key_reads_the_same_jar_a_parameter_does() {
    let mut request = Request::new(crate::http::body::Body::empty());
    request.headers_mut().append(
        crate::http::header::COOKIE,
        HeaderValue::from_static("other=1; session=s-42"),
    );
    let head = request.into_parts().0;

    let key = api_key(&head, KeyLocation::Cookie, "session")
        .require()
        .expect("present");
    assert_eq!(key.as_str(), "s-42");
}

/// A request head carrying each of `fields` as a `Cookie` field, in order.
fn with_cookies(fields: &[&[u8]]) -> Parts {
    let mut request = Request::new(crate::http::body::Body::empty());
    for field in fields {
        request.headers_mut().append(
            crate::http::header::COOKIE,
            HeaderValue::from_bytes(field).expect("a legal field value"),
        );
    }
    request.into_parts().0
}

/// The first cookie of the key's name decides, since a user agent orders a
/// name's cookies most specific path first: a key that was sent and cannot be
/// read is refused, never read as absent and never stood in for by a later
/// cookie of the same name.
#[test]
fn a_cookie_api_key_that_is_not_ascii_is_refused() {
    for fields in [
        &[b"session=s-\xff".as_slice()][..],
        &[b"session=s-\xff; session=s-42"],
        &[b"session=s-\xff", b"session=s-42"],
    ] {
        let shown: Vec<_> = fields
            .iter()
            .map(|field| field.escape_ascii().to_string())
            .collect();
        assert_malformed(
            api_key(&with_cookies(fields), KeyLocation::Cookie, "session"),
            MalformedReason::NotText,
            &format!("{shown:?}"),
        );
    }
}

/// An unreadable cookie of another name hides only itself, even on the line
/// that carries the key.
#[test]
fn an_unreadable_cookie_of_another_name_does_not_hide_the_key() {
    let head = with_cookies(&[b"other=\xff; session=s-42"]);

    let key = api_key(&head, KeyLocation::Cookie, "session")
        .require()
        .expect("present");
    assert_eq!(key.as_str(), "s-42");
}

/// Every location an API key may travel in, read through the case that covers
/// it.
///
/// The mapping is an exhaustive match rather than a count of source text, so a
/// fourth location stops this file compiling until it is witnessed — which is
/// the stronger of the two guards, and the one `wire_tag` in
/// `kynos-openapi`'s security tests already uses. Each arm runs its case, so a
/// witness is a read of that location rather than a name.
#[test]
fn every_key_location_has_a_case() {
    for location in [KeyLocation::Header, KeyLocation::Query, KeyLocation::Cookie] {
        let case: fn() = match location {
            KeyLocation::Header => a_header_api_key_is_read_from_the_field_the_scheme_named,
            KeyLocation::Query => a_query_api_key_is_percent_decoded,
            KeyLocation::Cookie => a_cookie_api_key_reads_the_same_jar_a_parameter_does,
        };
        case();
    }
}

#[test]
fn an_owned_key_survives_being_taken_from_the_request() {
    let mut request = Request::new(crate::http::body::Body::empty());
    request.headers_mut().insert(
        HeaderName::from_static("x-api-key"),
        HeaderValue::from_static("k-123"),
    );
    let head = request.into_parts().0;

    let key = api_key(&head, KeyLocation::Header, "x-api-key")
        .require()
        .expect("present");
    assert_eq!(key.into_inner(), "k-123");
}

// --- Peer certificates ------------------------------------------------------

/// A request head carrying `connection`, as an embedding's accept loop records
/// it.
fn arrived_on(connection: Connection) -> Parts {
    let mut request = Request::new(crate::http::body::Body::empty());
    request.extensions_mut().insert(connection);
    request.into_parts().0
}

fn sockets() -> (SocketAddr, SocketAddr) {
    (
        SocketAddr::from((Ipv4Addr::LOCALHOST, 50_000)),
        SocketAddr::from((Ipv4Addr::LOCALHOST, 443)),
    )
}

/// Ungated on purpose: an embedding that terminates TLS itself supplies the
/// chain without Kynos's listener, so this holds in a build with no `tls`.
#[test]
fn an_embedded_handshake_presents_the_chain_it_recorded() {
    let (peer, local) = sockets();
    let leaf = Bytes::from_static(b"leaf DER");
    let issuer = Bytes::from_static(b"issuer DER");
    let identity = TlsIdentity::default()
        .with_server_name("api.example.com")
        .with_alpn_protocol(b"h2".to_vec())
        .with_peer_certificates([leaf.clone(), issuer.clone()]);
    let connection = Connection::from_tls_peer(peer, local, identity);
    assert_eq!(connection.alpn_protocol(), Some(&b"h2"[..]));
    let head = arrived_on(connection);

    let presented = peer_certificates(&head)
        .require()
        .expect("a recorded chain is presented");

    assert_eq!(presented.chain(), [leaf.clone(), issuer]);
    assert_eq!(presented.leaf(), Some(&leaf));
    assert_eq!(presented.server_name(), Some("api.example.com"));
}

/// A handshake that verified no client certificate is not a credential, so
/// `MaybeAuth<MutualTls>` sees an anonymous caller rather than an empty one.
#[test]
fn an_embedded_handshake_with_no_chain_presents_nothing() {
    let (peer, local) = sockets();
    let identity = TlsIdentity::default().with_server_name("api.example.com");
    let head = arrived_on(Connection::from_tls_peer(peer, local, identity));

    assert!(matches!(peer_certificates(&head), Presented::Absent));
}

#[test]
fn a_plaintext_connection_presents_nothing() {
    let (peer, local) = sockets();
    let head = arrived_on(Connection::from_peer(peer, local));

    assert!(matches!(peer_certificates(&head), Presented::Absent));
}

// --- Debug output ----------------------------------------------------------

/// `rendered` names the credential and does not contain `secret`.
fn assert_redacted(rendered: &str, expected: &str, secret: &str) {
    assert!(!rendered.contains(secret), "{rendered} prints the secret");
    assert_eq!(rendered, expected);
}

#[test]
fn a_bearer_token_is_redacted_from_debug_output() {
    let token = bearer(&authorized("Bearer s3cret"))
        .require()
        .expect("present");

    assert_redacted(&format!("{token:?}"), "BearerToken(<redacted>)", "s3cret");
}

/// The user-id identifies whom a log line is about; only the password replays.
#[test]
fn basic_credentials_show_the_user_id_and_redact_the_password() {
    let credentials = basic(&authorized("Basic YWxpY2U6czNjcmV0"))
        .require()
        .expect("present");

    assert_redacted(
        &format!("{credentials:?}"),
        r#"Credentials { username: "alice", password: <redacted> }"#,
        "s3cret",
    );
}

#[test]
fn scheme_credentials_show_the_scheme_and_redact_the_credentials() {
    let credentials = http_scheme(&authorized("Negotiate s3cret"), "Negotiate")
        .require()
        .expect("present");

    assert_redacted(
        &format!("{credentials:?}"),
        r#"SchemeCredentials { scheme: "Negotiate", credentials: <redacted> }"#,
        "s3cret",
    );
}

#[test]
fn an_api_key_is_redacted_from_debug_output() {
    let mut request = Request::new(crate::http::body::Body::empty());
    request.headers_mut().insert(
        HeaderName::from_static("x-api-key"),
        HeaderValue::from_static("s3cret"),
    );
    let head = request.into_parts().0;
    let key = api_key(&head, KeyLocation::Header, "x-api-key")
        .require()
        .expect("present");

    assert_redacted(&format!("{key:?}"), "ApiKey(<redacted>)", "s3cret");
}
