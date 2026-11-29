//! `include`'s `From` is generic over what converts into the shared enum, so
//! a `From` of one type beside it is refused where that type converts, and
//! where the type's own crate could still make it convert: a foreign type
//! beside a foreign shared type, or beside a shared enum whose own `include`
//! holds one. A `subset_of` naming both the shared enum and the enum including
//! it, and a `variant_of` taking a variant of the shared enum beside its
//! `include`, overlap it the same way.
//!
//! The controls are `IncludesNested`, `IncludesForeign`,
//! `IncludesNestedForeign`, `IncludesBesideForeign` and `SharedSubset` in
//! `tests/derives.rs`.

use kynos::{ApiError, error::rejection::AuthRejection};

#[derive(Debug, thiserror::Error, ApiError)]
#[error("the store failed")]
#[problem(status = 500)]
struct StoreError;

#[derive(Debug, thiserror::Error, ApiError)]
enum ServerError {
    #[error("the server is draining")]
    #[problem(status = 503)]
    Draining,
    #[error(transparent)]
    #[problem(include)]
    Store(StoreError),
}

#[derive(Debug, thiserror::Error, ApiError)]
enum BesideATypeConvertingThroughTheNestedInclude {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    #[problem(include)]
    Server(ServerError),
}

#[derive(Debug, thiserror::Error, ApiError)]
enum ForeignBesideForeign {
    #[error("the upload broke off")]
    #[problem(status = 400)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    #[problem(include)]
    Auth(AuthRejection),
}

#[derive(Debug, thiserror::Error, ApiError)]
enum NestsForeign {
    #[error(transparent)]
    #[problem(include)]
    Auth(AuthRejection),
}

#[derive(Debug, thiserror::Error, ApiError)]
enum ForeignBesideNestedForeign {
    #[error("the upload broke off")]
    #[problem(status = 400)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    #[problem(include)]
    Server(NestsForeign),
}

#[derive(Debug, thiserror::Error, ApiError)]
enum IncludesServer {
    #[error("the gateway is draining")]
    #[problem(status = 503)]
    Draining,
    #[error(transparent)]
    #[problem(include)]
    Server(ServerError),
}

#[derive(Debug, ApiError)]
#[problem(subset_of = (ServerError, IncludesServer))]
enum SubsetOfBoth {
    Draining,
}

#[derive(Debug, thiserror::Error, ApiError)]
enum TakesAVariantOfWhatItIncludes {
    #[error("the server is draining")]
    #[problem(variant_of = ServerError::Draining)]
    Draining,
    #[error(transparent)]
    #[problem(include)]
    Server(ServerError),
}

fn main() {}
