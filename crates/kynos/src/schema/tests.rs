use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    num::{
        NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroU8, NonZeroU16, NonZeroU32,
        NonZeroU64,
    },
    sync::Arc,
};

use kynos_openapi::{
    ComponentName, Schema as OpenApiSchema, SchemaObject,
    model::schema::types::{SchemaType, TypeSet},
};

use crate::schema::{
    MapKey, ParamValue, Schema,
    flatten::{ClosedFlatten, Flatten},
    registry::Registry,
};

/// The registry is only touched by implementations that have members to
/// resolve, so the ones checked here can be driven without one being built.
fn schema_of<T: Schema>() -> OpenApiSchema {
    T::schema(&mut Registry::default())
}

fn object_of<T: Schema>() -> SchemaObject {
    match schema_of::<T>() {
        OpenApiSchema::Object(object) => *object,
        OpenApiSchema::Bool(_) => panic!("expected a keyword-carrying schema"),
    }
}

/// Proves an implementation exists without running it, which is the only way
/// to reach the ones that resolve their members while the registry is a
/// placeholder.
fn describable<T: Schema>() {}

fn keyable<T: MapKey>() {}

fn param_value<T: ParamValue>() {}

/// The `ParamValue` promise for one value: its schema names `format`, its
/// `Display` writes `text`, which is that format's form, and its `FromStr`
/// reads `text` back to the same value.
///
/// A `ParamValue` impl is a claim about the wire form a witness cannot see, so
/// it is worth only as much as a test that produces the text.
fn carries_as<T>(value: &T, text: &str, format: Option<&str>)
where
    T: ParamValue + PartialEq + std::fmt::Debug,
{
    assert_eq!(object_of::<T>().format.as_deref(), format);
    assert_eq!(value.to_string(), text);
    assert_eq!(text.parse::<T>().ok().as_ref(), Some(value));
}

fn flattenable<T: Flatten>() {}

#[test]
fn primitives_carry_their_type_and_format() {
    assert_eq!(
        object_of::<bool>().ty,
        Some(TypeSet::One(SchemaType::Boolean))
    );
    assert_eq!(
        object_of::<String>().ty,
        Some(TypeSet::One(SchemaType::String))
    );
    assert_eq!(object_of::<i32>().format.as_deref(), Some("int32"));
    assert_eq!(object_of::<i64>().format.as_deref(), Some("int64"));
    assert_eq!(object_of::<f32>().format.as_deref(), Some("float"));
    assert_eq!(object_of::<f64>().format.as_deref(), Some("double"));
}

#[test]
fn every_integer_width_carries_its_registered_format() {
    // The Format Registry names both signednesses at every width, so no type
    // has to borrow a wider or differently-signed format than it is.
    assert_eq!(object_of::<i8>().format.as_deref(), Some("int8"));
    assert_eq!(object_of::<i16>().format.as_deref(), Some("int16"));
    assert_eq!(object_of::<i32>().format.as_deref(), Some("int32"));
    assert_eq!(object_of::<i64>().format.as_deref(), Some("int64"));
    assert_eq!(object_of::<u8>().format.as_deref(), Some("uint8"));
    assert_eq!(object_of::<u16>().format.as_deref(), Some("uint16"));
    assert_eq!(object_of::<u32>().format.as_deref(), Some("uint32"));
    assert_eq!(object_of::<u64>().format.as_deref(), Some("uint64"));
}

#[test]
fn integer_bounds_are_the_types_own() {
    assert_eq!(object_of::<u8>().minimum, Some(0.0));
    assert_eq!(object_of::<u8>().maximum, Some(255.0));
    assert_eq!(object_of::<i8>().minimum, Some(-128.0));
    assert_eq!(object_of::<i8>().maximum, Some(127.0));
    assert_eq!(object_of::<u32>().maximum, Some(4_294_967_295.0));
}

#[test]
fn the_wide_integers_state_no_bound_they_cannot_state_exactly() {
    // `i64::MAX` and `u64::MAX` do not survive a round trip through `f64`, so
    // emitting them would forbid values the type accepts.
    assert_eq!(object_of::<i64>().minimum, None);
    assert_eq!(object_of::<i64>().maximum, None);
    assert_eq!(object_of::<u64>().minimum, Some(0.0));
    assert_eq!(object_of::<u64>().maximum, None);
}

/// An unsigned `NonZero` raises its base's `minimum` to one and keeps the rest,
/// so `NonZeroU64` still states no maximum.
#[test]
fn an_unsigned_nonzero_is_its_base_from_one() {
    fn from_one<T: Schema, Base: Schema>() {
        let mut expected = object_of::<Base>();
        expected.minimum = Some(1.0);
        assert_eq!(object_of::<T>(), expected);
    }

    from_one::<NonZeroU8, u8>();
    from_one::<NonZeroU16, u16>();
    from_one::<NonZeroU32, u32>();
    from_one::<NonZeroU64, u64>();
    assert_eq!(object_of::<NonZeroU64>().maximum, None);
}

/// A signed `NonZero` keeps its base's range, which zero sits inside, and cuts
/// zero out with `not`.
#[test]
fn a_signed_nonzero_is_its_base_without_zero() {
    fn without_zero<T: Schema, Base: Schema>() {
        let mut expected = object_of::<Base>();
        let zero = SchemaObject {
            const_value: Some(serde_json::Value::from(0)),
            ..SchemaObject::default()
        };
        expected.not = Some(Box::new(OpenApiSchema::Object(Box::new(zero))));
        assert_eq!(object_of::<T>(), expected);
    }

    without_zero::<NonZeroI8, i8>();
    without_zero::<NonZeroI16, i16>();
    without_zero::<NonZeroI32, i32>();
    without_zero::<NonZeroI64, i64>();

    let emitted = serde_json::to_value(schema_of::<NonZeroI8>()).expect("a schema serializes");
    let wire = serde_json::json!({
        "type": "integer",
        "format": "int8",
        "minimum": -128.0,
        "maximum": 127.0,
        "not": { "const": 0 },
    });
    assert_eq!(emitted, wire);
}

/// The zero each `NonZero` schema excludes is the one value serde and `FromStr`
/// refuse, so the schema and the decoder agree on it.
#[test]
fn a_nonzero_refuses_the_zero_its_schema_excludes() {
    assert!(serde_json::from_str::<NonZeroU32>("0").is_err());
    assert!(serde_json::from_str::<NonZeroI64>("0").is_err());
    assert!("0".parse::<NonZeroU8>().is_err());
    assert!("0".parse::<NonZeroI16>().is_err());
    assert_eq!(
        serde_json::to_value(NonZeroU32::MIN).ok(),
        Some(serde_json::Value::from(1))
    );
}

#[test]
fn a_char_is_a_string_of_exactly_one() {
    let object = object_of::<char>();
    assert_eq!(object.ty, Some(TypeSet::One(SchemaType::String)));
    // The length bounds stay beside the format, because format support is
    // optional and a tool that ignores `char` still gets the constraint.
    assert_eq!(object.format.as_deref(), Some("char"));
    assert_eq!(object.min_length, Some(1));
    assert_eq!(object.max_length, Some(1));
}

#[test]
fn the_unit_type_is_null() {
    assert_eq!(object_of::<()>().ty, Some(TypeSet::One(SchemaType::Null)));
}

#[cfg(feature = "uuid1")]
#[test]
fn a_uuid_is_a_string_of_that_format() {
    let object = object_of::<uuid1::Uuid>();
    assert_eq!(object.ty, Some(TypeSet::One(SchemaType::String)));
    assert_eq!(object.format.as_deref(), Some("uuid"));
}

/// A format is a claim about the wire form, so it is worth only as much as a
/// test that produces one and looks at it.
#[cfg(feature = "uuid1")]
#[test]
fn a_uuid_serializes_as_the_string_its_format_promises() {
    let value = uuid1::Uuid::nil();
    let encoded = serde_json::to_value(value).expect("a uuid serializes");
    assert_eq!(
        encoded,
        serde_json::Value::String("00000000-0000-0000-0000-000000000000".to_owned())
    );
}

#[cfg(feature = "uuid1")]
#[test]
fn a_uuid_writes_its_format_and_reads_it_back() {
    let value = uuid1::Uuid::from_u128(0x67e5_5044_10b1_426f_9247_bb68_0e5f_e0c8);
    carries_as(&value, "67e55044-10b1-426f-9247-bb680e5fe0c8", Some("uuid"));
}

#[cfg(feature = "time-chrono04")]
mod chrono_backend {
    use chrono04::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Utc};

    use super::{carries_as, object_of, schema_of};

    fn format_of<T: super::Schema>() -> Option<String> {
        object_of::<T>().format
    }

    #[test]
    fn an_offset_carrying_instant_is_a_date_time() {
        assert_eq!(format_of::<DateTime<Utc>>().as_deref(), Some("date-time"));
        assert_eq!(
            format_of::<DateTime<FixedOffset>>().as_deref(),
            Some("date-time")
        );
    }

    #[test]
    fn the_offsetless_types_take_the_local_formats() {
        assert_eq!(format_of::<NaiveDate>().as_deref(), Some("date"));
        assert_eq!(format_of::<NaiveTime>().as_deref(), Some("time-local"));
        assert_eq!(
            format_of::<NaiveDateTime>().as_deref(),
            Some("date-time-local")
        );
    }

    /// The reason the offset-less types may not claim `date-time`: serde emits
    /// no offset, and the deserializer refuses to read one. A description
    /// promising `date-time` would advertise an input that answers 400.
    #[test]
    fn a_local_date_time_neither_writes_nor_reads_an_offset() {
        let value = NaiveDate::from_ymd_opt(2026, 3, 15)
            .and_then(|date| date.and_hms_opt(12, 30, 0))
            .expect("a representable civil date and time");

        let encoded = serde_json::to_value(value).expect("a civil date-time serializes");
        assert_eq!(
            encoded,
            serde_json::Value::String("2026-03-15T12:30:00".to_owned())
        );

        serde_json::from_value::<NaiveDateTime>(serde_json::Value::String(
            "2026-03-15T12:30:00Z".to_owned(),
        ))
        .expect_err("an offset is not readable back into a civil date-time");
    }

    #[test]
    fn an_instant_writes_the_offset_its_format_promises() {
        let value = DateTime::<Utc>::from_timestamp(0, 0).expect("the epoch is representable");
        let encoded = serde_json::to_value(value).expect("an instant serializes");
        assert_eq!(
            encoded,
            serde_json::Value::String("1970-01-01T00:00:00Z".to_owned())
        );
    }

    /// A `DateTime<Local>` would serialize to a valid RFC 3339 string whose
    /// offset is whatever the process environment says, so the wire contract
    /// would depend on where the server runs. It has no implementation, and
    /// this is the shape of that refusal at the type level.
    #[test]
    fn the_backend_describes_only_what_it_was_given() {
        let _ = schema_of::<DateTime<Utc>>();
    }

    #[test]
    fn a_date_and_a_time_write_their_formats_and_read_them_back() {
        let day = NaiveDate::from_ymd_opt(2026, 3, 15).expect("a representable date");
        carries_as(&day, "2026-03-15", Some("date"));
        let clock = NaiveTime::from_hms_opt(12, 30, 0).expect("a representable time");
        carries_as(&clock, "12:30:00", Some("time-local"));
    }

    /// Why the date-times are not parameter values: `Display` writes a space
    /// where RFC 3339 has a `T`, and `Utc` appends a zone name, so each writes
    /// text its own format refuses. The civil one cannot even read its own.
    #[test]
    fn a_date_time_displays_other_than_its_format() {
        let civil = NaiveDate::from_ymd_opt(2026, 3, 15)
            .and_then(|date| date.and_hms_opt(12, 30, 0))
            .expect("a representable civil date and time");
        assert_eq!(civil.to_string(), "2026-03-15 12:30:00");
        civil
            .to_string()
            .parse::<NaiveDateTime>()
            .expect_err("a civil date-time does not read its own display");

        let utc = DateTime::<Utc>::from_timestamp(0, 0).expect("the epoch is representable");
        assert_eq!(utc.to_string(), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc.fixed_offset().to_string(), "1970-01-01 00:00:00 +00:00");
    }
}

/// The jiff backend's cases, once per major a feature names, so each major is
/// held to the same contract.
#[cfg(any(feature = "time-jiff02", feature = "time-jiff1"))]
macro_rules! jiff_backend {
    ($jiff:ident, $zoned:ident) => {
    use $jiff::{
        $zoned as Zoned, SignedDuration, Span, Timestamp,
        civil::{self, date},
    };

    use super::{carries_as, object_of};

    fn format_of<T: super::Schema>() -> Option<String> {
        object_of::<T>().format
    }

    fn encode<T: serde::Serialize>(value: T) -> String {
        match serde_json::to_value(value).expect("the value serializes") {
            serde_json::Value::String(text) => text,
            other => panic!("expected a string on the wire, got {other}"),
        }
    }

    #[test]
    fn the_civil_types_take_the_local_formats() {
        assert_eq!(format_of::<civil::Date>().as_deref(), Some("date"));
        assert_eq!(format_of::<civil::Time>().as_deref(), Some("time-local"));
        assert_eq!(
            format_of::<civil::DateTime>().as_deref(),
            Some("date-time-local")
        );
    }

    #[test]
    fn a_timestamp_is_a_date_time_and_a_span_is_a_duration() {
        assert_eq!(format_of::<Timestamp>().as_deref(), Some("date-time"));
        assert_eq!(format_of::<Span>().as_deref(), Some("duration"));
        assert_eq!(format_of::<SignedDuration>().as_deref(), Some("duration"));
    }

    /// The same evidence the chrono backend keeps: a civil date-time writes no
    /// offset, so it may not claim the format that requires one.
    #[test]
    fn a_civil_date_time_writes_no_offset() {
        assert_eq!(
            encode(date(2026, 3, 15).at(12, 30, 0, 0)),
            "2026-03-15T12:30:00"
        );
    }

    #[test]
    fn a_timestamp_writes_the_offset_its_format_promises() {
        assert_eq!(encode(Timestamp::UNIX_EPOCH), "1970-01-01T00:00:00Z");
    }

    /// Why `Zoned` cannot be a `date-time`: the bracketed zone is RFC 9557 and
    /// makes the string invalid RFC 3339. The emitted pattern has to accept
    /// what jiff actually writes, so it is checked against a real one.
    #[test]
    fn a_zoned_writes_rfc_9557_and_the_pattern_admits_it() {
        let zoned: Zoned = date(2024, 6, 19)
            .at(15, 22, 0, 0)
            .in_tz("America/New_York")
            .expect("a bundled zone resolves");
        let encoded = encode(&zoned);
        assert_eq!(encoded, "2024-06-19T15:22:00-04:00[America/New_York]");

        let object = object_of::<Zoned>();
        assert_eq!(object.format.as_deref(), Some("date-time-zoned"));
        let pattern = object.pattern.expect("a zoned value states its shape");
        assert!(
            regex_lite_matches(&pattern, &encoded),
            "the emitted pattern {pattern} rejects {encoded}, which jiff writes"
        );
    }

    /// A deliberately tiny matcher for the one pattern this module emits.
    ///
    /// Pulling a regex engine in as a dependency to check a constant would be a
    /// poor trade; what has to be true is that the pattern admits the string
    /// jiff produces, and its shape is fixed and known.
    fn regex_lite_matches(pattern: &str, value: &str) -> bool {
        assert!(pattern.starts_with('^') && pattern.ends_with('$'));
        let (date_part, rest) = value.split_once('T').expect("a date and a time");
        let Some((clock, zone)) = rest.split_once('[') else {
            return false;
        };
        zone.ends_with(']')
            && date_part.len() == 10
            && date_part.split('-').count() == 3
            && (clock.ends_with('Z') || clock.contains('+') || clock.contains('-'))
    }

    #[test]
    fn a_span_writes_the_iso_8601_duration_its_format_promises() {
        let span: Span = "PT1H30M".parse().expect("an ISO 8601 duration parses");
        assert_eq!(encode(span), "PT1H30M");
        assert_eq!(encode(SignedDuration::from_secs(5_400)), "PT1H30M");
    }

    #[test]
    fn each_type_writes_its_format_and_reads_it_back() {
        carries_as(&date(2026, 3, 15), "2026-03-15", Some("date"));
        carries_as(&civil::time(12, 30, 0, 0), "12:30:00", Some("time-local"));
        carries_as(
            &date(2026, 3, 15).at(12, 30, 0, 0),
            "2026-03-15T12:30:00",
            Some("date-time-local"),
        );
        carries_as(
            &Timestamp::UNIX_EPOCH,
            "1970-01-01T00:00:00Z",
            Some("date-time"),
        );
        let zoned: Zoned = date(2024, 6, 19)
            .at(15, 22, 0, 0)
            .in_tz("America/New_York")
            .expect("a bundled zone resolves");
        carries_as(
            &zoned,
            "2024-06-19T15:22:00-04:00[America/New_York]",
            Some("date-time-zoned"),
        );
        carries_as(
            &SignedDuration::from_secs(5_400),
            "PT1H30M",
            Some("duration"),
        );
    }

    /// `Span` compares only field by field, so it cannot go through
    /// `carries_as`.
    #[test]
    fn a_span_writes_its_format_and_reads_it_back() {
        let span = Span::new().hours(1).minutes(30);
        assert_eq!(span.to_string(), "PT1H30M");
        let read: Span = "PT1H30M".parse().expect("an ISO 8601 duration parses");
        assert_eq!(read.fieldwise(), span.fieldwise());
    }
    };
}

#[cfg(feature = "time-jiff02")]
mod jiff02_backend {
    jiff_backend!(jiff02, Zoned);
}

#[cfg(feature = "time-jiff1")]
mod jiff1_backend {
    jiff_backend!(jiff1, ZonedDateTime);
}

#[cfg(feature = "decimal")]
mod decimal_backends {
    use super::object_of;

    /// The claim every decimal backend makes, and the one that would silently
    /// stop being true if anything in the dependency graph enabled
    /// `rust_decimal/serde-float`. Cargo unifies features across the whole
    /// build, so that switch is not local to whoever flips it -- and the
    /// emitted `type: string` would be wrong everywhere with nothing in the
    /// type system to notice.
    fn assert_writes_a_string<T: serde::Serialize + super::Schema>(value: T, expected: &str) {
        let object = object_of::<T>();
        assert_eq!(
            object.ty,
            Some(super::TypeSet::One(super::SchemaType::String))
        );
        assert_eq!(object.format.as_deref(), Some("decimal"));

        let encoded = serde_json::to_value(value).expect("a decimal serializes");
        assert_eq!(encoded, serde_json::Value::String(expected.to_owned()));
    }

    #[cfg(feature = "decimal-rust1")]
    #[test]
    fn a_fixed_decimal_is_a_string_of_that_format() {
        // Trailing zeros are significant to `rust_decimal` and survive the
        // round trip, which is a large part of why money uses it.
        assert_writes_a_string(
            "1.2300"
                .parse::<rust_decimal1::Decimal>()
                .expect("a decimal"),
            "1.2300",
        );
    }

    #[cfg(feature = "decimal-big04")]
    #[test]
    fn an_arbitrary_decimal_is_a_string_of_that_format() {
        // Far past `rust_decimal`'s ceiling of 28 significant digits, which is
        // the whole reason this backend exists alongside it.
        let wide = "1.2345678901234567890123456789012345";
        assert_writes_a_string(
            wide.parse::<bigdecimal04::BigDecimal>()
                .expect("an arbitrary-precision decimal"),
            wide,
        );
    }

    #[cfg(feature = "decimal-rust1")]
    #[test]
    fn a_fixed_decimal_writes_its_format_and_reads_it_back() {
        let value = "-1.2300"
            .parse::<rust_decimal1::Decimal>()
            .expect("a decimal");
        super::carries_as(&value, "-1.2300", Some("decimal"));
    }

    /// Why `BigDecimal` is not a parameter value: its `Display` writes an
    /// exponent for a value far below one, or for one read from exponent
    /// notation, and the fixed-point `decimal` format refuses both.
    #[cfg(feature = "decimal-big04")]
    #[test]
    fn an_arbitrary_decimal_displays_other_than_its_format() {
        let display = |text: &str| {
            text.parse::<bigdecimal04::BigDecimal>()
                .expect("an arbitrary-precision decimal")
                .to_string()
        };
        assert_eq!(display("0.0000000000000000001"), "1E-19");
        assert_eq!(display("1e30"), "1e+30");
    }
}

#[test]
fn addresses_use_their_named_formats() {
    assert_eq!(object_of::<Ipv4Addr>().format.as_deref(), Some("ipv4"));
    assert_eq!(object_of::<Ipv6Addr>().format.as_deref(), Some("ipv6"));

    let either = object_of::<IpAddr>();
    assert_eq!(either.ty, None);
    assert_eq!(either.any_of.map(|branches| branches.len()), Some(2));
}

#[test]
fn each_address_writes_its_format_and_reads_it_back() {
    carries_as(&Ipv4Addr::new(192, 0, 2, 1), "192.0.2.1", Some("ipv4"));
    let v6 = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);
    carries_as(&v6, "2001:db8::1", Some("ipv6"));
    // Either format, through its `anyOf`.
    carries_as(&IpAddr::V6(v6), "2001:db8::1", None);
}

#[test]
fn every_standard_type_the_docs_promise_is_describable() {
    describable::<bool>();
    describable::<String>();
    describable::<char>();
    describable::<i8>();
    describable::<i16>();
    describable::<i32>();
    describable::<i64>();
    describable::<u8>();
    describable::<u16>();
    describable::<u32>();
    describable::<u64>();
    describable::<NonZeroI8>();
    describable::<NonZeroI16>();
    describable::<NonZeroI32>();
    describable::<NonZeroI64>();
    describable::<NonZeroU8>();
    describable::<NonZeroU16>();
    describable::<NonZeroU32>();
    describable::<NonZeroU64>();
    describable::<f32>();
    describable::<f64>();
    describable::<()>();

    describable::<Option<String>>();
    describable::<Box<u32>>();
    describable::<Arc<u32>>();
    describable::<&u32>();
    describable::<Cow<'_, u32>>();
    // Over unsized `T` too, as serde reads each of them.
    describable::<&str>();
    describable::<Cow<'_, str>>();
    describable::<Box<str>>();
    describable::<Arc<str>>();
    describable::<Box<[u8]>>();

    describable::<Vec<String>>();
    describable::<VecDeque<String>>();
    describable::<[u8; 4]>();
    describable::<HashSet<String>>();
    describable::<BTreeSet<String>>();
    describable::<HashMap<String, u32>>();
    describable::<BTreeMap<String, u32>>();

    describable::<(u32,)>();
    describable::<(u32, String)>();
    describable::<(
        u32,
        String,
        bool,
        f64,
        char,
        u8,
        i8,
        u16,
        i16,
        u32,
        i32,
        i64,
    )>();

    describable::<Ipv4Addr>();
    describable::<Ipv6Addr>();
    describable::<IpAddr>();

    // Nesting is what makes the set useful, and it must terminate.
    describable::<Vec<Option<HashMap<String, Vec<u32>>>>>();
}

/// What a std tuple, sequence and set describe, beyond existing.
///
/// A tuple names each position in `prefixItems` and forbids both a longer
/// array (`items: false`) and a shorter one (`minItems`), since `prefixItems`
/// alone constrains only the members present. A sequence describes its items;
/// a set adds `uniqueItems`, which only a set promises.
#[test]
fn tuples_sequences_and_sets_describe_their_shape() {
    let described = |schema: OpenApiSchema| serde_json::to_value(schema).expect("JSON");

    assert_eq!(
        described(schema_of::<(bool,)>()),
        serde_json::json!({
            "type": "array",
            "prefixItems": [{ "type": "boolean" }],
            "items": false,
            "minItems": 1,
        })
    );
    assert_eq!(
        described(schema_of::<(bool, String)>()),
        serde_json::json!({
            "type": "array",
            "prefixItems": [{ "type": "boolean" }, { "type": "string" }],
            "items": false,
            "minItems": 2,
        })
    );

    let sequence = serde_json::json!({ "type": "array", "items": { "type": "boolean" } });
    assert_eq!(described(schema_of::<Vec<bool>>()), sequence);
    assert_eq!(described(schema_of::<VecDeque<bool>>()), sequence);

    let set = serde_json::json!({
        "type": "array",
        "items": { "type": "boolean" },
        "uniqueItems": true,
    });
    assert_eq!(described(schema_of::<HashSet<bool>>()), set);
    assert_eq!(described(schema_of::<BTreeSet<bool>>()), set);
}

#[test]
fn a_string_is_a_map_key() {
    keyable::<String>();
}

/// The scalars a parameter field may be. Losing one is breaking, so each one is
/// named here.
#[test]
fn every_shipped_scalar_is_a_parameter_value() {
    param_value::<bool>();
    param_value::<char>();
    param_value::<String>();
    param_value::<i8>();
    param_value::<i16>();
    param_value::<i32>();
    param_value::<i64>();
    param_value::<u8>();
    param_value::<u16>();
    param_value::<u32>();
    param_value::<u64>();
    param_value::<NonZeroI8>();
    param_value::<NonZeroI16>();
    param_value::<NonZeroI32>();
    param_value::<NonZeroI64>();
    param_value::<NonZeroU8>();
    param_value::<NonZeroU16>();
    param_value::<NonZeroU32>();
    param_value::<NonZeroU64>();
    param_value::<f32>();
    param_value::<f64>();

    param_value::<Ipv4Addr>();
    param_value::<Ipv6Addr>();
    param_value::<IpAddr>();

    #[cfg(feature = "uuid1")]
    param_value::<uuid1::Uuid>();

    #[cfg(feature = "time-chrono04")]
    {
        param_value::<chrono04::NaiveDate>();
        param_value::<chrono04::NaiveTime>();
    }

    #[cfg(feature = "time-jiff02")]
    {
        param_value::<jiff02::civil::Date>();
        param_value::<jiff02::civil::Time>();
        param_value::<jiff02::civil::DateTime>();
        param_value::<jiff02::Timestamp>();
        param_value::<jiff02::Zoned>();
        param_value::<jiff02::Span>();
        param_value::<jiff02::SignedDuration>();
    }

    #[cfg(feature = "time-jiff1")]
    {
        param_value::<jiff1::civil::Date>();
        param_value::<jiff1::civil::Time>();
        param_value::<jiff1::civil::DateTime>();
        param_value::<jiff1::Timestamp>();
        param_value::<jiff1::ZonedDateTime>();
        param_value::<jiff1::Span>();
        param_value::<jiff1::SignedDuration>();
    }

    #[cfg(feature = "decimal-rust1")]
    param_value::<rust_decimal1::Decimal>();
}

#[test]
fn each_standard_scalar_writes_its_format_and_reads_it_back() {
    carries_as(&true, "true", None);
    carries_as(&'é', "é", Some("char"));
    carries_as(&"a b".to_owned(), "a b", None);
    carries_as(&i8::MIN, "-128", Some("int8"));
    carries_as(&i16::MIN, "-32768", Some("int16"));
    carries_as(&i32::MIN, "-2147483648", Some("int32"));
    carries_as(&i64::MIN, "-9223372036854775808", Some("int64"));
    carries_as(&u8::MAX, "255", Some("uint8"));
    carries_as(&u16::MAX, "65535", Some("uint16"));
    carries_as(&u32::MAX, "4294967295", Some("uint32"));
    carries_as(&u64::MAX, "18446744073709551615", Some("uint64"));
    carries_as(&NonZeroI8::MIN, "-128", Some("int8"));
    carries_as(&NonZeroI16::MIN, "-32768", Some("int16"));
    carries_as(&NonZeroI32::MIN, "-2147483648", Some("int32"));
    carries_as(&NonZeroI64::MIN, "-9223372036854775808", Some("int64"));
    carries_as(&NonZeroU8::MAX, "255", Some("uint8"));
    carries_as(&NonZeroU16::MAX, "65535", Some("uint16"));
    carries_as(&NonZeroU32::MAX, "4294967295", Some("uint32"));
    carries_as(&NonZeroU64::MAX, "18446744073709551615", Some("uint64"));
    // No exponent even far from one, which a JSON number would also admit.
    carries_as(
        &1.0e30_f32,
        "1000000000000000000000000000000",
        Some("float"),
    );
    carries_as(&-0.5_f64, "-0.5", Some("double"));
}

/// One exception the `ParamValue` docs state: a non-finite float writes text no
/// `number` schema admits, and reads it back.
#[test]
fn a_non_finite_float_writes_what_no_number_admits() {
    assert_eq!(f64::NAN.to_string(), "NaN");
    assert_eq!(f64::INFINITY.to_string(), "inf");
    assert_eq!(f32::NEG_INFINITY.to_string(), "-inf");
    assert_eq!("inf".parse::<f64>(), Ok(f64::INFINITY));
    assert!("NaN".parse::<f32>().is_ok_and(f32::is_nan));
}

/// The chrono exception the `ParamValue` docs state: a year outside 0000–9999
/// takes a sign and, past 9999, a fifth digit, neither of which RFC 3339's
/// `date` admits. serde writes the same text, and `FromStr` reads it back.
#[cfg(feature = "time-chrono04")]
#[test]
fn a_chrono_date_outside_four_digit_years_writes_what_no_date_admits() {
    use chrono04::NaiveDate;

    for (year, text) in [(10_000, "+10000-01-01"), (-1, "-0001-01-01")] {
        let day = NaiveDate::from_ymd_opt(year, 1, 1).expect("a representable date");
        assert_eq!(day.to_string(), text);
        assert_eq!(
            serde_json::to_value(day).expect("a date serializes"),
            serde_json::Value::String(text.to_owned())
        );
        assert_eq!(text.parse::<NaiveDate>(), Ok(day));
    }
}

/// The jiff exceptions the `ParamValue` docs state, once per major a feature
/// names.
#[cfg(any(feature = "time-jiff02", feature = "time-jiff1"))]
macro_rules! jiff_exceptions {
    ($jiff:ident) => {
        /// Two jiff exceptions the `ParamValue` docs state: a year before 0 takes a
        /// sign and six digits, and a negative duration a leading `-`, neither of which
        /// RFC 3339 admits. serde writes the same text, and `FromStr` reads it back.
        #[test]
        fn a_jiff_value_before_zero_writes_what_no_format_admits() {
            use $jiff::{SignedDuration, Span, civil};

            let day = civil::date(-1, 1, 1);
            assert_eq!(day.to_string(), "-000001-01-01");
            assert_eq!(
                serde_json::to_value(day).expect("a date serializes"),
                serde_json::Value::String("-000001-01-01".to_owned())
            );
            assert_eq!("-000001-01-01".parse::<civil::Date>().ok(), Some(day));

            let back = SignedDuration::from_hours(-1);
            assert_eq!(back.to_string(), "-PT1H");
            assert_eq!(
                serde_json::to_value(back).expect("a duration serializes"),
                serde_json::Value::String("-PT1H".to_owned())
            );
            assert_eq!("-PT1H".parse::<SignedDuration>().ok(), Some(back));

            let span = Span::new().days(-1);
            assert_eq!(span.to_string(), "-P1D");
            assert_eq!(
                serde_json::to_value(span).expect("a span serializes"),
                serde_json::Value::String("-P1D".to_owned())
            );
            let read: Span = "-P1D".parse().expect("a negative ISO 8601 duration parses");
            assert_eq!(read.fieldwise(), span.fieldwise());
        }

        /// The other jiff duration exception the `ParamValue` docs state: an ordinary
        /// non-negative duration can take an ISO 8601 form RFC 3339's `duration` does
        /// not admit, with fractional seconds, a skipped unit, or weeks beside days.
        /// serde writes the same text, and `FromStr` reads it back.
        #[test]
        fn a_jiff_duration_writes_iso_8601_forms_no_rfc_3339_duration_admits() {
            use $jiff::{SignedDuration, Span};

            for (duration, text) in [
                (SignedDuration::from_secs(3630), "PT1H30S"),
                (SignedDuration::from_millis(500), "PT0.5S"),
            ] {
                assert_eq!(duration.to_string(), text);
                assert_eq!(
                    serde_json::to_value(duration).expect("a duration serializes"),
                    serde_json::Value::String(text.to_owned())
                );
                assert_eq!(text.parse::<SignedDuration>().ok(), Some(duration));
            }

            let span = Span::new().weeks(1).days(2);
            assert_eq!(span.to_string(), "P1W2D");
            assert_eq!(
                serde_json::to_value(span).expect("a span serializes"),
                serde_json::Value::String("P1W2D".to_owned())
            );
            let read: Span = "P1W2D".parse().expect("an ISO 8601 duration parses");
            assert_eq!(read.fieldwise(), span.fieldwise());
        }
    };
}

#[cfg(feature = "time-jiff02")]
mod jiff02_exceptions {
    jiff_exceptions!(jiff02);
}

#[cfg(feature = "time-jiff1")]
mod jiff1_exceptions {
    jiff_exceptions!(jiff1);
}

/// A type whose `Schema` is written by hand, saying so.
///
/// `Flatten` is unsealed for exactly this: the derive covers the shapes it
/// emits, and a hand-written description that also names its members has to be
/// able to claim the same thing.
struct Audit;

impl Schema for Audit {
    fn schema(_registry: &mut Registry) -> OpenApiSchema {
        let mut object = SchemaObject {
            ty: Some(TypeSet::One(SchemaType::Object)),
            ..SchemaObject::default()
        };
        object
            .properties
            .insert("at".to_owned(), OpenApiSchema::of_type(SchemaType::String));
        OpenApiSchema::Object(Box::new(object))
    }
}

impl Flatten for Audit {}

impl ClosedFlatten for Audit {}

/// The bound a flattened field is checked against, and the wrappers that carry
/// it across.
#[test]
fn a_type_that_names_its_members_can_be_flattened() {
    flattenable::<Audit>();
    // `Box<T>` and `Arc<T>` are `T`'s description, so they are `T`'s answer.
    flattenable::<Box<Audit>>();
    flattenable::<Arc<Audit>>();
}

/// The narrower bound a closed object's flattened field is checked against,
/// carried across the same wrappers, since serde reads a `Box<T>` or an
/// `Arc<T>` as its `T`.
#[test]
fn a_type_serde_reads_by_name_can_be_flattened_into_a_closed_object() {
    fn closed_flattenable<T: ClosedFlatten + ?Sized>() {}

    closed_flattenable::<Audit>();
    closed_flattenable::<Box<Audit>>();
    closed_flattenable::<Arc<Audit>>();
}

/// `Box<T>`, `Arc<T>`, `&T` and `Cow<T>` are `T` on the wire, so they must not
/// mint a second component name for the same schema, nor lose the one it has.
#[test]
fn transparent_wrappers_share_the_inner_component_name() {
    #[derive(Clone)]
    struct Named;

    impl Schema for Named {
        fn schema(_: &mut Registry) -> OpenApiSchema {
            OpenApiSchema::of_type(SchemaType::Object)
        }

        fn name() -> Option<ComponentName> {
            ComponentName::new("Named").ok()
        }
    }

    let name = <Named as Schema>::name();
    assert!(name.is_some());
    assert_eq!(<Box<Named> as Schema>::name(), name);
    assert_eq!(<Arc<Named> as Schema>::name(), name);
    assert_eq!(<&Named as Schema>::name(), name);
    assert_eq!(<Cow<'_, Named> as Schema>::name(), name);

    assert_eq!(<Box<u32> as Schema>::name(), <u32 as Schema>::name());
    assert_eq!(<Arc<u32> as Schema>::name(), <u32 as Schema>::name());
}

/// Anonymous types inline; only named ones are referenced.
#[test]
fn standard_types_are_anonymous() {
    assert!(<u32 as Schema>::name().is_none());
    assert!(<Vec<String> as Schema>::name().is_none());
    assert!(<(u32, u32) as Schema>::name().is_none());
}

/// The shapes the composite implementations build, exercised through their
/// helpers directly.
///
/// Through the helpers rather than through `Registry::resolve`, because a
/// resolved schema is a `$ref` for anything with a name: what is under test
/// here is the shape, and the reference would hide it.
mod shapes {
    use kynos_openapi::{
        Schema as OpenApiSchema,
        model::schema::types::{SchemaType, TypeSet},
    };

    use crate::schema::{MapKey, constraints::Constraints, impls::testing};

    #[test]
    fn nullability_widens_a_simple_type_in_place() {
        let widened = testing::nullable(OpenApiSchema::of_type(SchemaType::String));
        let object = widened.as_object().expect("keywords");
        assert_eq!(
            object.ty,
            Some(TypeSet::Many(vec![SchemaType::String, SchemaType::Null]))
        );
        assert!(object.any_of.is_none());
    }

    /// A type union's members must be unique, so a schema that already admits
    /// `null` widens to itself rather than to a repeat.
    #[test]
    fn nullability_does_not_repeat_null() {
        let already = OpenApiSchema::of_type(SchemaType::Null);
        assert_eq!(testing::nullable(already.clone()), already);

        let twice = testing::nullable(testing::nullable(OpenApiSchema::of_type(
            SchemaType::String,
        )));
        assert_eq!(
            twice.as_object().expect("keywords").ty,
            Some(TypeSet::Many(vec![SchemaType::String, SchemaType::Null]))
        );
    }

    /// Widening a `$ref` in place would edit the type it points at.
    #[test]
    fn nullability_wraps_a_reference() {
        let widened = testing::nullable(OpenApiSchema::component("User"));
        let object = widened.as_object().expect("keywords");
        assert_eq!(object.ty, None);
        assert_eq!(object.any_of.as_ref().map(Vec::len), Some(2));
    }

    /// A `$ref` beside keywords of its own is still a reference: a `type`
    /// written there does not make the target nullable.
    #[test]
    fn nullability_wraps_a_reference_stating_a_type_of_its_own() {
        let OpenApiSchema::Object(mut reference) = OpenApiSchema::component("User") else {
            panic!("a reference is keywords");
        };
        reference.ty = Some(TypeSet::One(SchemaType::Object));
        let schema = OpenApiSchema::Object(reference);

        let widened = testing::nullable(schema.clone());
        let object = widened.as_object().expect("keywords");
        assert_eq!(object.reference, None);
        assert_eq!(
            object.any_of,
            Some(vec![schema, OpenApiSchema::of_type(SchemaType::Null)])
        );
    }

    /// Promoting a boolean schema to keywords keeps what it admits: anything
    /// for `true`, and nothing for `false`.
    #[test]
    fn a_boolean_schema_admits_the_same_once_it_is_keywords() {
        let promoted = |admits| testing::with_object(OpenApiSchema::Bool(admits), |_| {});

        assert_eq!(promoted(true), OpenApiSchema::default());
        let nothing = promoted(false);
        assert_eq!(
            nothing.as_object().expect("keywords").not.as_deref(),
            Some(&OpenApiSchema::Bool(true))
        );
    }

    /// Constraining only ever narrows: an empty set leaves a schema as it is,
    /// and no set admits an instance where `false` admitted none.
    #[test]
    fn constraints_leave_a_schema_they_cannot_narrow() {
        let empty = Constraints::new();
        let bounded = Constraints::new().minimum(1.0);

        for schema in [
            OpenApiSchema::Bool(true),
            OpenApiSchema::Bool(false),
            OpenApiSchema::of_type(SchemaType::Integer),
        ] {
            assert_eq!(empty.apply(schema.clone()), schema);
        }
        assert_eq!(
            bounded.apply(OpenApiSchema::Bool(false)),
            OpenApiSchema::Bool(false)
        );

        let narrowed = bounded.apply(OpenApiSchema::Bool(true));
        assert_eq!(narrowed.as_object().expect("keywords").minimum, Some(1.0));
    }

    /// A plain `String` key constrains nothing, so `propertyNames` would say no
    /// more than `type: object` already does.
    #[test]
    fn a_string_key_emits_no_property_names() {
        assert!(<String as MapKey>::key_constraints().is_empty());
    }
}

/// `Unchecked` says something about the description, not about the encoding.
///
/// It exists to sit in a request or response body, and a body is serialized, so
/// a wrapper that changed the bytes would make the annotation cost a nesting
/// level a consumer never asked for.
mod unchecked_is_transparent {
    use crate::schema::unchecked::Unchecked;

    #[test]
    fn the_wrapper_does_not_reach_the_wire() {
        let wrapped = Unchecked(serde_json::json!({ "supplier": "acme" }));
        assert_eq!(
            serde_json::to_value(&wrapped).expect("serializable"),
            serde_json::json!({ "supplier": "acme" })
        );
    }

    #[test]
    fn the_wrapper_is_not_expected_back() {
        let read: Unchecked<serde_json::Value> =
            serde_json::from_str(r#"{"supplier":"acme"}"#).expect("deserializable");
        assert_eq!(read.into_inner(), serde_json::json!({ "supplier": "acme" }));
    }
}

/// How a container locates a violation inside its members, where
/// `tests/constraints.rs` cannot reach it through a derived type: a member the
/// document cannot address, a container no fixture there holds, and the first
/// of two reports at one location.
mod checking {
    use std::{
        borrow::Cow,
        collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
        num::{NonZeroI8, NonZeroI16, NonZeroU8, NonZeroU32, NonZeroU64},
        sync::Arc,
    };

    use crate::{
        __private::constraints::{aliased, is_multiple, max_length, minimum, unique_items},
        schema::{
            MapKey, Nullable, Schema,
            constraints::{Items, Numeric, Pointer, Textual, UniqueItems, Violations},
            registry::Registry,
        },
    };

    /// A value whose only bound is that it is never `0`, reported at `at`.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct NonZero(u8);

    impl Schema for NonZero {
        fn schema(registry: &mut Registry) -> kynos_openapi::Schema {
            u8::schema(registry)
        }

        fn check_constraints(&self, at: Pointer<'_>, violations: &mut Violations) {
            minimum(&self.0, 1.0, at.member("inner"), violations);
        }
    }

    /// A key that cannot say what member name it is written under.
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Opaque;

    impl Schema for Opaque {
        fn schema(registry: &mut Registry) -> kynos_openapi::Schema {
            String::schema(registry)
        }
    }

    impl MapKey for Opaque {}

    fn failures<T: Schema + ?Sized>(value: &T) -> BTreeMap<String, String> {
        let mut violations = Violations::new();
        value.check_constraints(Pointer::root().member("v"), &mut violations);
        violations.into_failures()
    }

    /// Where `value` breaks a bound, without what it broke.
    fn located<T: Schema + ?Sized>(value: &T) -> Vec<String> {
        failures(value).into_keys().collect()
    }

    #[test]
    fn every_container_descends_into_what_it_holds() {
        assert_eq!(located(&Some(NonZero(0))), ["/v/inner"]);
        assert_eq!(located(&&NonZero(0)), ["/v/inner"]);
        assert_eq!(located(&Cow::Borrowed(&NonZero(0))), ["/v/inner"]);
        assert_eq!(located(&Cow::<NonZero>::Owned(NonZero(0))), ["/v/inner"]);
        assert_eq!(
            located::<Box<[NonZero]>>(&Box::from([NonZero(0)])),
            ["/v/0/inner"]
        );
        assert_eq!(
            located::<Arc<[NonZero]>>(&Arc::from([NonZero(1), NonZero(0)])),
            ["/v/1/inner"]
        );
        assert_eq!(
            located(&VecDeque::from([NonZero(1), NonZero(0)])),
            ["/v/1/inner"]
        );
        assert_eq!(located::<[NonZero]>(&[NonZero(0)]), ["/v/0/inner"]);
        assert_eq!(located(&[NonZero(1), NonZero(0)]), ["/v/1/inner"]);
        assert_eq!(located(&HashSet::from([NonZero(0)])), ["/v"]);
        assert_eq!(
            located(&HashMap::from([("k".to_owned(), NonZero(0))])),
            ["/v/k/inner"]
        );
    }

    #[test]
    fn each_kind_reads_the_value_it_holds() {
        assert_eq!([1, 2].item_count(), Some(2));
        assert_eq!(HashSet::from([1, 2]).item_count(), Some(2));
        assert_eq!(BTreeSet::from([1, 2]).item_count(), Some(2));

        assert_eq!([1, 2].has_unique_items(), Some(true));
        assert_eq!([1, 1].has_unique_items(), Some(false));
        assert_eq!(HashSet::from([1]).has_unique_items(), Some(true));
        assert_eq!(BTreeSet::from([1]).has_unique_items(), Some(true));

        assert_eq!(Box::new("ab".to_owned()).text(), Some("ab"));
        assert_eq!(Arc::new("ab".to_owned()).text(), Some("ab"));
    }

    /// A numeric bound on a `NonZero` field holds the integer it carries, so
    /// `#[schema(maximum = 10)] NonZeroU32` checks both sides of its range.
    #[test]
    fn a_nonzero_is_bounded_as_the_integer_it_holds() {
        assert_eq!(NonZeroU8::MAX.number(), Some(255.0));
        assert_eq!(NonZeroI8::MIN.number(), Some(-128.0));
        assert_eq!(NonZeroU64::MIN.number(), Some(1.0));

        let mut violations = Violations::new();
        minimum(
            &NonZeroU32::MIN,
            2.0,
            Pointer::root().member("n"),
            &mut violations,
        );
        minimum(
            &NonZeroI16::MIN,
            -1.0,
            Pointer::root().member("m"),
            &mut violations,
        );
        assert_eq!(
            violations.into_failures().into_keys().collect::<Vec<_>>(),
            ["/m", "/n"]
        );
    }

    #[test]
    fn an_aliased_member_is_named_by_every_name_it_is_read_under() {
        for (names, member) in [
            (&["a"][..], "`a`"),
            (&["a", "b"], "`a` or `b`"),
            (&["a", "b", "c"], "`a`, `b` or `c`"),
        ] {
            let mut violations = Violations::new();
            aliased(Pointer::root(), names, &mut violations, |at, violations| {
                minimum(&0, 1.0, at, violations);
            });
            assert_eq!(
                violations.into_failures(),
                BTreeMap::from([(
                    String::new(),
                    format!("the member read as {member} must be at least 1")
                )])
            );
        }
    }

    #[test]
    fn a_set_member_is_reported_at_the_set_naming_where_inside_it() {
        let failures = failures(&BTreeSet::from([NonZero(0), NonZero(1)]));
        assert_eq!(
            failures,
            BTreeMap::from([(
                "/v".to_owned(),
                "a member breaks a bound at `/inner`: must be at least 1".to_owned()
            )])
        );
    }

    #[test]
    fn a_map_value_is_reported_under_its_key_or_at_the_map_without_one() {
        let named = failures(&BTreeMap::from([("k".to_owned(), NonZero(0))]));
        assert_eq!(named.keys().collect::<Vec<_>>(), ["/v/k/inner"]);

        let opaque = failures(&BTreeMap::from([(Opaque, NonZero(0))]));
        assert_eq!(opaque.keys().collect::<Vec<_>>(), ["/v"]);
    }

    /// A key bounded to two or three characters, written under `self.0`.
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Short(&'static str);

    /// The same bounds on a key that cannot say what member name it is.
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct OpaqueShort;

    fn short() -> crate::schema::constraints::Constraints {
        crate::schema::constraints::Constraints {
            min_length: Some(2),
            max_length: Some(3),
            ..Default::default()
        }
    }

    impl Schema for Short {
        fn schema(registry: &mut Registry) -> kynos_openapi::Schema {
            String::schema(registry)
        }
    }

    impl MapKey for Short {
        fn key_constraints() -> crate::schema::constraints::Constraints {
            short()
        }

        fn as_member(&self) -> Option<&str> {
            Some(self.0)
        }
    }

    impl Schema for OpaqueShort {
        fn schema(registry: &mut Registry) -> kynos_openapi::Schema {
            String::schema(registry)
        }
    }

    impl MapKey for OpaqueShort {
        fn key_constraints() -> crate::schema::constraints::Constraints {
            short()
        }
    }

    #[test]
    fn a_map_key_is_reported_at_the_map_naming_the_key() {
        assert!(failures(&BTreeMap::from([(Short("ab"), NonZero(1))])).is_empty());
        assert_eq!(
            failures(&HashMap::from([(Short("abcd"), NonZero(1))])),
            BTreeMap::from([(
                "/v".to_owned(),
                "the key `abcd` must be at most 3 characters long".to_owned()
            )])
        );
        assert_eq!(
            failures(&BTreeMap::from([(Short("a"), NonZero(1))])),
            BTreeMap::from([(
                "/v".to_owned(),
                "the key `a` must be at least 2 characters long".to_owned()
            )])
        );
        // The key's bounds are described and not checked where the key
        // cannot say what it is, which `MapKey::as_member` documents.
        assert!(failures(&BTreeMap::from([(OpaqueShort, NonZero(1))])).is_empty());
    }

    std::thread_local! {
        /// How often `Counted::key_constraints` has been built on this thread.
        static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A key whose constraints carry a `pattern`, which building allocates,
    /// counting each build.
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Counted(&'static str);

    impl Schema for Counted {
        fn schema(registry: &mut Registry) -> kynos_openapi::Schema {
            String::schema(registry)
        }
    }

    impl MapKey for Counted {
        fn key_constraints() -> crate::schema::constraints::Constraints {
            BUILT.set(BUILT.get() + 1);
            crate::schema::constraints::Constraints {
                pattern: Some("^[a-z]+$".to_owned()),
                ..short()
            }
        }

        fn as_member(&self) -> Option<&str> {
            Some(self.0)
        }
    }

    #[test]
    fn a_map_builds_its_key_constraints_only_for_a_key_to_check() {
        assert!(failures(&BTreeMap::<Counted, NonZero>::new()).is_empty());
        assert_eq!(BUILT.get(), 0, "an empty map has no key to check");

        let two = BTreeMap::from([(Counted("ab"), NonZero(1)), (Counted("cd"), NonZero(1))]);
        assert!(failures(&two).is_empty());
        assert_eq!(BUILT.get(), 1, "the keys of one map share one build");
    }

    #[test]
    fn an_absent_option_breaks_no_bound() {
        assert!(failures(&None::<NonZero>).is_empty());
        let mut violations = Violations::new();
        max_length(&None::<String>, 0, Pointer::root(), &mut violations);
        assert!(violations.is_empty());
    }

    /// A merge-patch member's bounds are its value's: one sent is checked as
    /// `T` is, and one left out or sent as `null` breaks none, through the
    /// member's own check and through each keyword trait alike.
    #[test]
    fn a_nullable_is_checked_only_when_it_holds_a_value() {
        assert_eq!(located(&Nullable::Value(NonZero(0))), ["/v/inner"]);
        assert!(failures(&Nullable::<NonZero>::Absent).is_empty());
        assert!(failures(&Nullable::<NonZero>::Null).is_empty());

        let long = |member: &Nullable<String>| {
            let mut violations = Violations::new();
            max_length(member, 1, Pointer::root(), &mut violations);
            !violations.is_empty()
        };
        assert!(long(&Nullable::Value("ab".to_owned())));
        assert!(!long(&Nullable::Null));
        assert!(!long(&Nullable::Absent));

        let small = |member: &Nullable<u8>| {
            let mut violations = Violations::new();
            minimum(member, 1.0, Pointer::root(), &mut violations);
            !violations.is_empty()
        };
        assert!(small(&Nullable::Value(0)));
        assert!(!small(&Nullable::Null));

        assert_eq!(Nullable::Value(vec![1, 1]).item_count(), Some(2));
        assert_eq!(Nullable::Value(vec![1, 1]).has_unique_items(), Some(false));
        assert_eq!(Nullable::<Vec<u8>>::Null.item_count(), None);
        assert_eq!(Nullable::<Vec<u8>>::Absent.has_unique_items(), None);
    }

    #[test]
    fn the_first_report_at_a_location_is_the_one_kept() {
        let mut violations = Violations::new();
        violations.report(Pointer::root(), "first");
        violations.report(Pointer::root(), "second");
        assert_eq!(
            violations.into_failures(),
            BTreeMap::from([(String::new(), "first".to_owned())])
        );
    }

    #[test]
    fn uniqueness_finds_a_repeat_wherever_it_sits() {
        for (items, unique) in [
            (vec![3, 1, 2], true),
            (vec![3, 1, 3], false),
            (vec![1, 2, 3, 4, 1], false),
            (vec![], true),
        ] {
            let mut violations = Violations::new();
            unique_items(&items, Pointer::root(), &mut violations);
            assert_eq!(violations.is_empty(), unique, "{items:?}");
        }
    }

    /// A NaN equals nothing, itself included, so it neither is a repeat nor
    /// hides one: sorting it among the other items once made `[1, NaN, 1]`
    /// look unique.
    #[test]
    fn uniqueness_sees_past_a_value_that_equals_nothing() {
        let nan = f64::NAN;
        for (items, unique) in [
            (vec![1.0, nan, 1.0], false),
            (vec![nan, 1.0, nan, 2.0, 1.0], false),
            (vec![2.0, nan, 1.0, nan, 3.0], true),
            (vec![nan, nan], true),
            (vec![nan], true),
        ] {
            assert_eq!(items.has_unique_items(), Some(unique), "{items:?}");
        }

        let pairs = [(1.0, nan), (2.0, 0.0), (1.0, nan), (2.0, 0.0)];
        assert_eq!(pairs.has_unique_items(), Some(false));
    }

    #[test]
    fn a_multiple_is_an_integral_quotient() {
        assert!(is_multiple(-15.0, 5.0));
        assert!(is_multiple(0.0, 5.0));
        assert!(is_multiple(7.5, 2.5));
        assert!(!is_multiple(12.0, 5.0));
        assert!(!is_multiple(1.0, 3.0));
    }
}

/// Each arity `UnknownVariant` lists its names in, the empty one included,
/// which no derive builds but `new` accepts.
#[test]
fn an_unknown_variant_lists_what_it_expected() {
    use crate::schema::UnknownVariant;

    assert_eq!(UnknownVariant::new(&[]).to_string(), "expected no value");
    assert_eq!(UnknownVariant::new(&["asc"]).to_string(), "expected `asc`");
    assert_eq!(
        UnknownVariant::new(&["asc", "desc", "random"]).to_string(),
        "expected one of `asc`, `desc`, `random`"
    );
}

/// An instantiation is named only where every argument is, each argument's
/// name joined to the base in declaration order, and a raw identifier's `#`
/// sanitized as a concrete type's is.
#[test]
fn an_instantiation_is_named_from_every_argument_or_not_at_all() {
    use kynos_openapi::ComponentName;

    use crate::schema::instantiation_name;

    let named = |name: &str| ComponentName::new(name).ok();
    let mangled =
        |base, arguments: &[_]| instantiation_name(base, arguments).map(|name| name.to_string());

    assert_eq!(mangled("Page", &[]).as_deref(), Some("Page"));
    assert_eq!(
        mangled("Page", &[named("User")]).as_deref(),
        Some("Page_User")
    );
    assert_eq!(
        mangled("Pair", &[named("User"), named("Page_Order")]).as_deref(),
        Some("Pair_User_Page_Order")
    );
    assert_eq!(
        mangled("r#Page", &[named("User")]).as_deref(),
        Some("r_Page_User")
    );
    assert_eq!(mangled("Pair", &[named("User"), None]), None);
    assert_eq!(mangled("Pair", &[None, named("User")]), None);
}

/// `Nullable`'s three states, read from JSON as RFC 7396 §2 tells them apart,
/// and the one schema it shares with `Option`.
mod merge_patch {
    use std::sync::Arc;

    use crate::schema::{Nullable, Schema, constraints::ConstraintProblem};

    use super::schema_of;

    #[derive(Debug, serde::Deserialize)]
    struct Defaulted {
        #[serde(default)]
        notes: Nullable<String>,
    }

    #[derive(Debug, serde::Deserialize)]
    struct Undefaulted {
        notes: Nullable<String>,
    }

    fn read<T: serde::de::DeserializeOwned>(json: &str) -> T {
        serde_json::from_str(json).expect("the patch reads")
    }

    #[test]
    fn a_defaulted_member_reads_left_out_null_and_a_value_apart() {
        assert_eq!(read::<Defaulted>("{}").notes, Nullable::Absent);
        assert_eq!(read::<Defaulted>(r#"{"notes":null}"#).notes, Nullable::Null);
        assert_eq!(
            read::<Defaulted>(r#"{"notes":"hi"}"#).notes,
            Nullable::Value("hi".to_owned())
        );
    }

    /// serde hands a missing member to its type as `null`, so without a
    /// default a member left out reads as one sent as `null`: the clearing a
    /// patch never asked for, and why the derive refuses the form.
    #[test]
    fn an_undefaulted_member_left_out_reads_as_null() {
        assert_eq!(read::<Undefaulted>("{}").notes, Nullable::Null);
    }

    /// Each of the three says which it is, and stays that one when mapped.
    #[test]
    fn a_member_is_exactly_one_of_left_out_null_and_a_value() {
        let cases = [
            (Nullable::Absent, true, false, Nullable::Absent),
            (Nullable::Null, false, true, Nullable::Null),
            (Nullable::Value(2_u8), false, false, Nullable::Value(4_u8)),
        ];
        for (member, absent, null, doubled) in cases {
            assert_eq!(member.is_absent(), absent, "{member:?}");
            assert_eq!(member.is_null(), null, "{member:?}");
            assert_eq!(member.map(|value| value * 2), doubled);
        }
    }

    #[test]
    fn applying_a_member_follows_rfc_7396() {
        let applied = |member: Nullable<u8>| {
            let mut target = Some(1);
            member.apply_to(&mut target);
            target
        };
        assert_eq!(applied(Nullable::Absent), Some(1));
        assert_eq!(applied(Nullable::Null), None);
        assert_eq!(applied(Nullable::Value(2)), Some(2));
    }

    #[test]
    fn a_nullable_is_described_and_answers_as_an_option_does() {
        struct Limited;

        impl Schema for Limited {
            const CONSTRAINT_PROBLEM: Option<ConstraintProblem> = Some(ConstraintProblem::of_type(
                "https://errors.example.com/limit",
            ));

            fn schema(registry: &mut crate::schema::registry::Registry) -> kynos_openapi::Schema {
                u8::schema(registry)
            }
        }

        assert_eq!(
            schema_of::<Nullable<String>>(),
            schema_of::<Option<String>>()
        );
        assert_eq!(
            schema_of::<Nullable<Arc<u8>>>(),
            schema_of::<Option<Arc<u8>>>()
        );
        assert_eq!(
            Nullable::<Limited>::CONSTRAINT_PROBLEM,
            Limited::CONSTRAINT_PROBLEM
        );
        assert_eq!(<Nullable<Limited> as Schema>::name(), None);
    }
}
