//! Every request body codec, and the three shapes binary content takes.
//!
//! Run it with the non-default codecs on:
//!
//! ```text
//! cargo run -p kynos --example payloads --features form,multipart
//! ```
//!
//! Five things are worth noticing:
//!
//! * **One codec is one type.** `Json<T>`, `Form<T>`, `MultipartForm<T>`,
//!   `Text` and `Binary<M>` each name their media type, so the operation's
//!   `content` map follows from the signature. There is no codec that decides
//!   at run time what it decoded.
//! * **`OneOf` needs proof that two bodies are distinguishable.** `Alternative`
//!   is implemented per codec pair, never blanket, so `OneOf<Json<A>,
//!   Json<B>>` fails to compile. Two bodies sharing a media type would make
//!   dispatch order observable, and no description can say "whichever the
//!   router tried first".
//! * **Binary takes three shapes, decided by where the bytes sit.** They are
//!   normative in [`docs/schema.md`](../../../docs/schema.md#binary-content),
//!   and all three appear below. None of them is `format: binary`: that is the
//!   OAS 3.0 spelling, and 3.1 replaced it with `contentEncoding` and
//!   `contentMediaType`. Binary itself is fully in scope.
//! * **A media type is a marker type.** `MediaType` has no `dyn` form and no
//!   registry, so a vendor type is a unit struct and one associated constant —
//!   see `Manifest` below. A marker naming a `+json` type also carries a
//!   *decoded* document through `JsonAs<M, T>`, which is how
//!   `/products/imports` reads two versions of one document, and a `text/*`
//!   marker carries decoded text through `TextAs<M>`, which is how
//!   `/products/catalog` reads and writes CSV beside JSON.
//! * **Each operation caps its own body.** A note and a batch of images are
//!   not the same size, so `BodySize` is mounted per operation, sized from
//!   what that body can legitimately hold. There is no router-wide default
//!   with an override: both limits would answer 413, and the pair is refused,
//!   by the compiler or as the router is built, because a client could not
//!   tell which of them replied. Nothing is capped unless something says so,
//!   since a default limit would add a 413 the service never promised.
//!
//! Kynos ships no base64 wrapper, because binary in a *text* format is a
//! property of the field rather than of the body. `Thumbnail` says so on its
//! field, with `content_encoding` and `content_media_type`.

use std::{net::Ipv4Addr, time::Duration};

use kynos::{
    error::rejection::NegotiationRejection,
    extract::body::{
        OneOf, binary::Binary, form::Form, json_as::JsonAs, multipart::MultipartForm, text::Text,
        text_as::TextAs,
    },
    http::media::{MediaType, Png},
    middleware::limits::body_size::BodySize,
    prelude::*,
    response::negotiate::{Accept, Negotiated},
    server::Server,
};
use serde::{Deserialize, Serialize};

/// A vendor media type this service defines.
///
/// A marker rather than a string, so a typo is a compile error and the type
/// appears in the operation's `content` key.
struct Manifest;

impl MediaType for Manifest {
    const MEDIA_TYPE: &'static str = "application/vnd.example.manifest+json";
}

/// An image thumbnail carried inside a JSON document.
///
/// The third binary shape: bytes embedded in a text format. `type: string` with
/// `contentEncoding: base64`, which is what a consumer needs to decode it —
/// there is no `format` involved, because 3.1 moved encoding out of `format`
/// entirely.
///
/// `contentMediaType` names what the *decoded* bytes are, which is a different
/// question from what the enclosing body is. The `maxLength` is counted in
/// characters, because this is the encoded form; for raw binary the same
/// keyword counts octets.
#[derive(Schema, Serialize, Deserialize)]
struct Thumbnail(
    #[schema(
        content_encoding = "base64",
        content_media_type = "image/png",
        max_length = 1_398_101
    )]
    String,
);

/// A product, as JSON.
#[derive(Schema, Serialize, Deserialize)]
struct Product {
    id: u64,
    name: String,
    /// Binary in a text format, and the only place `contentEncoding` belongs.
    thumbnail: Option<Thumbnail>,
}

/// The same product as an HTML form submission.
///
/// A separate type rather than the same one, because a form encodes scalars and
/// a nested `thumbnail` object has no faithful form representation. Saying that
/// in the type is better than emitting a schema the encoding cannot honour.
#[derive(Schema, Serialize, Deserialize)]
struct ProductForm {
    id: u64,
    name: String,
}

/// An uploaded product image with its metadata.
///
/// Each field becomes a part with its own `Encoding`. There is no
/// dynamic-part iterator: a handler accepting arbitrary part names cannot
/// describe them, so a variable number of uploads is one `Vec<FilePart>` field.
///
/// No serde derives: a multipart body is decoded part by part rather than
/// through a `Deserializer`, so `MultipartForm` is what says how the parts
/// travel — in both directions, from this one declaration — and `Schema` what
/// puts them in the description. Both still read serde's attributes, so
/// `default` is how a field says its part may be left out: an empty `images`
/// is written as no part at all, so the description must not require one.
///
/// A text part is any `ParamValue`, read and written as the text a query
/// parameter of that type would be: `angle` is a closed vocabulary, and a part
/// naming no variant is a 422 at `/angle`.
#[allow(dead_code)]
#[derive(Schema, MultipartForm)]
struct Upload {
    name: String,
    angle: Angle,
    #[serde(default)]
    #[schema(max_items = 8)]
    images: Vec<kynos::extract::body::multipart::FilePart>,
}

/// Which side of the product the images show.
#[derive(Schema, Serialize, Deserialize, kynos::ParamValue)]
#[serde(rename_all = "snake_case")]
enum Angle {
    Front,
    Back,
}

/// Accepts a product as JSON, or as a form.
///
/// `OneOf` compiles because the two media types are distinct and `Alternative`
/// says so. Both arms appear in the operation's `content` map, and a request
/// carrying neither media type is a documented 415.
#[kynos::post("/products")]
async fn create_product(body: OneOf<Json<Product>, Form<ProductForm>>) -> NoContent {
    // Which arm arrived is a `match`, not a media-type string comparison: the
    // decision was made while decoding, and this is where it lands.
    match body {
        OneOf::Left(Json(product)) => println!("json: {}", product.name),
        OneOf::Right(Form(form)) => println!("form: {}", form.name),
    }

    NoContent
}

/// Accepts a plain-text note.
#[kynos::post("/products/notes")]
async fn create_note(Text(note): Text) -> NoContent {
    println!("note of {} bytes", note.len());
    NoContent
}

/// Accepts an image upload.
#[kynos::post("/products/images")]
async fn upload_images(MultipartForm(upload): MultipartForm<Upload>) -> NoContent {
    println!("upload: {} ({})", upload.name, upload.angle);
    for image in &upload.images {
        println!("image of {} bytes", image.bytes.len());
    }

    NoContent
}

/// Accepts a raw PNG.
///
/// The first binary shape: a raw message body emits **no `type` at all**,
/// because raw binary sits outside JSON Schema's type system. The media type is
/// the `content` key, so `contentMediaType` would only repeat it — which is the
/// second shape, and the reason this schema is empty rather than wrong.
///
/// `Binary` is a named struct rather than a newtype, because `M` is a marker
/// with no value: the handler binds the whole thing and calls `into_inner`.
#[kynos::put("/products/{id}/image")]
async fn replace_image(Path(path): Path<ProductPath>, body: Binary<Png>) -> NoContent {
    println!("{}: {} bytes of png", path.id, body.into_inner().len());
    NoContent
}

/// Accepts a vendor manifest, or a plain-text one.
///
/// `Binary<M>` is generic over the marker, so a new media type costs a unit
/// struct. What this pair cannot be is *two* `Binary`s: both media types would
/// come from a marker, and nothing at the implementation site could tell
/// `Binary<Manifest>` beside `Binary<Pdf>` from `Binary<Pdf>` beside itself.
/// `Text` fixes its media type in its type, which is what makes this provable.
#[kynos::post("/products/manifests")]
async fn upload_manifest(body: OneOf<Binary<Manifest>, Text>) -> NoContent {
    match body {
        OneOf::Left(manifest) => println!("vendor manifest: {} bytes", manifest.into_inner().len()),
        OneOf::Right(Text(manifest)) => println!("plain manifest: {} bytes", manifest.len()),
    }

    NoContent
}

/// The first version of the product document, as its own media type.
///
/// The version sits in the subtype rather than in a parameter. A request does
/// not have to repeat a parameter its marker declares, so `; version=1` and
/// `; version=2` would both match a bare request, and `OneOf` refuses that
/// pair at compile time.
struct ProductV1;

impl MediaType for ProductV1 {
    const MEDIA_TYPE: &'static str = "application/vnd.example.product.v1+json";
}

/// The second version, which added a price.
struct ProductV2;

impl MediaType for ProductV2 {
    const MEDIA_TYPE: &'static str = "application/vnd.example.product.v2+json";
}

/// A product as version 2 of the document carries it.
#[derive(Clone, Schema, Serialize, Deserialize)]
struct PricedProduct {
    id: u64,
    name: String,
    price_cents: u64,
}

/// Accepts either version of a product document, told apart by media type.
///
/// `JsonAs<M, T>` is `Json<T>` under the media type `M` names, which must be
/// `application/json` or a `+json` type. It has the same decoder and the same
/// 400 and 422, and it puts `T`'s schema under the `content` key `M` names.
/// Each version is its own arm, so neither type grows optional fields to fit
/// the other. A request sent as plain `application/json` gets a 415.
#[kynos::post("/products/imports")]
async fn import_product(
    body: OneOf<JsonAs<ProductV1, ProductForm>, JsonAs<ProductV2, PricedProduct>>,
) -> NoContent {
    match body {
        OneOf::Left(v1) => println!("v1: {}", v1.into_inner().name),
        OneOf::Right(v2) => {
            let product = v2.into_inner();
            println!("v2: {} at {} cents", product.name, product.price_cents);
        }
    }

    NoContent
}

/// CSV, declared here rather than shipped by Kynos.
///
/// A `text/*` marker also carries *decoded* text through `TextAs<M>`. It states
/// no charset, so a request may add `charset=utf-8` and a response states it.
struct Csv;

impl MediaType for Csv {
    const MEDIA_TYPE: &'static str = "text/csv";
}

/// A whole catalogue of products, as one JSON document.
struct Catalog;

impl MediaType for Catalog {
    const MEDIA_TYPE: &'static str = "application/vnd.example.catalog+json";
}

/// What both representations of the catalogue are offered under, in the order
/// an equal `Accept` ranking breaks toward.
type CatalogFormats = (JsonAs<Catalog, Vec<PricedProduct>>, TextAs<Csv>);

/// Accepts a catalogue as CSV, or as JSON.
///
/// `TextAs<M>` is `Text` under the `text/*` type `M` names: the same UTF-8
/// decode and the same 400 for other bytes, and a `string` under `M`'s
/// `content` key. A marker outside `text/*`, or stating another charset, fails
/// the build, since UTF-8 is the only text Kynos decodes. Splitting the rows
/// is the handler's, since Kynos ships no CSV parser.
#[kynos::post("/products/catalog")]
async fn import_catalog(
    body: OneOf<TextAs<Csv>, JsonAs<Catalog, Vec<PricedProduct>>>,
) -> NoContent {
    match body {
        OneOf::Left(csv) => {
            let rows = csv.into_inner().lines().skip(1).count();
            println!("csv: {rows} products");
        }
        OneOf::Right(json) => println!("json: {} products", json.into_inner().len()),
    }

    NoContent
}

/// Serves the catalogue as whichever of the two the client's `Accept` prefers.
#[kynos::get("/products/catalog")]
async fn export_catalog(
    accept: Accept<CatalogFormats>,
) -> Result<Negotiated<CatalogFormats>, NegotiationRejection> {
    let catalog = vec![PricedProduct {
        id: 1,
        name: "lamp".to_owned(),
        price_cents: 4_200,
    }];

    accept.respond_with(
        &catalog,
        (
            |catalog: &Vec<PricedProduct>| JsonAs::new(catalog.clone()),
            |catalog: &Vec<PricedProduct>| {
                let rows = catalog.iter().map(|product| {
                    format!("{},{},{}\n", product.id, product.name, product.price_cents)
                });
                TextAs::new(
                    std::iter::once("id,name,price_cents\n".to_owned())
                        .chain(rows)
                        .collect::<String>(),
                )
            },
        ),
    )
}

/// What `/products/{id}/image` captures.
#[allow(dead_code)]
#[derive(Schema, PathParams)]
struct ProductPath {
    id: u64,
}

const KIB: u64 = 1_024;
const MIB: u64 = 1_024 * KIB;

#[tokio::main]
async fn main() -> kynos::Result<()> {
    // One limit per operation, each mounted on the endpoint itself. `.0` is
    // the one operation a single-name `routes!` produces, and its own
    // interceptors are the innermost of any a group or router adds.
    let router = Router::<()>::new().mount((
        // The thumbnail's `maxLength` alone is 1.4 MB of base64, so a cap below
        // that would refuse bodies the schema accepts.
        kynos::routes![create_product]
            .0
            .intercept(BodySize::new(2 * MIB)),
        kynos::routes![create_note]
            .0
            .intercept(BodySize::new(16 * KIB)),
        // A budget rather than a derivation: `Upload` bounds how many images
        // arrive, not how large each is, so this allows `max_items = 8` of the
        // megabyte `replace_image` takes, plus room for each part's headers.
        // The largest body here also gets a deadline: all of it must arrive
        // within a minute, or the client is answered 408. Unlike a `Timeout`,
        // it leaves the handler unbounded once the body is in.
        kynos::routes![upload_images]
            .0
            .intercept(BodySize::new(8 * MIB + 64 * KIB).deadline(Duration::from_secs(60))),
        // A megabyte, which is what the thumbnail's `maxLength` decodes to: one
        // image size across all three binary shapes.
        kynos::routes![replace_image]
            .0
            .intercept(BodySize::new(MIB)),
        kynos::routes![upload_manifest]
            .0
            .intercept(BodySize::new(64 * KIB)),
        // No thumbnail in either version, so a product document is small.
        kynos::routes![import_product]
            .0
            .intercept(BodySize::new(16 * KIB)),
        // A catalogue is many products, in either format.
        kynos::routes![import_catalog]
            .0
            .intercept(BodySize::new(MIB)),
        kynos::routes![export_catalog],
    ));

    let document = router.openapi()?;
    println!("{}", document.to_json()?);

    Server::new(router.build(())?)
        .bind((Ipv4Addr::UNSPECIFIED, 3000))
        .serve()
        .await?;
    Ok(())
}
