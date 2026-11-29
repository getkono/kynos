//! Booleans, numbers, and strings.

use std::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64,
};

use kynos_openapi::{Schema as OpenApiSchema, SchemaObject, model::schema::types::SchemaType};

use crate::schema::{
    ParamValue, Schema,
    impls::{formatted, integer, with_object},
    registry::Registry,
};

impl Schema for bool {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        OpenApiSchema::of_type(SchemaType::Boolean)
    }
}

impl Schema for String {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        OpenApiSchema::of_type(SchemaType::String)
    }
}

// What `&str` and `Cow<str>` delegate to, through their transparent impls.
impl Schema for str {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        OpenApiSchema::of_type(SchemaType::String)
    }
}

// Length bounds beside the format, since registry format support is optional.
impl Schema for char {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        with_object(formatted(SchemaType::String, "char"), |object| {
            object.min_length = Some(1);
            object.max_length = Some(1);
        })
    }
}

/// Emits the signed widths, with their exact ranges.
macro_rules! signed {
    ($($ty:ty => $format:literal),+ $(,)?) => {
        $(
            impl Schema for $ty {
                fn schema(_registry: &mut Registry) -> OpenApiSchema {
                    integer(
                        $format,
                        Some(f64::from(<$ty>::MIN)),
                        Some(f64::from(<$ty>::MAX)),
                    )
                }
            }
        )+
    };
}

/// Emits the unsigned widths, whose lower bound is always zero.
macro_rules! unsigned {
    ($($ty:ty => $format:literal),+ $(,)?) => {
        $(
            impl Schema for $ty {
                fn schema(_registry: &mut Registry) -> OpenApiSchema {
                    integer($format, Some(0.0), Some(f64::from(<$ty>::MAX)))
                }
            }
        )+
    };
}

// The OAI Format Registry names every width and signedness, so each type gets
// its exact format.
signed!(i8 => "int8", i16 => "int16", i32 => "int32");
unsigned!(u8 => "uint8", u16 => "uint16", u32 => "uint32");

// `i64::MAX` and `u64::MAX` round in an `f64`, so the format carries what the
// bounds cannot; `u64` keeps `minimum: 0`, which is exact.
impl Schema for i64 {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        formatted(SchemaType::Integer, "int64")
    }
}

impl Schema for u64 {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        with_object(formatted(SchemaType::Integer, "uint64"), |object| {
            object.minimum = Some(0.0);
        })
    }
}

/// Emits the unsigned `NonZero` widths: the base width, raised to `minimum: 1`.
macro_rules! nonzero_unsigned {
    ($($ty:ty => $base:ty),+ $(,)?) => {
        $(
            impl Schema for $ty {
                fn schema(registry: &mut Registry) -> OpenApiSchema {
                    with_object(<$base>::schema(registry), |object| {
                        object.minimum = Some(1.0);
                    })
                }
            }
        )+
    };
}

/// Emits the signed `NonZero` widths: the base width, with zero cut out of its
/// range by `not: {const: 0}`, since no bound removes an interior value.
macro_rules! nonzero_signed {
    ($($ty:ty => $base:ty),+ $(,)?) => {
        $(
            impl Schema for $ty {
                fn schema(registry: &mut Registry) -> OpenApiSchema {
                    with_object(<$base>::schema(registry), |object| {
                        object.not = Some(Box::new(zero()));
                    })
                }
            }
        )+
    };
}

/// The schema admitting only `0`.
fn zero() -> OpenApiSchema {
    OpenApiSchema::Object(Box::new(SchemaObject {
        const_value: Some(serde_json::Value::from(0)),
        ..SchemaObject::default()
    }))
}

// serde reads and writes a `NonZero` as its base integer and refuses `0`, so
// each takes its base's type, format and bounds. The 128-bit and pointer-sized
// widths stay out, as their bases do.
nonzero_unsigned!(
    NonZeroU8 => u8,
    NonZeroU16 => u16,
    NonZeroU32 => u32,
    NonZeroU64 => u64,
);
nonzero_signed!(
    NonZeroI8 => i8,
    NonZeroI16 => i16,
    NonZeroI32 => i32,
    NonZeroI64 => i64,
);

impl Schema for f32 {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        formatted(SchemaType::Number, "float")
    }
}

impl Schema for f64 {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        formatted(SchemaType::Number, "double")
    }
}

// `Display` writes what the schema describes, but for the non-finite floats
// `ParamValue` lists as an accepted exception.
impl ParamValue for bool {}
impl ParamValue for char {}
impl ParamValue for String {}
impl ParamValue for i8 {}
impl ParamValue for i16 {}
impl ParamValue for i32 {}
impl ParamValue for i64 {}
impl ParamValue for u8 {}
impl ParamValue for u16 {}
impl ParamValue for u32 {}
impl ParamValue for u64 {}
impl ParamValue for NonZeroI8 {}
impl ParamValue for NonZeroI16 {}
impl ParamValue for NonZeroI32 {}
impl ParamValue for NonZeroI64 {}
impl ParamValue for NonZeroU8 {}
impl ParamValue for NonZeroU16 {}
impl ParamValue for NonZeroU32 {}
impl ParamValue for NonZeroU64 {}
impl ParamValue for f32 {}
impl ParamValue for f64 {}
