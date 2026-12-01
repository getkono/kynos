use crate::{
    emit::downgrade,
    model::{
        document::{Document, SpecVersion},
        info::Info,
    },
};

fn document() -> Document {
    Document::new(SpecVersion::V3_1, Info::new("Orders", "1.0.0"))
}

/// A document with nothing in it still declares `paths`.
///
/// Not a stylistic choice: every version requires at least one of `paths`,
/// `components` or `webhooks`, so a document that skipped all three violated a
/// MUST. An empty Paths Object is the honest one of the three to write -- the
/// specification's "Security Filtering" section gives it the meaning "you are
/// in the right place and there is nothing here to show you".
#[test]
fn a_bare_document_declares_paths_and_nothing_else() {
    let json = document().to_json().expect("serializable");
    assert!(json.contains(r#""openapi": "3.1.2""#));
    assert!(json.contains(r#""title": "Orders""#));
    assert!(json.contains(r#""paths": {}"#));
    assert!(!json.contains("components"));
}

#[test]
fn emitting_the_declared_version_is_a_no_op() {
    let emitted = document()
        .emit(SpecVersion::V3_1)
        .expect("no 3.2 constructs");
    assert_eq!(emitted.openapi, "3.1.2");
}

#[test]
fn a_document_using_no_three_two_construct_has_no_blockers() {
    assert_eq!(
        downgrade::three_two_only_constructs(&document()),
        [] as [String; 0]
    );
}

/// Fields the model does not recognise, found in an `extensions` map.
///
/// A flattened `extensions` absorbs every key its object leaves unclaimed, so a
/// field the build does not model lands there rather than failing to parse. In
/// a build without `openapi32` that is every 3.2 field. None is an extension --
/// its name lacks the `x-` prefix -- and 3.1 cannot read one, so each stands in
/// the way of a 3.1 emission. A `content` entry written as a `$ref` stands
/// there too, at the entry itself: every build reads it as the Reference
/// Object 3.2 admits there and 3.1 does not.
///
/// Ungated on purpose: the build without `openapi32` is the one the defect
/// lives in, and every expected location here is the same in both builds,
/// since a 3.2 field the model types and one it absorbs are reported at the
/// same pointer.
mod unrecognised {
    use crate::{
        emit::downgrade::three_two_only_constructs,
        model::document::{Document, SpecVersion},
        validate::violation::SpecError,
    };

    /// A 3.2 description, as a build without `openapi32` reads it.
    fn three_two_description() -> Document {
        serde_json::from_value(serde_json::json!({
            "openapi": "3.2.0",
            "$self": "https://example.com/openapi.json",
            "info": {"title": "Orders", "version": "1.0.0"},
            "servers": [{"url": "https://example.com", "name": "production"}],
            "tags": [{"name": "orders", "parent": "commerce", "kind": "nav"}],
            "paths": {
                "/orders": {
                    "query": {"responses": {"200": {"description": "ok"}}},
                    "get": {
                        "responses": {
                            "200": {
                                "description": "ok",
                                "content": {
                                    "application/json": {
                                        "$ref": "#/components/mediaTypes/Order"
                                    }
                                }
                            }
                        }
                    }
                }
            },
            "components": {
                "schemas": {"Order": {"xml": {"nodeType": "element"}}},
                "examples": {"Order": {"dataValue": {"id": 1}}}
            }
        }))
        .expect("a 3.2 description parses in every build")
    }

    /// Every location, sorted: the two walks visit them in different orders,
    /// and a location named twice would survive a set.
    fn expected() -> Vec<String> {
        let mut expected = [
            "#/$self",
            "#/components/examples/Order/dataValue",
            "#/components/schemas/Order/xml/nodeType",
            "#/paths/~1orders/get/responses/200/content/application~1json",
            "#/paths/~1orders/query",
            "#/servers/0/name",
            "#/tags/0/kind",
            "#/tags/0/parent",
        ]
        .map(str::to_owned)
        .to_vec();
        expected.sort();
        expected
    }

    #[test]
    fn a_parsed_three_two_description_names_every_field_three_one_cannot_hold() {
        let mut blockers = three_two_only_constructs(&three_two_description());
        blockers.sort();
        assert_eq!(blockers, expected());
    }

    #[test]
    fn a_parsed_three_two_description_refuses_to_emit_as_three_one() {
        let error = three_two_description()
            .emit(SpecVersion::V3_1)
            .expect_err("3.2 fields cannot be relabelled as 3.1");
        let SpecError::RequiresV3_2 { mut blockers } = error else {
            panic!("expected a downgrade refusal, got {error:?}");
        };
        blockers.sort();
        assert_eq!(blockers, expected());
    }

    /// A description writing `planted` into every object that keeps it.
    fn planted_description() -> Document {
        serde_json::from_value(serde_json::json!({
            "openapi": "3.1.2",
            "planted": 1,
            "info": {
                "title": "Orders", "version": "1.0.0", "planted": 1,
                "contact": {"planted": 1},
                "license": {"name": "MIT", "planted": 1}
            },
            "servers": [{
                "url": "https://{region}.example.com", "planted": 1,
                "variables": {"region": {"default": "eu", "planted": 1}}
            }],
            "tags": [{
                "name": "orders", "planted": 1,
                "externalDocs": {"url": "https://example.com", "planted": 1}
            }],
            "externalDocs": {"url": "https://example.com", "planted": 1},
            "paths": {
                "/orders/{id}": {
                    "planted": 1,
                    "parameters": [{
                        "name": "id", "in": "path", "required": true,
                        "schema": {"type": "string"}, "planted": 1
                    }],
                    "post": {
                        "planted": 1,
                        "servers": [{"url": "https://orders.example.com", "planted": 1}],
                        "externalDocs": {"url": "https://example.com", "planted": 1},
                        "requestBody": {
                            "planted": 1,
                            "content": {"multipart/form-data": {
                                "planted": 1,
                                "schema": {"type": "object"},
                                "encoding": {"file": {"planted": 1}},
                                "examples": {"one": {"value": {}, "planted": 1}}
                            }}
                        },
                        "responses": {"200": {
                            "description": "ok", "planted": 1,
                            "headers": {"X-Rate": {"schema": {"type": "integer"}, "planted": 1}},
                            "links": {"next": {"operationId": "getOrder", "planted": 1}}
                        }},
                        "callbacks": {"onEvent": {"{$request.body#/url}": {"planted": 1}}}
                    }
                }
            },
            "webhooks": {"created": {"planted": 1}},
            "components": {
                "planted": 1,
                "schemas": {"Order": {
                    "discriminator": {"propertyName": "kind", "planted": 1},
                    "xml": {"planted": 1},
                    "externalDocs": {"url": "https://example.com", "planted": 1},
                    "properties": {"lines": {"items": {"xml": {"planted": 1}}}}
                }},
                "securitySchemes": {
                    "key": {"type": "apiKey", "name": "key", "in": "header", "planted": 1},
                    "oauth": {
                        "type": "oauth2", "planted": 1,
                        "flows": {
                            "planted": 1,
                            "implicit": {
                                "authorizationUrl": "https://example.com/authorize",
                                "scopes": {},
                                "planted": 1
                            }
                        }
                    }
                },
                "pathItems": {"Shared": {"planted": 1}}
            }
        }))
        .expect("the description parses in every build")
    }

    /// One unrecognised field planted in every kind of object that carries
    /// `extensions`, each reported where it was written.
    ///
    /// The count of locations is the coverage: an object the walk does not
    /// reach is a missing line, and one it reaches twice is a repeated one.
    /// Paths, Responses and Callback Objects route an unprefixed key to their
    /// own entries when parsed, so theirs are planted after parsing.
    #[test]
    fn every_extensions_map_is_read() {
        let mut document = planted_description();
        document.paths.extensions.insert("planted", 1);
        let operation = document
            .paths
            .items
            .get_mut("/orders/{id}")
            .and_then(|item| item.post.as_mut())
            .expect("the operation parsed above");
        operation.responses.extensions.insert("planted", 1);
        let crate::model::reference::RefOr::Item(callback) = operation
            .callbacks
            .get_mut("onEvent")
            .expect("the callback parsed above")
        else {
            panic!("the callback was written inline");
        };
        callback.extensions.insert("planted", 1);

        let operation = "#/paths/~1orders~1{id}/post";
        let body = format!("{operation}/requestBody/content/multipart~1form-data");
        let response = format!("{operation}/responses/200");
        let schema = "#/components/schemas/Order";
        let oauth = "#/components/securitySchemes/oauth";
        let mut expected = vec![
            "#".to_owned(),
            "#/info".to_owned(),
            "#/info/contact".to_owned(),
            "#/info/license".to_owned(),
            "#/servers/0".to_owned(),
            "#/servers/0/variables/region".to_owned(),
            "#/tags/0".to_owned(),
            "#/tags/0/externalDocs".to_owned(),
            "#/externalDocs".to_owned(),
            "#/paths".to_owned(),
            "#/paths/~1orders~1{id}".to_owned(),
            "#/paths/~1orders~1{id}/parameters/0".to_owned(),
            operation.to_owned(),
            format!("{operation}/servers/0"),
            format!("{operation}/externalDocs"),
            format!("{operation}/requestBody"),
            body.clone(),
            format!("{body}/encoding/file"),
            format!("{body}/examples/one"),
            format!("{operation}/responses"),
            response.clone(),
            format!("{response}/headers/X-Rate"),
            format!("{response}/links/next"),
            format!("{operation}/callbacks/onEvent"),
            format!("{operation}/callbacks/onEvent/{{$request.body#~1url}}"),
            "#/webhooks/created".to_owned(),
            "#/components".to_owned(),
            format!("{schema}/discriminator"),
            format!("{schema}/xml"),
            format!("{schema}/externalDocs"),
            format!("{schema}/properties/lines/items/xml"),
            "#/components/securitySchemes/key".to_owned(),
            oauth.to_owned(),
            format!("{oauth}/flows"),
            format!("{oauth}/flows/implicit"),
            "#/components/pathItems/Shared".to_owned(),
        ]
        .into_iter()
        .map(|object| format!("{object}/planted"))
        .collect::<Vec<_>>();
        expected.sort();

        let mut blockers = three_two_only_constructs(&document);
        blockers.sort();
        assert_eq!(blockers, expected);
    }

    /// The same, for the containers only a 3.2-capable build types.
    ///
    /// Each container is itself a 3.2 construct, so the typed walk reports it
    /// too; what is asserted here is that the field planted inside is reached.
    #[cfg(feature = "openapi32")]
    #[test]
    fn every_extensions_map_a_three_two_container_holds_is_read() {
        let document: Document = serde_json::from_value(serde_json::json!({
            "openapi": "3.2.0",
            "info": {"title": "Orders", "version": "1.0.0"},
            "paths": {"/orders": {
                "query": {"planted": 1},
                "additionalOperations": {"LINK": {"planted": 1}}
            }},
            "components": {
                "mediaTypes": {"Lines": {
                    "planted": 1,
                    "itemSchema": {"xml": {"planted": 1}},
                    "prefixEncoding": [{"planted": 1}],
                    "itemEncoding": {"planted": 1, "encoding": {"part": {"planted": 1}}}
                }},
                "securitySchemes": {"oauth": {"type": "oauth2", "flows": {
                    "deviceAuthorization": {
                        "deviceAuthorizationUrl": "https://example.com/device",
                        "tokenUrl": "https://example.com/token",
                        "scopes": {},
                        "planted": 1
                    }
                }}}
            }
        }))
        .expect("a 3.2 description parses");

        let lines = "#/components/mediaTypes/Lines";
        for planted in [
            "#/paths/~1orders/query/planted".to_owned(),
            "#/paths/~1orders/additionalOperations/LINK/planted".to_owned(),
            format!("{lines}/planted"),
            format!("{lines}/itemSchema/xml/planted"),
            format!("{lines}/prefixEncoding/0/planted"),
            format!("{lines}/itemEncoding/planted"),
            format!("{lines}/itemEncoding/encoding/part/planted"),
            "#/components/securitySchemes/oauth/flows/deviceAuthorization/planted".to_owned(),
        ] {
            let blockers = three_two_only_constructs(&document);
            assert_eq!(
                blockers.iter().filter(|found| **found == planted).count(),
                1,
                "{planted} must be reported once, in {blockers:?}"
            );
        }
    }

    /// An `x-` key is an extension, wherever it sits, and stands in nobody's
    /// way.
    #[test]
    fn a_prefixed_key_is_not_reported() {
        let mut document = super::document();
        document.extensions.insert("x-planted", 1);
        document.info.extensions.insert("x-planted", 1);
        assert_eq!(three_two_only_constructs(&document), [] as [String; 0]);
    }
}

/// What 3.2 relaxed rather than added, which 3.1 cannot express either.
///
/// A response without `description` (REQUIRED in 3.1,
/// `references/3.1.2.md:2009`, optional in 3.2) and a security requirement
/// naming a scheme by URI (`references/3.2.0.md:4685`; 3.1 admits only a
/// declared name, `references/3.1.2.md:4128`) are both absences or values,
/// not fields, so neither walk for 3.2 fields saw them and `emit(V3_1)`
/// relabelled such a document `3.1.2`.
///
/// Ungated: the model holds both in every build.
mod relaxed {
    use crate::{
        emit::downgrade::three_two_only_constructs,
        model::{
            document::{Document, SpecVersion},
            paths::{item::PathItem, method::Method, operation::Operation, template::PathTemplate},
            reference::RefOr,
            response::{Response, Responses},
            security::{SecurityScheme, requirement::SecurityRequirement},
        },
        validate::violation::{Severity, SpecError, Violation},
    };

    /// A document whose one operation answers `200` with `response`.
    fn answering(response: Response, security: Option<SecurityRequirement>) -> Document {
        let mut operation =
            Operation::new("getOrder").with_responses(Responses::new().with(200, response));
        if let Some(requirement) = security {
            operation = operation.with_security(requirement);
        }
        let mut document = super::document();
        document.paths.insert(
            &PathTemplate::parse("/orders").expect("a valid template"),
            PathItem::new().with_operation(Method::Get, operation),
        );
        document
    }

    /// A document 3.1 expresses, which every case below departs from once.
    fn described() -> Document {
        answering(Response::new("ok"), None)
    }

    fn cases() -> Vec<(&'static str, Document, String)> {
        let mut cases = vec![
            (
                "an operation's response",
                answering(Response::default(), None),
                "#/paths/~1orders/get/responses/200/description".to_owned(),
            ),
            (
                "a requirement on an operation",
                answering(
                    Response::new("ok"),
                    Some(SecurityRequirement::scheme("./bearer")),
                ),
                "#/paths/~1orders/get/security/0/.~1bearer".to_owned(),
            ),
            (
                "a requirement on the document",
                described().with_security(SecurityRequirement::scheme(
                    "https://example.com/schemes#/Bearer",
                )),
                "#/security/0/https:~1~1example.com~1schemes#~1Bearer".to_owned(),
            ),
        ];

        let mut defaulted = described();
        let operation = defaulted
            .paths
            .items
            .get_mut("/orders")
            .and_then(|item| item.get.as_mut())
            .expect("the operation inserted above");
        operation.responses.default_response = Some(RefOr::Item(Response::default()));
        cases.push((
            "a default response",
            defaulted,
            "#/paths/~1orders/get/responses/default/description".to_owned(),
        ));

        let mut reusable = described();
        reusable
            .components
            .responses
            .insert("NotFound".to_owned(), RefOr::Item(Response::default()));
        cases.push((
            "a component response",
            reusable,
            "#/components/responses/NotFound/description".to_owned(),
        ));

        cases
    }

    #[test]
    fn each_is_reported_where_it_lives() {
        assert_eq!(three_two_only_constructs(&described()), [] as [String; 0]);
        for (case, document, expected) in cases() {
            assert_eq!(
                three_two_only_constructs(&document),
                vec![expected],
                "{case}"
            );
        }
    }

    #[test]
    fn each_refuses_to_emit_as_three_one() {
        for (case, document, expected) in cases() {
            assert_eq!(
                document.emit(SpecVersion::V3_1),
                Err(SpecError::RequiresV3_2 {
                    blockers: vec![expected]
                }),
                "{case}"
            );
        }
    }

    /// `Validator`'s claim that it agrees with `emit`, held for each case:
    /// what `emit` refuses as 3.1, validating as 3.1 refuses too.
    #[test]
    fn the_validator_refuses_what_emit_refuses() {
        assert_eq!(described().validate(SpecVersion::V3_1), Ok(()));
        for (case, document, _) in cases() {
            assert!(document.validate(SpecVersion::V3_1).is_err(), "{case}");
        }
    }

    /// A name 3.1 can hold is no blocker, declared or not: an undeclared bare
    /// name is a misspelling under either version, which the validator
    /// reports, not something 3.2 expresses.
    #[test]
    fn a_requirement_by_name_is_no_blocker() {
        for document in [
            answering(
                Response::new("ok"),
                Some(SecurityRequirement::scheme("Bearer")),
            ),
            described().with_security(SecurityRequirement::scheme("Bearer")),
        ] {
            assert_eq!(three_two_only_constructs(&document), [] as [String; 0]);

            let mut declared = document.clone();
            declared.components.security_schemes.insert(
                "Bearer".to_owned(),
                RefOr::Item(SecurityScheme::bearer(None)),
            );
            assert_eq!(three_two_only_constructs(&declared), [] as [String; 0]);
        }
    }

    /// A name declared under `components.securitySchemes` is that scheme's
    /// name, however much it looks like a URI, so requiring it is no blocker.
    #[test]
    fn a_declared_name_shaped_like_a_uri_is_no_blocker() {
        for document in [
            answering(
                Response::new("ok"),
                Some(SecurityRequirement::scheme("./bearer")),
            ),
            described().with_security(SecurityRequirement::scheme("./bearer")),
        ] {
            let mut declared = document;
            declared.components.security_schemes.insert(
                "./bearer".to_owned(),
                RefOr::Item(SecurityScheme::bearer(None)),
            );
            assert_eq!(three_two_only_constructs(&declared), [] as [String; 0]);
        }
    }

    /// Validating as 3.1 reports an undescribed component response as the
    /// missing description it is, at the response, not at its `description`.
    #[test]
    fn an_undescribed_component_response_fails_validation_at_the_response() {
        let mut reusable = described();
        reusable
            .components
            .responses
            .insert("NotFound".to_owned(), RefOr::Item(Response::default()));

        assert_eq!(
            reusable.validate(SpecVersion::V3_1),
            Err(vec![Violation {
                location: "#/components/responses/NotFound".to_owned(),
                severity: Severity::Error,
                error: SpecError::MissingResponseDescription,
            }])
        );
    }
}

/// One case per 3.2-only construct, and the exact location it is reported at.
///
/// `properties.rs` checks emission against `three_two_only_constructs` itself:
/// `emit(V3_1)` succeeds exactly when that function returns nothing, and the
/// error carries whatever it returned. So the property agrees with the function
/// by construction, including where the function is wrong. A construct it
/// forgets to look for is a document that silently emits as 3.1 while using a
/// keyword 3.1 has no way to read — and every test in the crate passes.
///
/// These cases are what the property cannot be: each builds a document using
/// exactly one 3.2 construct and states, independently, where that construct
/// lives. The location strings are the product here, since they are what a
/// caller is shown.
#[cfg(feature = "openapi32")]
mod blockers {
    use std::{collections::BTreeSet, fs, path::Path};

    use super::document;
    use crate::{
        emit::downgrade::three_two_only_constructs,
        model::{
            body::{encoding::Encoding, media_type::MediaType},
            components::ComponentName,
            document::{Document, SpecVersion},
            example::Example,
            parameter::{Parameter, ParameterIn, style::Style},
            paths::{item::PathItem, method::Method, operation::Operation, template::PathTemplate},
            reference::RefOr,
            response::{Response, Responses},
            schema::{
                Schema,
                discriminator::Discriminator,
                object::SchemaObject,
                xml::{Xml, XmlNode, XmlNodeType},
            },
            security::{
                SecurityScheme,
                oauth::{OAuthFlow, OAuthFlows},
            },
            server::Server,
            tag::Tag,
        },
        validate::violation::SpecError,
    };

    /// A document holding one operation, with `build` applied to it.
    fn with_operation(build: impl FnOnce(Operation) -> Operation) -> Document {
        let mut document = document();
        let template = PathTemplate::parse("/orders").expect("a valid template");
        document.paths.insert(
            &template,
            PathItem::new().with_operation(Method::Get, build(Operation::default())),
        );
        document
    }

    /// A document whose one operation sends `content` as its request body.
    fn with_request_content(content: MediaType) -> Document {
        with_operation(|operation| {
            operation.with_request_body(crate::model::body::RequestBody::new(
                "application/json",
                content,
            ))
        })
    }

    /// The location a media-type construct is reported at.
    fn in_request_body(field: &str) -> String {
        format!("#/paths/~1orders/get/requestBody/content/application~1json/{field}")
    }

    /// A document defining one security scheme under `Guard`.
    fn with_security_scheme(scheme: SecurityScheme) -> Document {
        let mut document = document();
        document.components.insert_security_scheme(
            &ComponentName::new("Guard").expect("a legal component key"),
            scheme,
        );
        document
    }

    /// The location a security-scheme construct is reported at.
    fn in_security_scheme(field: &str) -> String {
        format!("#/components/securitySchemes/Guard/{field}")
    }

    /// An OAuth 2.0 scheme carrying exactly `flows`.
    fn oauth2(flows: OAuthFlows) -> SecurityScheme {
        SecurityScheme::OAuth2 {
            flows: Box::new(flows),
            oauth2_metadata_url: None,
            description: None,
            deprecated: None,
            extensions: crate::model::extensions::Extensions::new(),
        }
    }

    /// One group per `blockers.push` site in `downgrade.rs`, each holding a row
    /// per construct that site reports.
    ///
    /// Grouped rather than flat so the count below means something: two sites
    /// report three fields apiece from a loop, and a flat list could not be
    /// compared against the sites.
    // Long because it is a table, not a procedure: one row per construct the
    // downgrade reports, and the count below is only meaningful if every one is
    // written out here.
    #[expect(clippy::too_many_lines)]
    fn ledger() -> Vec<Vec<(Document, String)>> {
        vec![
            vec![(
                Document {
                    self_uri: Some("https://example.com/orders".to_owned()),
                    ..document()
                },
                "#/$self".to_owned(),
            )],
            vec![(
                Document {
                    servers: vec![Server {
                        name: Some("eu".to_owned()),
                        ..Server::new("https://example.com")
                    }],
                    ..document()
                },
                "#/servers/0/name".to_owned(),
            )],
            vec![
                (
                    Document {
                        tags: vec![Tag {
                            summary: Some("Orders".to_owned()),
                            ..Tag::new("orders")
                        }],
                        ..document()
                    },
                    "#/tags/0/summary".to_owned(),
                ),
                (
                    Document {
                        tags: vec![Tag::new("orders").with_parent("root")],
                        ..document()
                    },
                    "#/tags/0/parent".to_owned(),
                ),
                (
                    Document {
                        tags: vec![Tag::new("orders").with_kind("nav")],
                        ..document()
                    },
                    "#/tags/0/kind".to_owned(),
                ),
            ],
            vec![(
                {
                    let mut document = document();
                    document.components.media_types.insert(
                        "application/json".to_owned(),
                        RefOr::Item(MediaType::new(Schema::any())),
                    );
                    document
                },
                "#/components/mediaTypes".to_owned(),
            )],
            vec![(
                {
                    let mut document = document();
                    let template = PathTemplate::parse("/orders").expect("a valid template");
                    document.paths.insert(
                        &template,
                        PathItem {
                            query: Some(Box::new(Operation::default())),
                            ..PathItem::new()
                        },
                    );
                    document
                },
                "#/paths/~1orders/query".to_owned(),
            )],
            vec![(
                {
                    let mut document = document();
                    let template = PathTemplate::parse("/orders").expect("a valid template");
                    let mut item = PathItem::new();
                    item.additional_operations
                        .insert("PURGE".to_owned(), Box::new(Operation::default()));
                    document.paths.insert(&template, item);
                    document
                },
                "#/paths/~1orders/additionalOperations".to_owned(),
            )],
            vec![(
                with_operation(|operation| {
                    operation.with_parameter(Parameter::new(
                        "filter",
                        ParameterIn::Querystring,
                        Schema::any(),
                    ))
                }),
                "#/paths/~1orders/get/parameters/0".to_owned(),
            )],
            vec![(
                with_operation(|operation| {
                    operation.with_parameter(
                        Parameter::header("session", Schema::any())
                            .with_style(Style::Cookie, false),
                    )
                }),
                "#/paths/~1orders/get/parameters/0/style".to_owned(),
            )],
            vec![(
                with_operation(|operation| {
                    operation.with_responses(Responses::new().with(
                        200,
                        Response {
                            summary: Some("Created".to_owned()),
                            ..Response::new("ok")
                        },
                    ))
                }),
                "#/paths/~1orders/get/responses/200/summary".to_owned(),
            )],
            vec![
                (
                    with_request_content(MediaType::sequential(Schema::any())),
                    in_request_body("itemSchema"),
                ),
                (
                    with_request_content({
                        let mut content = MediaType::new(Schema::any());
                        content.prefix_encoding = Some(vec![Encoding::new("text/plain")]);
                        content
                    }),
                    in_request_body("prefixEncoding"),
                ),
                (
                    with_request_content({
                        let mut content = MediaType::new(Schema::any());
                        content.item_encoding = Some(Box::new(Encoding::new("text/plain")));
                        content
                    }),
                    in_request_body("itemEncoding"),
                ),
            ],
            // A security scheme's own 3.2 fields. `deprecated` is on all five
            // variants, so one row apiece: a walk that visited only the variant
            // it was written against would pass a single row and still let the
            // other four through.
            vec![
                (
                    with_security_scheme(SecurityScheme::ApiKey {
                        name: "X-Api-Key".to_owned(),
                        location: crate::model::security::ApiKeyLocation::Header,
                        description: None,
                        deprecated: Some(true),
                        extensions: crate::model::extensions::Extensions::new(),
                    }),
                    in_security_scheme("deprecated"),
                ),
                (
                    with_security_scheme(SecurityScheme::Http {
                        scheme: "bearer".to_owned(),
                        bearer_format: None,
                        description: None,
                        deprecated: Some(true),
                        extensions: crate::model::extensions::Extensions::new(),
                    }),
                    in_security_scheme("deprecated"),
                ),
                (
                    with_security_scheme(SecurityScheme::MutualTls {
                        description: None,
                        deprecated: Some(true),
                        extensions: crate::model::extensions::Extensions::new(),
                    }),
                    in_security_scheme("deprecated"),
                ),
                (
                    with_security_scheme(SecurityScheme::OpenIdConnect {
                        open_id_connect_url: "https://auth.example.com/.well-known".to_owned(),
                        description: None,
                        deprecated: Some(true),
                        extensions: crate::model::extensions::Extensions::new(),
                    }),
                    in_security_scheme("deprecated"),
                ),
                (
                    with_security_scheme(SecurityScheme::OAuth2 {
                        flows: Box::new(OAuthFlows::default()),
                        oauth2_metadata_url: None,
                        description: None,
                        deprecated: Some(true),
                        extensions: crate::model::extensions::Extensions::new(),
                    }),
                    in_security_scheme("deprecated"),
                ),
            ],
            vec![(
                with_security_scheme(SecurityScheme::OAuth2 {
                    flows: Box::new(OAuthFlows::default()),
                    oauth2_metadata_url: Some(
                        "https://auth.example.com/.well-known/oauth-authorization-server"
                            .to_owned(),
                    ),
                    description: None,
                    deprecated: None,
                    extensions: crate::model::extensions::Extensions::new(),
                }),
                in_security_scheme("oauth2MetadataUrl"),
            )],
            vec![(
                with_security_scheme(oauth2(OAuthFlows {
                    device_authorization: Some(OAuthFlow::new([(
                        "orders:read".to_owned(),
                        "Read orders".to_owned(),
                    )])),
                    ..OAuthFlows::default()
                })),
                in_security_scheme("flows/deviceAuthorization"),
            )],
            // The URL on a flow 3.1 *can* express, so the flow is not the
            // blocker and the field is. Without this row a walk could report
            // the whole `deviceAuthorization` flow and miss the field wherever
            // it rides on one of the four older flows.
            vec![(
                with_security_scheme(oauth2(OAuthFlows {
                    authorization_code: Some(OAuthFlow {
                        device_authorization_url: Some(
                            "https://auth.example.com/device".to_owned(),
                        ),
                        ..OAuthFlow::new([("orders:read".to_owned(), "Read orders".to_owned())])
                    }),
                    ..OAuthFlows::default()
                })),
                in_security_scheme("flows/authorizationCode/deviceAuthorizationUrl"),
            )],
            // The Encoding Object's own three fields, which share their names
            // with the three the Media Type Object carries. A walk that stops
            // at the media type sees neither the nested `encoding` map nor the
            // two positional fields beneath it.
            vec![
                (
                    with_request_content(
                        MediaType::new(Schema::any()).with_encoding(
                            "part",
                            Encoding {
                                encoding: [("inner".to_owned(), Encoding::new("text/plain"))]
                                    .into_iter()
                                    .collect(),
                                ..Encoding::new("multipart/mixed")
                            },
                        ),
                    ),
                    in_request_body("encoding/part/encoding"),
                ),
                (
                    with_request_content(MediaType::new(Schema::any()).with_encoding(
                        "part",
                        Encoding {
                            prefix_encoding: Some(vec![Encoding::new("text/plain")]),
                            ..Encoding::new("multipart/mixed")
                        },
                    )),
                    in_request_body("encoding/part/prefixEncoding"),
                ),
                (
                    with_request_content(MediaType::new(Schema::any()).with_encoding(
                        "part",
                        Encoding {
                            item_encoding: Some(Box::new(Encoding::new("text/plain"))),
                            ..Encoding::new("multipart/mixed")
                        },
                    )),
                    in_request_body("encoding/part/itemEncoding"),
                ),
            ],
            // The two example fields 3.2 added beside `value`. `data_external`
            // is its own row because `externalValue` is a field 3.1 *can*
            // express, so the value is not the blocker and `dataValue` riding
            // on it is.
            vec![
                (
                    with_request_content(
                        MediaType::new(Schema::any())
                            .with_named_example("e", Example::data(serde_json::json!({"id": 1}))),
                    ),
                    in_request_body("examples/e/dataValue"),
                ),
                (
                    with_request_content(
                        MediaType::new(Schema::any())
                            .with_named_example("e", Example::serialized("id=1")),
                    ),
                    in_request_body("examples/e/serializedValue"),
                ),
                (
                    with_request_content(MediaType::new(Schema::any()).with_named_example(
                        "e",
                        Example::data_external(
                            serde_json::json!({"id": 1}),
                            "https://example.com/e.json",
                        ),
                    )),
                    in_request_body("examples/e/dataValue"),
                ),
            ],
            // Inside a Schema Object, which the walk did not enter at all.
            // Neither name is an `x-` extension, so 3.1 has no way to read
            // either -- even though 3.1 leaves the schema subtree open enough
            // that its own meta-schema does not object.
            vec![
                (
                    with_request_content(MediaType::new(Schema::Object(Box::new(SchemaObject {
                        xml: Some(Xml {
                            node: XmlNode::Type(XmlNodeType::Element),
                            ..Xml::default()
                        }),
                        ..SchemaObject::default()
                    })))),
                    in_request_body("schema/xml/nodeType"),
                ),
                (
                    with_request_content(MediaType::new(Schema::Object(Box::new(SchemaObject {
                        discriminator: Some(Discriminator {
                            default_mapping: Some("#/components/schemas/Fallback".to_owned()),
                            ..Discriminator::new("kind")
                        }),
                        ..SchemaObject::default()
                    })))),
                    in_request_body("schema/discriminator/defaultMapping"),
                ),
            ],
        ]
    }

    #[test]
    fn each_construct_is_reported_at_the_location_it_lives_at() {
        for (document, expected) in ledger().into_iter().flatten() {
            assert_eq!(
                three_two_only_constructs(&document),
                vec![expected],
                "a document using only this construct must report only it"
            );
        }
    }

    /// The blockers reach the caller, rather than only the collector.
    #[test]
    fn a_document_using_one_refuses_to_emit_as_three_one() {
        for (document, expected) in ledger().into_iter().flatten() {
            let error = document
                .emit(SpecVersion::V3_1)
                .expect_err("a 3.2 construct cannot be emitted as 3.1");

            assert_eq!(
                error,
                SpecError::RequiresV3_2 {
                    blockers: vec![expected],
                }
            );
        }
    }

    /// A parameter is located by its index in the array, as a JSON Pointer
    /// addresses it, and a reference before it takes up an index too; its
    /// name is no pointer token, and `a/b~c` would not even be one segment.
    #[test]
    fn a_parameter_is_located_by_its_index() {
        let document = with_operation(|mut operation| {
            operation.parameters = vec![
                RefOr::Ref(crate::model::reference::Ref::parameter("Shared")),
                RefOr::Item(Parameter::new(
                    "a/b~c",
                    ParameterIn::Querystring,
                    Schema::any(),
                )),
            ];
            operation
        });

        assert_eq!(
            three_two_only_constructs(&document),
            ["#/paths/~1orders/get/parameters/1"]
        );
    }

    /// Every wire name the model gates behind `openapi32`, read from `model/`.
    ///
    /// A field is a gate followed, past any attributes and documentation, by a
    /// field declaration; its wire name is its `rename` where it has one and
    /// its identifier otherwise. Gates introducing an enum variant, a match
    /// arm, an `impl` or a function are skipped -- they are not wire names.
    // Long because it is a scanner: each rule it applies is a nested helper
    // stated where it is used, which reads better here than four private
    // functions at module scope with nothing else calling them.
    #[expect(clippy::too_many_lines)]
    fn gated_wire_names() -> BTreeSet<String> {
        const GATE: &str = "#[cfg(feature = \"openapi32\")]";

        fn walk(directory: &Path, names: &mut BTreeSet<String>) {
            let entries = fs::read_dir(directory).expect("the model sources are beside this test");
            for entry in entries.map(|entry| entry.expect("a readable directory entry")) {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, names);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    collect(
                        &fs::read_to_string(&path).expect("a readable source file"),
                        names,
                    );
                }
            }
        }

        fn collect(source: &str, names: &mut BTreeSet<String>) {
            let lines: Vec<&str> = source.lines().map(str::trim).collect();
            for (index, line) in lines.iter().enumerate() {
                if *line != GATE {
                    continue;
                }

                // Step past the attributes and documentation between the gate
                // and whatever it gates, tracking brackets so a `#[serde(..)]`
                // written over several lines is one step rather than several.
                let mut cursor = index + 1;
                let mut depth = 0i32;
                while let Some(current) = lines.get(cursor) {
                    let open = current.matches('[').count() + current.matches('(').count();
                    let close = current.matches(']').count() + current.matches(')').count();
                    let attribute = depth > 0 || current.starts_with("#[");
                    if !attribute && !current.starts_with("//") && !current.is_empty() {
                        break;
                    }
                    depth += i32::try_from(open).expect("a short line")
                        - i32::try_from(close).expect("a short line");
                    cursor += 1;
                }

                let Some(declaration) = lines.get(cursor) else {
                    continue;
                };
                let Some(identifier) = field_identifier(declaration) else {
                    continue;
                };

                // A field only carries its own identifier to the wire when
                // serde drives the type declaring it. `ExampleValue` is the
                // model's one exception: it is a domain enum with no serde
                // derive, converted through `RawExample`, so its `data` field
                // is written as `dataValue` and looking for `data` would ask
                // the downgrade for a name no document ever contains.
                if !declared_in_a_serde_item(&lines, index) {
                    continue;
                }

                let attributes = lines[index + 1..cursor].join(" ");
                names.insert(rename_in(&attributes).unwrap_or_else(|| camel_case(&identifier)));
            }
        }

        /// Whether the type enclosing the gate at `gate` is serde-derived.
        ///
        /// The enclosing type is the nearest `struct` or `enum` header above
        /// the gate, and its derives are the attribute run directly above that
        /// header.
        fn declared_in_a_serde_item(lines: &[&str], gate: usize) -> bool {
            let header = lines[..gate].iter().rposition(|line| {
                let declaration = line.strip_prefix("pub ").unwrap_or(line);
                declaration.starts_with("enum ") || declaration.starts_with("struct ")
            });
            let Some(header) = header else {
                return false;
            };

            lines[..header]
                .iter()
                .rev()
                .take_while(|line| line.starts_with("#[") || line.starts_with("//"))
                .any(|line| line.contains("Serialize"))
        }

        /// The identifier of `line` when it *declares* a field.
        ///
        /// Nothing for a variant, an arm, or any other item a gate may sit
        /// above -- and nothing for a field *initializer*, which shares the
        /// `name: rest` shape. The two are told apart by what follows the
        /// colon: a declaration names a type, an initializer gives a value.
        fn field_identifier(line: &str) -> Option<String> {
            let declaration = line.strip_prefix("pub ").unwrap_or(line);
            let (identifier, rest) = declaration.split_once(": ")?;
            let identifier = identifier.trim();

            let names_a_type = rest.starts_with(|c: char| c.is_ascii_uppercase())
                || ["bool", "u16", "u32", "u64", "f64", "usize", "String"]
                    .iter()
                    .any(|primitive| rest.starts_with(primitive));
            let names_a_field = !identifier.is_empty()
                && identifier.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                && identifier
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_');

            (names_a_type && names_a_field && line.ends_with(',')).then(|| identifier.to_owned())
        }

        /// A field identifier as the wire spells it when no `rename` says
        /// otherwise. Every renamed field in this model is renamed to the
        /// camelCase of its identifier, and a single-word identifier is its own
        /// camelCase -- so this is the same rule read from the other side, and
        /// it is what lets the domain struct and the wire struct that carries
        /// the `rename` agree on one name.
        fn camel_case(identifier: &str) -> String {
            let mut camel = String::with_capacity(identifier.len());
            let mut capitalize = false;
            for character in identifier.chars() {
                if character == '_' {
                    capitalize = true;
                } else if capitalize {
                    camel.extend(character.to_uppercase());
                    capitalize = false;
                } else {
                    camel.push(character);
                }
            }
            camel
        }

        /// The `rename = "..."` value within a run of attributes.
        fn rename_in(attributes: &str) -> Option<String> {
            let (_, rest) = attributes.split_once("rename = \"")?;
            let (value, _) = rest.split_once('"')?;
            Some(value.to_owned())
        }

        let mut names = BTreeSet::new();
        walk(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/model"),
            &mut names,
        );
        assert!(
            !names.is_empty(),
            "the scan found no gated field, so it is measuring nothing"
        );
        names
    }

    /// Every 3.2 field the model can hold is one the downgrade reports.
    ///
    /// The anchor here is the *model*, and that is the whole point. This test
    /// counted `blockers.push` sites in `downgrade.rs` against the ledger,
    /// which proves every blocker has a case -- the converse of what has to
    /// hold. A field added with no blocker is exactly the document that emits
    /// as 3.1 while carrying a keyword 3.1 cannot read, and a reporter counted
    /// against itself can never see one. Five fields had slipped through when
    /// this was written.
    ///
    /// Names are matched against the string literals `downgrade.rs` builds its
    /// locations from, rather than against its source text, so an identifier
    /// that merely happens to share a field's spelling does not satisfy it.
    ///
    /// A name has to be a whole *segment* of some literal, not a substring of
    /// one. Substring matching is how `Server.name` passed this test while
    /// three of the four positions a Server Object hangs in went unread: `name`
    /// is a substring of `#/servers/{index}/name`, so the shortest field names
    /// — `name`, `kind`, `query`, `encoding` — were satisfied by any literal
    /// that happened to contain them. Splitting on `/` costs nothing and makes
    /// the check say what it always meant.
    #[test]
    fn every_three_two_field_is_reported() {
        // Both halves: the entry point holds the document-level segments and
        // `walk.rs` holds every nested one, so reading only the first would
        // let this pass on a fraction of the locations it is counting.
        const REPORTER: &str = concat!(
            include_str!("downgrade.rs"),
            include_str!("downgrade/walk.rs")
        );

        let segments: BTreeSet<&str> = REPORTER
            .split('"')
            .skip(1)
            .step_by(2)
            .flat_map(|literal| literal.split('/'))
            .collect();

        let unreported: Vec<String> = gated_wire_names()
            .into_iter()
            .filter(|name| !segments.contains(name.as_str()))
            .collect();

        assert!(
            unreported.is_empty(),
            "the model gates {unreported:?} behind `openapi32` and the downgrade names \
             none of them as a location segment, so a document carrying one emits as 3.1 \
             with no complaint"
        );
    }

    /// Every construct the downgrade reports is exercised by a ledger row.
    ///
    /// The counterpart to the test above, and the weaker direction: it keeps a
    /// reporting site from losing the case that proves what it says.
    #[test]
    fn every_construct_has_a_case() {
        // Both halves, for the reason the test above gives: every reporting
        // site is in `walk.rs`, so counting only the entry point would count
        // almost none of them and pass by comparing zero against zero.
        const SOURCE: &str = concat!(
            include_str!("downgrade.rs"),
            include_str!("downgrade/walk.rs")
        );

        let sites = SOURCE.matches("blockers.push(").count();
        assert_eq!(
            ledger().len(),
            sites,
            "`downgrade.rs` reports from {sites} site(s) and {} are covered; a construct added \
             without a case is one that can stop being detected, which makes a 3.2 document emit \
             as 3.1 with no complaint",
            ledger().len()
        );
    }
}

/// Every container a 3.2 construct can sit in is one the downgrade walks.
///
/// The ledger beside this proves each construct is *recognised*; this proves
/// each is *reached*. They are different failures with the same consequence,
/// and the second is invisible to the first: a construct with a perfectly good
/// blocker still emits as 3.1 if the walk never arrives at the object holding
/// it. The walk reached `paths` and `components.securitySchemes` and nothing
/// else, so a webhook, a reusable component, a hoisted path-item parameter, a
/// callback and a `default` response were all exempt.
///
/// One planted construct per container, chosen for being unambiguous rather
/// than for being interesting -- what is under test is the route to it.
#[cfg(feature = "openapi32")]
mod reach {
    use super::document;
    use crate::model::{
        body::{RequestBody, encoding::Encoding, media_type::MediaType},
        callback::Callback,
        components::ComponentName,
        document::{Document, SpecVersion},
        example::Example,
        parameter::{Parameter, ParameterIn, header::Header},
        paths::{item::PathItem, method::Method, operation::Operation, template::PathTemplate},
        reference::RefOr,
        response::{Response, Responses},
        schema::Schema,
    };

    /// A component key, which every case below needs and none varies.
    fn key() -> ComponentName {
        ComponentName::new("Reused").expect("a legal component key")
    }

    /// A response carrying the 3.2 `summary` field.
    fn summarised() -> Response {
        Response {
            summary: Some("The order".to_owned()),
            ..Response::new("ok")
        }
    }

    /// A path item whose one operation answers with [`summarised`].
    fn item_with_summarised_response() -> PathItem {
        PathItem::new().with_operation(
            Method::Get,
            Operation {
                responses: Responses::new().with(200, summarised()),
                ..Operation::default()
            },
        )
    }

    /// A media type describing a sequential body, which is 3.2-only.
    fn sequential() -> MediaType {
        MediaType::sequential(Schema::any())
    }

    // Long for the reason `ledger` above is: one row per container, written
    // out rather than generated, because the count of them is the coverage.
    #[expect(clippy::too_many_lines)]
    fn cases() -> Vec<(&'static str, Document, String)> {
        let mut cases = Vec::new();
        let orders = PathTemplate::parse("/orders").expect("a valid template");

        cases.push((
            "webhooks",
            {
                let mut document = document();
                document
                    .webhooks
                    .insert("orderPlaced".to_owned(), item_with_summarised_response());
                document
            },
            "#/webhooks/orderPlaced/get/responses/200/summary".to_owned(),
        ));

        cases.push((
            "components.pathItems",
            {
                let mut document = document();
                document
                    .components
                    .path_items
                    .insert("Shared".to_owned(), item_with_summarised_response());
                document
            },
            "#/components/pathItems/Shared/get/responses/200/summary".to_owned(),
        ));

        cases.push((
            "components.responses",
            {
                let mut document = document();
                document
                    .components
                    .responses
                    .insert(key().to_string(), RefOr::Item(summarised()));
                document
            },
            "#/components/responses/Reused/summary".to_owned(),
        ));

        cases.push((
            "components.parameters",
            {
                let mut document = document();
                document.components.parameters.insert(
                    key().to_string(),
                    RefOr::Item(Parameter::new("q", ParameterIn::Querystring, Schema::any())),
                );
                document
            },
            "#/components/parameters/Reused".to_owned(),
        ));

        cases.push((
            "components.requestBodies",
            {
                let mut document = document();
                document.components.request_bodies.insert(
                    key().to_string(),
                    RefOr::Item(RequestBody::new("application/json", sequential())),
                );
                document
            },
            "#/components/requestBodies/Reused/content/application~1json/itemSchema".to_owned(),
        ));

        cases.push((
            "components.headers",
            {
                let mut document = document();
                document.components.headers.insert(
                    key().to_string(),
                    RefOr::Item(Header::with_content("application/json", sequential())),
                );
                document
            },
            "#/components/headers/Reused/content/application~1json/itemSchema".to_owned(),
        ));

        cases.push((
            "components.examples",
            {
                let mut document = document();
                document
                    .components
                    .examples
                    .insert(key().to_string(), RefOr::Item(Example::serialized("id=1")));
                document
            },
            "#/components/examples/Reused/serializedValue".to_owned(),
        ));

        cases.push((
            "components.callbacks",
            {
                let mut document = document();
                let mut callback = Callback::new();
                callback.items.insert(
                    "{$request.body#/url}".to_owned(),
                    RefOr::Item(item_with_summarised_response()),
                );
                document
                    .components
                    .callbacks
                    .insert(key().to_string(), RefOr::Item(callback));
                document
            },
            "#/components/callbacks/Reused/{$request.body#~1url}/get/responses/200/summary"
                .to_owned(),
        ));

        cases.push((
            "pathItem.parameters",
            {
                let mut document = document();
                document.paths.insert(
                    &orders,
                    PathItem {
                        parameters: vec![RefOr::Item(Parameter::new(
                            "q",
                            ParameterIn::Querystring,
                            Schema::any(),
                        ))],
                        ..PathItem::new()
                    },
                );
                document
            },
            "#/paths/~1orders/parameters/0".to_owned(),
        ));

        cases.push((
            "operation.callbacks",
            {
                let mut document = document();
                let mut callback = Callback::new();
                callback.items.insert(
                    "{$request.body#/url}".to_owned(),
                    RefOr::Item(item_with_summarised_response()),
                );
                document.paths.insert(
                    &orders,
                    PathItem::new().with_operation(
                        Method::Get,
                        Operation {
                            callbacks: [("onData".to_owned(), RefOr::Item(callback))]
                                .into_iter()
                                .collect(),
                            ..Operation::default()
                        },
                    ),
                );
                document
            },
            "#/paths/~1orders/get/callbacks/onData/{$request.body#~1url}/get/responses/200/summary"
                .to_owned(),
        ));

        cases.push((
            "responses.default",
            {
                let mut document = document();
                document.paths.insert(
                    &orders,
                    PathItem::new().with_operation(
                        Method::Get,
                        Operation {
                            responses: Responses::new().with_default(summarised()),
                            ..Operation::default()
                        },
                    ),
                );
                document
            },
            "#/paths/~1orders/get/responses/default/summary".to_owned(),
        ));

        cases.push((
            "encoding.headers",
            {
                let part = Encoding::new("text/plain").with_header(
                    "X-Part",
                    Header::with_content("application/json", sequential()),
                );
                let form = MediaType::new(Schema::any()).with_encoding("file", part);
                let mut document = document();
                document.paths.insert(
                    &orders,
                    PathItem::new().with_operation(
                        Method::Post,
                        Operation::default()
                            .with_request_body(RequestBody::new("multipart/form-data", form)),
                    ),
                );
                document
            },
            "#/paths/~1orders/post/requestBody/content/multipart~1form-data/encoding/file/headers/\
             X-Part/content/application~1json/itemSchema"
                .to_owned(),
        ));

        cases
    }

    #[test]
    fn every_container_is_walked() {
        for (container, document, expected) in cases() {
            assert_eq!(
                crate::emit::downgrade::three_two_only_constructs(&document),
                vec![expected],
                "a 3.2 construct in `{container}` must be found and reported there"
            );
        }
    }

    /// A response key the validator refuses is still located escaped, per
    /// RFC 6901, at the spelling `InvalidResponseKey` reports it under.
    #[test]
    fn a_refused_response_key_is_escaped_in_the_blocker() {
        let mut responses = Responses::new();
        responses
            .responses
            .insert("2/0".to_owned(), RefOr::Item(summarised()));
        let mut document = document();
        document.paths.insert(
            &PathTemplate::parse("/a").expect("a valid template"),
            PathItem::new().with_operation(
                Method::Get,
                Operation {
                    responses,
                    ..Operation::default()
                },
            ),
        );

        let key = crate::validate::Validator::new(SpecVersion::V3_1)
            .validate(&document)
            .into_iter()
            .find(|violation| {
                matches!(
                    violation.error,
                    crate::validate::violation::SpecError::InvalidResponseKey { .. }
                )
            })
            .expect("the key is refused")
            .location;
        assert_eq!(key, "#/paths/~1a/get/responses/2~10");
        assert_eq!(
            crate::emit::downgrade::three_two_only_constructs(&document),
            vec![format!("{key}/summary")]
        );
    }

    #[test]
    fn a_construct_in_any_container_refuses_to_emit_as_three_one() {
        for (container, document, _) in cases() {
            document.emit(SpecVersion::V3_1).expect_err(container);
        }
    }
}

/// Every position a 3.2 *field* can occupy is one the downgrade reads.
///
/// `reach` above plants one construct per container and proves the walk
/// arrives; this fixes the container and varies the *position within it*. The
/// two fail differently, and the second is invisible to the first: a walk can
/// reach an object and still never read the field, because reading it is a
/// separate line from arriving at it.
///
/// `Server.name` is the field that shows the difference. A Server Object hangs
/// in four places — the document root, a Path Item, an Operation and a Link —
/// and only the first was read, so a `name` written in any of the other three
/// emitted under `openapi: 3.1.2` carrying a field 3.1 does not define. The
/// 3.1 meta-schema sets `unevaluatedProperties: false` on `$defs/server`, so
/// what came out was not merely over-described; it was invalid.
///
/// `every_three_two_field_is_reported` could not see this. It asks whether a
/// gated wire name appears among `downgrade.rs`'s string literals, and `name`
/// is a substring of `#/servers/{index}/name` — so the field counted as
/// reported on the strength of the one position that did read it.
#[cfg(feature = "openapi32")]
mod positions {
    use super::document;
    use crate::model::{
        document::{Document, SpecVersion},
        link::Link,
        paths::{item::PathItem, method::Method, operation::Operation, template::PathTemplate},
        reference::RefOr,
        response::{Response, Responses},
        server::Server,
    };

    /// A server carrying the 3.2 `name`, and nothing else 3.2.
    fn named() -> Server {
        Server {
            name: Some("production".to_owned()),
            ..Server::new("https://api.example.com")
        }
    }

    /// One case per position, written out rather than generated: the count of
    /// them is the coverage, as it is in `reach`.
    fn cases() -> Vec<(&'static str, Document, String)> {
        let orders = PathTemplate::parse("/orders").expect("a valid template");
        let mut cases = Vec::new();

        cases.push((
            "the document root",
            {
                let mut document = document();
                document.servers.push(named());
                document
            },
            "#/servers/0/name".to_owned(),
        ));

        cases.push((
            "a path item",
            {
                let mut document = document();
                document.paths.insert(
                    &orders,
                    PathItem {
                        servers: vec![named()],
                        ..PathItem::new()
                    },
                );
                document
            },
            "#/paths/~1orders/servers/0/name".to_owned(),
        ));

        cases.push((
            "an operation",
            {
                let mut document = document();
                document.paths.insert(
                    &orders,
                    PathItem::new().with_operation(
                        Method::Get,
                        Operation {
                            servers: vec![named()],
                            ..Operation::default()
                        },
                    ),
                );
                document
            },
            "#/paths/~1orders/get/servers/0/name".to_owned(),
        ));

        cases.push((
            "a link on a response",
            {
                let mut document = document();
                // `Link::target` is private, so the update syntax the other
                // cases use is unavailable; `server` is a public field.
                let mut link = Link::to_operation("getOrder");
                link.server = Some(named());
                let response = Response {
                    links: [("next".to_owned(), RefOr::Item(link))]
                        .into_iter()
                        .collect(),
                    ..Response::new("ok")
                };
                document.paths.insert(
                    &orders,
                    PathItem::new().with_operation(
                        Method::Get,
                        Operation {
                            responses: Responses::new().with(200, response),
                            ..Operation::default()
                        },
                    ),
                );
                document
            },
            "#/paths/~1orders/get/responses/200/links/next/server/name".to_owned(),
        ));

        cases
    }

    #[test]
    fn every_position_a_server_hangs_in_is_read() {
        for (position, document, expected) in cases() {
            assert_eq!(
                crate::emit::downgrade::three_two_only_constructs(&document),
                vec![expected],
                "a 3.2 `Server.name` in {position} must be found and reported there"
            );
        }
    }

    #[test]
    fn a_named_server_in_any_position_refuses_to_emit_as_three_one() {
        for (position, document, _) in cases() {
            document.emit(SpecVersion::V3_1).expect_err(position);
        }
    }
}

/// What the schema walk reports wherever a schema's serialization holds an
/// `xml` member with `nodeType` or a `discriminator` member with
/// `defaultMapping`, typed or not, and in the order it reports them.
///
/// Pinned exactly, order included, because the walk reads the serialized
/// schema: unknown keywords, extensions and a property named `xml` all count,
/// and the members of an object are read in key order, a schema's own before
/// its subschemas'. Instance data is the exception: what `default`, `const`,
/// `enum`, `examples` and `example` hold is any JSON in 3.1 too.
#[cfg(feature = "openapi32")]
mod serialized_schema {
    use serde_json::{Value, json};

    use crate::{
        emit::downgrade::three_two_only_constructs,
        model::document::{Document, SpecVersion},
    };

    /// A document whose one component schema is `schema`.
    fn with_schema(schema: &Value) -> Document {
        serde_json::from_value(json!({
            "openapi": "3.1.2",
            "info": {"title": "Orders", "version": "1.0.0"},
            "paths": {},
            "components": {"schemas": {"S": schema}}
        }))
        .expect("a schema the model reads")
    }

    fn cases() -> Vec<(Value, Vec<&'static str>)> {
        vec![
            (
                json!({
                    "default": {"xml": {"nodeType": "element"}},
                    "xml": {"nodeType": "element"}
                }),
                vec!["xml/nodeType"],
            ),
            (
                json!({
                    "enum": [{"xml": {"nodeType": "element"}}],
                    "xml": {"nodeType": "element"}
                }),
                vec!["xml/nodeType"],
            ),
            (
                json!({
                    "examples": [{"xml": {"nodeType": "element"}}],
                    "xml": {"nodeType": "element"}
                }),
                vec!["xml/nodeType"],
            ),
            (
                json!({
                    "example": {"xml": {"nodeType": "element"}},
                    "xml": {"nodeType": "element"}
                }),
                vec!["xml/nodeType"],
            ),
            (
                json!({"properties": {
                    "default": {"xml": {"nodeType": "element"}},
                    "enum": {"discriminator": {
                        "propertyName": "kind",
                        "defaultMapping": "x"
                    }}
                }}),
                vec![
                    "properties/default/xml/nodeType",
                    "properties/enum/discriminator/defaultMapping",
                ],
            ),
            (
                json!({"allOf": [{
                    "const": {"xml": {"nodeType": "text"}},
                    "items": {"xml": {"nodeType": "text"}}
                }]}),
                vec!["allOf/0/items/xml/nodeType"],
            ),
            (
                json!({"x-vendor": {"xml": {"nodeType": "x"}}}),
                vec!["x-vendor/xml/nodeType"],
            ),
            (
                json!({"$defs": {"discriminator": {"defaultMapping": "y"}}}),
                vec!["$defs/discriminator/defaultMapping"],
            ),
            (
                json!({"properties": {"xml": {"nodeType": "element"}}}),
                vec!["properties/xml/nodeType"],
            ),
            (
                json!({"xml": {"x-a": {"discriminator": {"defaultMapping": "y"}}}}),
                vec!["xml/x-a/discriminator/defaultMapping"],
            ),
            (
                json!({"externalDocs": {
                    "url": "https://example.com",
                    "x-a": {"xml": {"nodeType": "z"}}
                }}),
                vec!["externalDocs/x-a/xml/nodeType"],
            ),
            (
                json!({"discriminator": {
                    "propertyName": "kind",
                    "x-a": {"xml": {"nodeType": "z"}}
                }}),
                vec!["discriminator/x-a/xml/nodeType"],
            ),
            (
                json!({"properties": {
                    "b": {"xml": {"nodeType": "element"}},
                    "a": {"xml": {"nodeType": "element"}}
                }}),
                vec!["properties/a/xml/nodeType", "properties/b/xml/nodeType"],
            ),
            (
                json!({
                    "allOf": [{"xml": {"nodeType": "text"}}],
                    "xml": {"nodeType": "element"}
                }),
                vec!["xml/nodeType", "allOf/0/xml/nodeType"],
            ),
        ]
    }

    /// More cases: what an array holds, and where a member is a keyword rather
    /// than a name.
    fn nested_cases() -> Vec<(Value, Vec<&'static str>)> {
        vec![
            (
                json!({"x-vendor": [{"xml": {"nodeType": "x"}}]}),
                vec!["x-vendor/0/xml/nodeType"],
            ),
            // A keyword holding one schema holds keywords, not names, so the
            // instance data there is not read.
            (
                json!({"items": {
                    "default": {"xml": {"nodeType": "element"}},
                    "xml": {"nodeType": "element"}
                }}),
                vec!["items/xml/nodeType"],
            ),
            // A property named like a name map is still one schema.
            (
                json!({"properties": {"properties": {
                    "default": {"xml": {"nodeType": "element"}},
                    "xml": {"nodeType": "element"}
                }}}),
                vec!["properties/properties/xml/nodeType"],
            ),
        ]
    }

    #[test]
    fn each_serialized_construct_is_reported_where_and_in_the_order_it_was() {
        for (schema, expected) in cases().into_iter().chain(nested_cases()) {
            let expected: Vec<String> = expected
                .iter()
                .map(|pointer| format!("#/components/schemas/S/{pointer}"))
                .collect();
            assert_eq!(
                three_two_only_constructs(&with_schema(&schema)),
                expected,
                "{schema}"
            );
        }
    }

    /// Each instance-data keyword holding both members at every depth, on the
    /// schema itself and on a subschema.
    fn instance_data() -> Vec<Value> {
        let held = json!({
            "xml": {"nodeType": "element"},
            "discriminator": {"defaultMapping": "x"},
            "properties": {"a": {"xml": {"nodeType": "text"}}}
        });
        let mut schemas: Vec<Value> = ["default", "const", "example"]
            .into_iter()
            .map(|keyword| json!({ keyword: held }))
            .chain(
                ["enum", "examples"]
                    .into_iter()
                    .map(|keyword| json!({ keyword: [held] })),
            )
            .collect();
        schemas.push(json!({"items": {"default": held}}));
        schemas
    }

    /// 3.1 reads what an instance-data keyword holds as any JSON, so nothing
    /// in it is a 3.2 construct and the document emits as 3.1.
    #[test]
    fn instance_data_holding_either_member_emits_as_three_one() {
        for schema in instance_data() {
            let document = with_schema(&schema);
            assert_eq!(
                three_two_only_constructs(&document),
                Vec::<String>::new(),
                "{schema}"
            );
            assert!(document.emit(SpecVersion::V3_1).is_ok(), "{schema}");
        }
    }

    /// A schema holding neither member anywhere reports nothing, however
    /// much else it holds.
    #[test]
    fn a_schema_holding_neither_member_reports_nothing() {
        let schema = json!({
            "type": "object",
            "default": {"xml": {"name": "a"}, "discriminator": "b"},
            "properties": {"xml": {"type": "string"}, "kind": {"const": "a"}},
            "xml": {"name": "order"},
            "discriminator": {"propertyName": "kind", "mapping": {"a": "#/x"}},
            "x-vendor": {"nodeType": "element"}
        });
        assert_eq!(
            three_two_only_constructs(&with_schema(&schema)),
            Vec::<String>::new()
        );
    }
}
