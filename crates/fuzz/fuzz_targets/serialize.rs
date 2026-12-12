#![no_main]
//! jiter's serializer is meant to write what serde_json writes, byte for byte, compact and indented.
//! The input is used
//! twice: as JSON, to check a parsed value against serde_json and that it parses back to itself,
//! and as raw bytes that numbers and strings are made from, which reaches values that are rare
//! or impossible in JSON text.

use std::collections::BTreeMap;

use jiter::JsonValue;
use libfuzzer_sys::fuzz_target;
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};

/// Serializes a [`JsonValue`] through serde, so that serde_json writes the same DOM as jiter.
struct SerdeJsonValue<'a>(&'a JsonValue<'a>);

impl Serialize for SerdeJsonValue<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            JsonValue::Null => serializer.serialize_unit(),
            JsonValue::Bool(b) => serializer.serialize_bool(*b),
            JsonValue::Int(i) => serializer.serialize_i64(*i),
            JsonValue::BigInt(b) => serializer.collect_str(b),
            JsonValue::Float(f) => serializer.serialize_f64(*f),
            JsonValue::Str(s) => serializer.serialize_str(s),
            JsonValue::Array(array) => {
                let mut seq = serializer.serialize_seq(Some(array.len()))?;
                for value in array.iter() {
                    seq.serialize_element(&SerdeJsonValue(value))?;
                }
                seq.end()
            }
            JsonValue::Object(object) => {
                let mut map = serializer.serialize_map(Some(object.len()))?;
                for (key, value) in object.iter() {
                    map.serialize_entry(key.as_ref(), &SerdeJsonValue(value))?;
                }
                map.end()
            }
        }
    }
}

/// A parsed document is written as serde_json writes it, and what is written parses back to it.
fn check_document(data: &[u8]) {
    let Ok(value) = JsonValue::parse(data, false) else {
        return;
    };
    let json = value.to_json();
    // a big int is written as a string by `collect_str`, and as a number by jiter
    if !has(&value, &|value| matches!(value, JsonValue::BigInt(_))) {
        let expected = serde_json::to_vec(&SerdeJsonValue(&value)).unwrap();
        assert_eq!(text(&json), text(&expected));
    }
    let pretty = value.to_json_pretty(2);
    if !has(&value, &|value| matches!(value, JsonValue::BigInt(_))) {
        let expected = serde_json::to_vec_pretty(&SerdeJsonValue(&value)).unwrap();
        assert_eq!(text(&pretty), text(&expected));
    }
    // indentation is only whitespace, whatever its width
    let width = data.len() % 40;
    for pretty in [pretty, value.to_json_pretty(width)] {
        let round_trip = JsonValue::parse(&pretty, false).expect("indented output is not valid JSON");
        assert_eq!(round_trip.to_json(), json, "indent {width}");
    }
    let round_trip = JsonValue::parse(&json, false).expect("output is not valid JSON");
    // a number too large for a float, `2e522`, is parsed as infinity and written as `null`
    if !has(&value, &|value| matches!(value, JsonValue::Float(f) if !f.is_finite())) {
        assert_eq!(round_trip, value, "{}", text(&json));
    }
}

/// Whether `test` holds for `value` or for any value inside it.
fn has(value: &JsonValue, test: &impl Fn(&JsonValue) -> bool) -> bool {
    test(value)
        || match value {
            JsonValue::Array(array) => array.iter().any(|value| has(value, test)),
            JsonValue::Object(object) => object.iter().any(|(_, value)| has(value, test)),
            _ => false,
        }
}

/// Numbers and strings made from the bytes are written as serde_json writes them.
fn check_typed(data: &[u8]) {
    let (words, _) = data.as_chunks::<8>();
    let unsigned: Vec<u64> = words.iter().map(|word| u64::from_le_bytes(*word)).collect();
    let signed: Vec<i64> = unsigned.iter().map(|n| *n as i64).collect();
    let small: Vec<i32> = unsigned.iter().map(|n| (*n >> 40) as i32 - (1 << 23)).collect();
    let doubles: Vec<f64> = unsigned.iter().map(|n| f64::from_bits(*n)).collect();
    let singles: Vec<f32> = unsigned.iter().map(|n| f32::from_bits(*n as u32)).collect();
    // floats with few digits, which random bits all but never are
    let decimals: Vec<f64> = unsigned
        .iter()
        .map(|n| {
            let digits = (n >> 56) % 18;
            let places = (n >> 48) % 12;
            let sign = if n & (1 << 47) == 0 { 1.0 } else { -1.0 };
            sign * (n % 10u64.pow(digits as u32)) as f64 / 10f64.powi(places as i32)
        })
        .collect();
    let lossy = String::from_utf8_lossy(data);
    let pieces: Vec<&str> = lossy.split('\u{fffd}').collect();
    let keyed: BTreeMap<&str, Option<bool>> = pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| (*piece, [None, Some(false), Some(true)][index % 3]))
        .collect();
    let int_keyed: BTreeMap<i64, u8> = signed.iter().map(|n| (*n, *n as u8)).collect();

    let value = (
        (unsigned, signed, small),
        (doubles, singles, decimals),
        (lossy.as_ref(), pieces, keyed, int_keyed),
    );
    let expected = serde_json::to_vec(&value).unwrap();
    let json = jiter::serde::to_vec(&value).unwrap();
    assert_eq!(text(&json), text(&expected));
    let expected_pretty = serde_json::to_vec_pretty(&value).unwrap();
    let pretty = jiter::serde::to_vec_pretty(&value).unwrap();
    assert_eq!(text(&pretty), text(&expected_pretty));
    // appending to a buffer that has something in it, and too little room, gives the same
    let mut buf = b"x".to_vec();
    jiter::serde::write_to_vec(&mut buf, &value).unwrap();
    assert_eq!(text(&buf[1..]), text(&expected));
}

fn text(json: &[u8]) -> &str {
    std::str::from_utf8(json).expect("output is not UTF-8")
}

fuzz_target!(|data: &[u8]| {
    check_document(data);
    check_typed(data);
});
