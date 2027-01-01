use std::collections::BTreeMap;

use serde::Deserialize;

use jiter::serde::{Error, JiterDeserializer, from_slice, from_slice_jsonc, from_str, from_str_jsonc};

fn de_f64_inf_nan(s: &str) -> f64 {
    let mut de = JiterDeserializer::new(s.as_bytes()).with_allow_inf_nan();
    let v = f64::deserialize(&mut de).unwrap();
    de.finish().unwrap();
    v
}

fn de_value_inf_nan(s: &str) -> serde_json::Value {
    let mut de = JiterDeserializer::new(s.as_bytes()).with_allow_inf_nan();
    let v = serde_json::Value::deserialize(&mut de).unwrap();
    de.finish().unwrap();
    v
}

/// A byte that no value starts with is "expected value", as it is from `JsonValue::parse` and
/// `serde_json`, for a `serde_json::Value` or an `f64`, and not an invalid number.
#[test]
fn byte_no_value_starts_with() {
    for json in ["\u{1}", "x", "@", "[x]", "{\"a\": x}", "[1, +1]"] {
        let expected = serde_json::from_str::<serde_json::Value>(json).unwrap_err().to_string();
        assert!(expected.starts_with("expected value"), "{json:?}: {expected}");
        let value_error = jiter::JsonValue::parse(json.as_bytes(), false).unwrap_err();
        assert_eq!(value_error.description(json.as_bytes()), expected, "{json:?}");
        let error = from_str::<serde_json::Value>(json).unwrap_err();
        assert_eq!(error.description(json.as_bytes()), expected, "{json:?}");
    }
    for json in ["[x]", "[1, x]"] {
        let expected = serde_json::from_str::<Vec<f64>>(json).unwrap_err().to_string();
        let error = from_str::<Vec<f64>>(json).unwrap_err();
        assert_eq!(error.description(json.as_bytes()), expected, "{json:?}");
    }
}

#[test]
fn primitives() {
    assert!(from_str::<bool>("true").unwrap());
    assert_eq!(from_str::<i64>("-42").unwrap(), -42);
    assert_eq!(from_str::<u64>("42").unwrap(), 42);
    assert!((from_str::<f64>("2.5").unwrap() - 2.5).abs() < f64::EPSILON);
    assert_eq!(from_str::<String>(r#""hello""#).unwrap(), "hello");
    assert_eq!(from_str::<Option<i64>>("null").unwrap(), None);
    assert_eq!(from_str::<Option<i64>>("5").unwrap(), Some(5));
    assert_eq!(from_str::<()>("null").unwrap(), ());
}

#[test]
fn vecs_and_maps() {
    assert_eq!(from_str::<Vec<i64>>("[1, 2, 3]").unwrap(), vec![1, 2, 3]);
    assert_eq!(from_str::<Vec<i64>>("[]").unwrap(), Vec::<i64>::new());

    let map: BTreeMap<String, i64> = from_str(r#"{"a": 1, "b": 2}"#).unwrap();
    assert_eq!(map, BTreeMap::from([("a".to_string(), 1), ("b".to_string(), 2)]));

    // integer keys (parsed from the key string)
    let map: BTreeMap<u32, String> = from_str(r#"{"1": "one", "2": "two"}"#).unwrap();
    assert_eq!(map, BTreeMap::from([(1, "one".to_string()), (2, "two".to_string())]));
}

#[derive(Deserialize, PartialEq, Debug)]
struct Person<'a> {
    name: &'a str,
    age: u8,
    phones: Vec<&'a str>,
}

#[test]
fn borrowed_struct() {
    let data = r#"{"name": "John Doe", "age": 43, "phones": ["+44 111", "+44 222"]}"#;
    let person: Person = from_str(data).unwrap();
    assert_eq!(
        person,
        Person {
            name: "John Doe",
            age: 43,
            phones: vec!["+44 111", "+44 222"],
        }
    );
}

#[test]
fn zero_copy_borrowed_str() {
    // unescaped `&str` borrows from the input: the slice points inside the input buffer
    let data = br#""no escapes here""#;
    let s: &str = from_slice(data).unwrap();
    assert_eq!(s, "no escapes here");
    let input = data.as_ptr() as usize..(data.as_ptr() as usize + data.len());
    assert!(
        input.contains(&(s.as_ptr() as usize)),
        "string should borrow from input"
    );
}

#[test]
fn escaped_string_is_owned() {
    // escapes force decoding onto the tape; deserializing to an owned `String` works
    let s: String = from_str(r#""tab\tnewline\n""#).unwrap();
    assert_eq!(s, "tab\tnewline\n");
}

#[test]
fn borrowed_str_with_escape_errors() {
    // an escaped `&str` can't be borrowed (same as serde_json)
    let err = from_str::<&str>(r#""has \t escape""#).unwrap_err();
    assert!(matches!(err, Error::Data { .. }));
}

#[derive(Deserialize, PartialEq, Debug)]
struct Nested {
    inner: Inner,
    list: Vec<Inner>,
}

#[derive(Deserialize, PartialEq, Debug)]
struct Inner {
    value: i64,
}

#[test]
fn nested() {
    let data = r#"{"inner": {"value": 1}, "list": [{"value": 2}, {"value": 3}]}"#;
    let nested: Nested = from_str(data).unwrap();
    assert_eq!(
        nested,
        Nested {
            inner: Inner { value: 1 },
            list: vec![Inner { value: 2 }, Inner { value: 3 }],
        }
    );
}

#[derive(Deserialize, PartialEq, Debug)]
enum Shape {
    Unit,
    Newtype(i64),
    Tuple(i64, i64),
    Struct { x: i64, y: i64 },
}

#[test]
fn enums() {
    assert_eq!(from_str::<Shape>(r#""Unit""#).unwrap(), Shape::Unit);
    assert_eq!(from_str::<Shape>(r#"{"Newtype": 7}"#).unwrap(), Shape::Newtype(7));
    assert_eq!(from_str::<Shape>(r#"{"Tuple": [1, 2]}"#).unwrap(), Shape::Tuple(1, 2));
    assert_eq!(
        from_str::<Shape>(r#"{"Struct": {"x": 1, "y": 2}}"#).unwrap(),
        Shape::Struct { x: 1, y: 2 }
    );
}

#[derive(Deserialize, PartialEq, Debug)]
struct Ordered {
    a: i64,
    b: String,
    c: bool,
    #[serde(default)]
    d: Option<i64>,
}

#[test]
fn field_order_independent() {
    let declared = Ordered {
        a: 1,
        b: "two".to_string(),
        c: true,
        d: Some(4),
    };

    // declaration order
    assert_eq!(
        from_str::<Ordered>(r#"{"a": 1, "b": "two", "c": true, "d": 4}"#).unwrap(),
        declared
    );
    // fully reversed order
    assert_eq!(
        from_str::<Ordered>(r#"{"d": 4, "c": true, "b": "two", "a": 1}"#).unwrap(),
        declared
    );
    // shuffled, unknown fields interspersed, `d` omitted
    let shuffled = r#"{"c": true, "x": [1, 2, 3], "b": "two", "y": {"z": null}, "a": 1}"#;
    assert_eq!(
        from_str::<Ordered>(shuffled).unwrap(),
        Ordered {
            a: 1,
            b: "two".to_string(),
            c: true,
            d: None,
        }
    );
}

#[test]
fn skips_unknown_fields() {
    // unknown fields are skipped
    let data = r#"{"value": 5, "unknown": [1, 2, {"deep": "nested"}], "more": null}"#;
    let inner: Inner = from_str(data).unwrap();
    assert_eq!(inner, Inner { value: 5 });
}

#[test]
fn trailing_data_errors() {
    assert!(from_str::<i64>("1 2").is_err());
    assert!(from_str::<Vec<i64>>("[1, 2] extra").is_err());
}

#[test]
fn wrong_type_errors() {
    let err = from_str::<i64>(r#""not a number""#).unwrap_err();
    // string where i64 expected
    assert!(matches!(err, Error::Data { .. }));
}

#[test]
fn type_error_carries_real_position() {
    #[derive(Deserialize, Debug)]
    #[allow(dead_code)]
    struct S {
        a: i64,
        b: i64,
    }
    // the error points at the offending value, not index 0
    let data = r#"{"a": 1, "b": "oops"}"#;
    let err = from_str::<S>(data).unwrap_err();
    assert!(matches!(err, Error::Data { .. }));
    assert_eq!(err.index(), Some(data.find("\"oops\"").unwrap()));
}

#[test]
fn top_level_unknown_variant_is_positioned() {
    // an unknown variant on a top-level enum is reported during variant identification and never
    // unwinds through `deserialize_any`, so the error must be positioned at the boundary rather than
    // reaching the caller as a bare, unpositioned `Message`
    let err = from_str::<Shape>(r#"{"Nope": 1}"#).unwrap_err();
    assert!(matches!(err, Error::Data { .. }), "got {err:?}");
    assert!(err.index().is_some(), "unknown-variant error should carry a position");
}

#[test]
fn error_resolves_to_line_and_column() {
    #[derive(Deserialize, Debug)]
    #[allow(dead_code)]
    struct S {
        a: i64,
        b: i64,
    }
    // error on line 3 resolves to a line/column
    let data = "{\n  \"a\": 1,\n  \"b\": \"oops\"\n}";
    let err = from_str::<S>(data).unwrap_err();
    let pos = err.get_position(data.as_bytes()).unwrap();
    assert_eq!(pos.line, 3);
    assert!(err.description(data.as_bytes()).contains("line 3 column"));
}

#[test]
fn from_slice_works() {
    let v: Vec<u8> = from_slice(b"[1, 2, 3]").unwrap();
    assert_eq!(v, vec![1, 2, 3]);
}

#[test]
fn recursion_limit_default_rejects_deep_nesting() {
    // beyond the default limit: a clean error, not a stack overflow
    let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
    let err = from_str::<serde_json::Value>(&deep).unwrap_err();
    assert!(matches!(&err, Error::Syntax(e) if e.error_type == jiter::JsonErrorType::RecursionLimitExceeded));
}

#[test]
fn recursion_limit_configurable() {
    let json = "[[[[[1]]]]]"; // 5 levels deep
    let mut de = JiterDeserializer::new(json.as_bytes()).with_recursion_limit(3);
    assert!(serde_json::Value::deserialize(&mut de).is_err());

    let mut de = JiterDeserializer::new(json.as_bytes()).with_recursion_limit(10);
    assert!(serde_json::Value::deserialize(&mut de).is_ok());
}

#[test]
fn recursion_limit_disabled_allows_deep_nesting() {
    // 300 levels exceeds the default of 200; disabling the limit deserializes it
    let deep = format!("{}1{}", "[".repeat(300), "]".repeat(300));
    let mut de = JiterDeserializer::new(deep.as_bytes()).disable_recursion_limit();
    assert!(serde_json::Value::deserialize(&mut de).is_ok());
    de.finish().unwrap();
}

#[test]
fn extra_tuple_elements_rejected() {
    // too many elements is an error, matching serde_json
    assert_eq!(from_str::<(i64, i64)>("[1, 2]").unwrap(), (1, 2));
    assert!(from_str::<(i64, i64)>("[1, 2, 3]").is_err());
    assert!(from_str::<[i64; 2]>("[1, 2, 3]").is_err());
}

/// Reads the first member of an object and stops, as a visitor is free to do.
#[derive(Debug, PartialEq)]
struct FirstMember(String, i64);

impl<'de> Deserialize<'de> for FirstMember {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FirstMemberVisitor;

        impl<'de> serde::de::Visitor<'de> for FirstMemberVisitor {
            type Value = FirstMember;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<FirstMember, A::Error> {
                let (key, value) = map.next_entry()?.ok_or_else(|| serde::de::Error::custom("empty"))?;
                Ok(FirstMember(key, value))
            }
        }

        deserializer.deserialize_map(FirstMemberVisitor)
    }
}

#[test]
fn unread_object_members_rejected() {
    let first = FirstMember("a".to_owned(), 1);
    assert_eq!(from_str::<FirstMember>(r#"{"a": 1}"#).unwrap(), first);
    assert_eq!(from_str::<Vec<FirstMember>>(r#"[{"a": 1}]"#).unwrap(), [first]);
    for invalid in [
        r#"[{"a": 1]"#,
        r#"[{"a": 1, 2]"#,
        r#"[{"a": 1, "b"]"#,
        r#"[{"a": 1 "b": 2}]"#,
        r#"{"a": 1"#,
    ] {
        assert!(serde_json::from_str::<Vec<FirstMember>>(invalid).is_err(), "{invalid}");
        assert!(from_str::<Vec<FirstMember>>(invalid).is_err(), "{invalid}");
    }
    let err = from_str::<FirstMember>(r#"{"a": 1, "b": 2}"#).unwrap_err();
    assert!(serde_json::from_str::<FirstMember>(r#"{"a": 1, "b": 2}"#).is_err());
    assert!(matches!(err, Error::Syntax(_)), "{err:?}");
}

#[derive(Debug, PartialEq)]
struct Keys(Vec<String>);

impl<'de> Deserialize<'de> for Keys {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct KeysVisitor;

        impl<'de> serde::de::Visitor<'de> for KeysVisitor {
            type Value = Keys;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a map")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Keys, A::Error> {
                let mut keys = Vec::new();
                while keys.len() < 2
                    && let Some(key) = map.next_key()?
                {
                    keys.push(key);
                }
                Ok(Keys(keys))
            }
        }

        deserializer.deserialize_map(KeysVisitor)
    }
}

#[derive(Debug, PartialEq)]
struct TwoValues(i64, Option<i64>);

impl<'de> Deserialize<'de> for TwoValues {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TwoValuesVisitor;

        impl<'de> serde::de::Visitor<'de> for TwoValuesVisitor {
            type Value = TwoValues;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a map")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<TwoValues, A::Error> {
                let _: Option<String> = map.next_key()?;
                let first = map.next_value()?;
                Ok(TwoValues(first, map.next_value().ok()))
            }
        }

        deserializer.deserialize_map(TwoValuesVisitor)
    }
}

#[test]
fn object_value_needs_a_key() {
    assert_eq!(from_str::<TwoValues>(r#"{"a": 1}"#).unwrap(), TwoValues(1, None));
    for invalid in [r#"{"a": 1 2}"#, r#"{"a": 1 2, "b": 3}"#, r#"{"a": 1, 2}"#] {
        let err = from_str::<TwoValues>(invalid).unwrap_err();
        assert!(matches!(err, Error::Syntax(_)), "{invalid}: {err:?}");
    }
}

#[test]
fn unread_object_values_rejected() {
    let keys = |keys: &[&str]| Keys(keys.iter().map(|&k| k.to_owned()).collect());
    assert_eq!(from_str::<Keys>("{}").unwrap(), keys(&[]));
    assert_eq!(from_str::<Keys>(r#"{"a": [1, {"x": 2}]}"#).unwrap(), keys(&["a"]));
    for invalid in [
        r#"{"a":}"#,
        r#"{"a":,"b":1}"#,
        r#"{"a":1 "b":2}"#,
        r#"{"a":1,}"#,
        r#"{"a":[1,}"#,
        r#"{"a":1,"b":}"#,
        r#"{"a":1,"b":2}"#,
        r#"{"a":1,"b":2,"c":3}"#,
        r#"{"a":1,"b":[}"#,
        r#"{"a":1,"b""#,
    ] {
        let err = from_str::<Keys>(invalid).unwrap_err();
        assert!(matches!(err, Error::Syntax(_)), "{invalid}: {err:?}");
    }
}

#[derive(Deserialize, Debug, PartialEq)]
enum Tree {
    Leaf,
    Node(Box<Tree>),
}

#[derive(Deserialize, PartialEq, Debug)]
enum Payload {
    Empty,
    Newtype(i64),
    Tuple(i64, i64),
    Struct { x: i64 },
}

#[test]
fn bare_string_variant_has_no_content() {
    assert_eq!(from_str::<Payload>(r#""Empty""#).unwrap(), Payload::Empty);
    assert_eq!(from_str::<Payload>(r#"{"Newtype": 1}"#).unwrap(), Payload::Newtype(1));
    assert_eq!(
        from_str::<Vec<Payload>>(r#"["Empty", {"Tuple": [1, 2]}, {"Struct": {"x": 1}}]"#).unwrap(),
        [Payload::Empty, Payload::Tuple(1, 2), Payload::Struct { x: 1 }]
    );

    for (json, expected) in [
        (r#""Newtype""#, "newtype"),
        (r#""Tuple""#, "tuple"),
        (r#""Struct""#, "struct"),
        (r#""Newtype" 1"#, "newtype"),
        (r#""Tuple" [1, 2]"#, "tuple"),
        (r#""Struct" {"x": 1}"#, "struct"),
    ] {
        assert!(serde_json::from_str::<Payload>(json).is_err(), "{json}");
        let err = from_str::<Payload>(json).unwrap_err();
        let message = format!("invalid type: unit variant, expected {expected} variant");
        assert!(err.to_string().starts_with(&message), "{json}: {err}");
    }

    for json in [
        r#"["Newtype" 1]"#,
        r#"["Empty", "Newtype" 1]"#,
        r#"["Tuple" [1, 2]]"#,
        r#"["Struct" {"x": 1}]"#,
        r#"["Newtype", 1]"#,
    ] {
        assert!(serde_json::from_str::<Vec<Payload>>(json).is_err(), "{json}");
        let err = from_str::<Vec<Payload>>(json).unwrap_err();
        assert!(
            err.to_string().starts_with("invalid type: unit variant"),
            "{json}: {err}"
        );
    }

    for json in [
        r#"{"k": "Newtype" 1}"#,
        r#"{"k": "Tuple" [1, 2]}"#,
        r#"{"k": "Struct" {"x": 1}}"#,
    ] {
        assert!(
            serde_json::from_str::<BTreeMap<String, Payload>>(json).is_err(),
            "{json}"
        );
        let err = from_str::<BTreeMap<String, Payload>>(json).unwrap_err();
        assert!(
            err.to_string().starts_with("invalid type: unit variant"),
            "{json}: {err}"
        );
    }
}

#[test]
fn recursion_limit_counts_enum_wrappers() {
    let nested = r#"{"Node":{"Node":{"Node":"Leaf"}}}"#; // 3 nested Node objects
    // each enum wrapper counts toward the limit
    let mut de = JiterDeserializer::new(nested.as_bytes()).with_recursion_limit(2);
    assert!(Tree::deserialize(&mut de).is_err());
    // a generous limit accepts it
    let mut de = JiterDeserializer::new(nested.as_bytes()).with_recursion_limit(10);
    assert!(Tree::deserialize(&mut de).is_ok());
}

#[test]
fn unit_variant_object_form() {
    // serde_json accepts `{"Unit": null}` for a unit variant
    assert_eq!(from_str::<Shape>(r#"{"Unit": null}"#).unwrap(), Shape::Unit);
    // the bare-string form still works
    assert_eq!(from_str::<Shape>(r#""Unit""#).unwrap(), Shape::Unit);
    // non-null content for a unit variant is rejected
    assert!(from_str::<Shape>(r#"{"Unit": 5}"#).is_err());
}

#[test]
fn recursion_limit_applies_to_skipped_fields() {
    #[derive(Deserialize, Debug)]
    #[allow(dead_code)]
    struct S {
        keep: i64,
    }
    // a deeply-nested skipped field hits the limit; disabling it accepts it (up to the skip ceiling)
    let deep = format!(r#"{{"skip": {}1{}, "keep": 5}}"#, "[".repeat(230), "]".repeat(230));
    assert!(from_str::<S>(&deep).is_err());

    let mut de = JiterDeserializer::new(deep.as_bytes()).disable_recursion_limit();
    assert_eq!(S::deserialize(&mut de).unwrap().keep, 5);
}

#[test]
#[cfg(feature = "num-bigint")]
fn big_integers() {
    // fits in i128 but not i64
    let n: i128 = from_str("170141183460469231731687303715884105727").unwrap();
    assert_eq!(n, i128::MAX);

    // largest u128
    let n: u128 = from_str("340282366920938463463374607431768211455").unwrap();
    assert_eq!(n, u128::MAX);

    // exceeds i64 -> error when the target is i64
    assert!(from_str::<i64>("99999999999999999999999999999999").is_err());

    // bigger than u128 -> falls back to f64 (lossy), still deserializes as a float
    let huge = format!("1{}", "0".repeat(40)); // 1e40
    let f: f64 = from_str(&huge).unwrap();
    assert!((f - 1e40).abs() / 1e40 < 1e-10);
}

#[test]
#[cfg(feature = "num-bigint")]
fn integers_above_i64_max() {
    #[derive(Deserialize, PartialEq, Debug)]
    #[serde(untagged)]
    enum Untagged {
        Int(u64),
        Text(String),
    }

    assert_eq!(from_str::<u64>("9223372036854775808").unwrap(), 1 << 63);
    assert_eq!(from_str::<u64>("18446744073709551615").unwrap(), u64::MAX);
    assert_eq!(
        from_str::<Vec<u64>>("[18446744073709551615, 1]").unwrap(),
        [u64::MAX, 1]
    );
    assert_eq!(from_str::<u128>("18446744073709551615").unwrap(), u128::from(u64::MAX));
    assert_eq!(from_str::<i128>("18446744073709551615").unwrap(), i128::from(u64::MAX));
    assert!(from_str::<u64>("18446744073709551616").is_err());
    assert!(from_str::<i64>("9223372036854775808").is_err());

    assert_eq!(
        from_str::<Untagged>("18446744073709551615").unwrap(),
        Untagged::Int(u64::MAX)
    );
    assert_eq!(
        from_str::<serde_json::Value>("18446744073709551615").unwrap(),
        serde_json::from_str::<serde_json::Value>("18446744073709551615").unwrap()
    );
}

#[test]
#[cfg(feature = "num-bigint")]
fn big_integers_into_floats() {
    // num-bigint converts with `powi`, which Miri deliberately makes inexact
    let ulps = if cfg!(miri) { 16 } else { 0 };
    for json in [
        "9223372036854775807",
        "9223372036854775808",
        "18446744073709551615",
        "18446744073709551616",
        "-9223372036854775809",
        "340282366920938463463374607431768211455",
        "340282366920938463463374607431768211456",
        "-340282366920938463463374607431768211456",
    ] {
        let expected: f64 = json.parse().unwrap();
        let float = from_str::<f64>(json).unwrap();
        assert!(float.to_bits().abs_diff(expected.to_bits()) <= ulps, "{json}: {float}");
        assert_eq!(serde_json::from_str::<f64>(json).unwrap().to_bits(), expected.to_bits());
        let expected_f32: f32 = json.parse().unwrap();
        if expected_f32.is_finite() {
            let float = from_str::<f32>(json).unwrap();
            assert!(
                u64::from(float.to_bits().abs_diff(expected_f32.to_bits())) <= ulps,
                "{json}: {float}"
            );
        } else {
            // 2^128 and what rounds to it are too large for an `f32`
            assert_out_of_range(from_str::<f32>(json), json);
            assert!(serde_json::from_str::<f32>(json).is_err(), "{json}");
        }
        let float = from_str::<Option<f64>>(json).unwrap().unwrap();
        assert!(float.to_bits().abs_diff(expected.to_bits()) <= ulps, "{json}: {float}");
    }
}

#[test]
fn option_and_newtype_map_keys() {
    #[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord, Debug)]
    struct Id(u32);
    #[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord, Debug)]
    struct Name(String);

    let json = r#"{"1": true, "20": false}"#;
    let ids: BTreeMap<Id, bool> = from_str(json).unwrap();
    assert_eq!(ids, BTreeMap::from([(Id(1), true), (Id(20), false)]));
    assert_eq!(ids, serde_json::from_str(json).unwrap());

    let json = r#"{"a": 1, "b\n": 2}"#;
    let names: BTreeMap<Name, u8> = from_str(json).unwrap();
    assert_eq!(names, BTreeMap::from([(Name("a".into()), 1), (Name("b\n".into()), 2)]));
    assert_eq!(names, serde_json::from_str(json).unwrap());

    let json = r#"{"a": 1, "null": 2}"#;
    let optional: BTreeMap<Option<String>, u8> = from_str(json).unwrap();
    assert_eq!(
        optional,
        BTreeMap::from([(Some("a".into()), 1), (Some("null".into()), 2)])
    );
    assert_eq!(optional, serde_json::from_str(json).unwrap());

    let optional: BTreeMap<Option<Id>, u8> = from_str(r#"{"7": 1}"#).unwrap();
    assert_eq!(optional, BTreeMap::from([(Some(Id(7)), 1)]));

    for json in [r#"{"x": true}"#, r#"{"01": true}"#, r#"{"-1": true}"#] {
        assert!(serde_json::from_str::<BTreeMap<Id, bool>>(json).is_err(), "{json}");
        assert!(from_str::<BTreeMap<Id, bool>>(json).is_err(), "{json}");
    }
}

#[test]
fn big_floats() {
    let big: f64 = from_str("1e308").unwrap();
    assert!(big > 1e307 && big.is_finite());

    let small: f64 = from_str("1e-308").unwrap();
    assert!(small > 0.0 && small < 1e-307);

    // a long fractional literal round-trips to the nearest f64
    let pi: f64 = from_str("3.141592653589793238462643383279").unwrap();
    assert!((pi - std::f64::consts::PI).abs() < 1e-15);
}

#[test]
fn nan_and_infinity_rejected_by_default() {
    // not valid JSON unless explicitly allowed (matches serde_json)
    assert!(from_str::<f64>("NaN").is_err());
    assert!(from_str::<f64>("Infinity").is_err());
    assert!(from_str::<f64>("-Infinity").is_err());
}

#[test]
fn nan_and_infinity_allowed_when_enabled() {
    assert!(de_f64_inf_nan("NaN").is_nan());

    let inf = de_f64_inf_nan("Infinity");
    assert!(inf.is_infinite() && inf.is_sign_positive());

    let ninf = de_f64_inf_nan("-Infinity");
    assert!(ninf.is_infinite() && ninf.is_sign_negative());
}

#[test]
fn non_finite_into_value_becomes_string() {
    use serde_json::Value;
    // `serde_json::Value` can't hold non-finite floats; preserved as strings, not dropped to `Null`
    assert_eq!(de_value_inf_nan("Infinity"), Value::String("Infinity".into()));
    assert_eq!(de_value_inf_nan("-Infinity"), Value::String("-Infinity".into()));
    assert_eq!(de_value_inf_nan("NaN"), Value::String("NaN".into()));
    // ordinary floats remain numbers
    assert_eq!(de_value_inf_nan("2.5"), Value::from(2.5));
}

#[test]
fn non_finite_into_f64_keeps_real_value() {
    // typed f64 keeps the real non-finite value
    #[derive(Deserialize)]
    struct S {
        x: f64,
        y: f64,
    }
    let mut de = JiterDeserializer::new(br#"{"x": Infinity, "y": NaN}"#).with_allow_inf_nan();
    let s = S::deserialize(&mut de).unwrap();
    de.finish().unwrap();
    assert!(s.x.is_infinite() && s.x.is_sign_positive());
    assert!(s.y.is_nan());
}

/// Assert that `result` is the error for a number too large for its target, at the start of `json`.
fn assert_out_of_range<T: std::fmt::Debug>(result: Result<T, Error>, json: &str) {
    match result {
        Err(Error::Syntax(e)) => {
            assert_eq!(e.error_type, jiter::JsonErrorType::NumberOutOfRange, "{json}");
            // without `num-bigint` an integer outside the `i64` range is refused where its digits
            // start, after any sign, before it could become a float
            let integer = !json.contains(['.', 'e']);
            if cfg!(feature = "num-bigint") || !integer {
                assert_eq!(e.index, 0, "{json}");
            }
        }
        other => panic!("{json}: expected NumberOutOfRange, got {other:?}"),
    }
}

/// As [`from_str`], with the `NaN`, `Infinity` and `-Infinity` tokens allowed.
fn from_str_inf_nan<'de, T: Deserialize<'de>>(json: &'de str) -> Result<T, Error> {
    let mut de = JiterDeserializer::new(json.as_bytes()).with_allow_inf_nan();
    let value = T::deserialize(&mut de)?;
    de.finish()?;
    Ok(value)
}

#[derive(Deserialize, PartialEq, Debug)]
#[serde(untagged)]
enum NumberOrText {
    Number(f64),
    Text(String),
}

#[test]
fn number_too_large_for_f64() {
    let digits = "9".repeat(400);
    let negative_digits = format!("-{digits}");
    for json in [
        "1e400",
        "-1e400",
        "1.5e309",
        "1e999999999",
        digits.as_str(),
        negative_digits.as_str(),
    ] {
        // serde_json rejects each of these for a float
        assert!(serde_json::from_str::<f64>(json).is_err(), "{json}");
        assert!(serde_json::from_str::<f32>(json).is_err(), "{json}");

        // allowing the tokens does not allow a number that is too large
        assert_out_of_range(from_str::<f64>(json), json);
        assert_out_of_range(from_str_inf_nan::<f64>(json), json);
        assert_out_of_range(from_str::<f32>(json), json);
        assert_out_of_range(from_str_inf_nan::<f32>(json), json);
        assert_out_of_range(from_str::<Option<f64>>(json), json);
        // a number is never seen as a string, or as `null`
        assert_out_of_range(from_str::<serde_json::Value>(json), json);
        assert_out_of_range(from_str_inf_nan::<serde_json::Value>(json), json);
        assert_out_of_range(from_str::<NumberOrText>(json), json);
        assert_out_of_range(from_str_inf_nan::<NumberOrText>(json), json);
    }

    // the error is where the number starts
    match from_str::<Vec<f64>>("[1, 1e400]") {
        Err(Error::Syntax(e)) => assert_eq!((e.error_type, e.index), (jiter::JsonErrorType::NumberOutOfRange, 4)),
        other => panic!("{other:?}"),
    }
    match from_str::<BTreeMap<String, serde_json::Value>>(r#"{"a": -1e400}"#) {
        Err(Error::Syntax(e)) => assert_eq!((e.error_type, e.index), (jiter::JsonErrorType::NumberOutOfRange, 6)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn largest_and_smallest_f64() {
    for json in [
        "1.7976931348623157e308",
        "-1.7976931348623157e308",
        "1e308",
        "1e-400",
        "-1e-400",
        "5e-324",
    ] {
        let expected = serde_json::from_str::<f64>(json).unwrap();
        assert_eq!(from_str::<f64>(json).unwrap().to_bits(), expected.to_bits(), "{json}");
        assert_eq!(
            from_str::<NumberOrText>(json).unwrap(),
            NumberOrText::Number(expected),
            "{json}"
        );
    }
}

#[test]
fn negative_zero_into_floats() {
    #[derive(Deserialize)]
    struct Point {
        x: f64,
        y: f32,
    }
    for json in ["-0", "0", "-0.0", "-0e0"] {
        let expected = serde_json::from_str::<f64>(json).unwrap();
        assert_eq!(from_str::<f64>(json).unwrap().to_bits(), expected.to_bits(), "{json}");
        let expected = serde_json::from_str::<f32>(json).unwrap();
        assert_eq!(from_str::<f32>(json).unwrap().to_bits(), expected.to_bits(), "{json}");
        let expected = serde_json::from_str::<Option<f64>>(json).unwrap().unwrap();
        assert_eq!(
            from_str::<Option<f64>>(json).unwrap().unwrap().to_bits(),
            expected.to_bits(),
            "{json}"
        );
    }
    let floats: Vec<f64> = from_str("[-0, 0]").unwrap();
    assert!(floats[0].is_sign_negative() && floats[1].is_sign_positive());
    // an integer target still takes `-0` as 0
    assert_eq!(from_str::<i64>("-0").unwrap(), 0);

    assert!(from_str::<f64>(" -0").unwrap().is_sign_negative());
    assert!(from_str::<f64>("\n\t-0 ").unwrap().is_sign_negative());
    assert!(from_str::<Vec<f64>>("[ -0 ]").unwrap()[0].is_sign_negative());

    let point: Point = from_str(r#"{"x": -0, "y": -0}"#).unwrap();
    assert!(point.x.is_sign_negative() && point.y.is_sign_negative());

    // `deserialize_any` still gives the integer 0, as `JsonValue::parse` does, where serde_json keeps -0
    let value: serde_json::Value = from_str("-0").unwrap();
    assert_eq!(value.as_u64(), Some(0));
    assert!(value.as_f64().unwrap().is_sign_positive());
    let value: serde_json::Value = serde_json::from_str("-0").unwrap();
    assert!(value.as_f64().unwrap().is_sign_negative());
}

#[test]
fn number_too_large_for_f32() {
    for json in ["1e39", "-1e39", "3.5e38", "3.4028235677973367e38"] {
        assert!(serde_json::from_str::<f32>(json).is_err(), "{json}");
        assert_out_of_range(from_str::<f32>(json), json);
        assert_out_of_range(from_str_inf_nan::<f32>(json), json);
        assert_out_of_range(from_str::<Option<f32>>(json), json);
        // each is a finite `f64`
        let expected = serde_json::from_str::<f64>(json).unwrap();
        assert_eq!(from_str::<f64>(json).unwrap().to_bits(), expected.to_bits(), "{json}");
    }
}

#[test]
fn f32_just_below_the_overflow_midpoint() {
    // as an `f64` each rounds to the midpoint of `f32::MAX` and infinity, which narrows to
    // infinity, but the nearest `f32` to the number itself is `f32::MAX`
    for json in [
        "3.40282356779733650e38",
        "340282356779733650000000000000000000000.0",
        "3.4028235677973366e38",
    ] {
        let expected = serde_json::from_str::<f32>(json).unwrap();
        assert_eq!(expected, f32::MAX, "{json}");
        assert_eq!(from_str::<f32>(json).unwrap().to_bits(), expected.to_bits(), "{json}");
    }
    assert_eq!(from_str::<f32>("3.4028234e38").unwrap(), f32::MAX);
    assert_eq!(from_str::<f32>("-3.4028234e38").unwrap(), f32::MIN);
}

#[test]
fn f32_too_large_inside_buffered_formats() {
    // serde holds the number as an `f64` and narrows it itself, the deserializer never sees `f32`
    #[derive(Deserialize, Debug)]
    #[serde(untagged)]
    enum Narrow {
        Float(f32),
    }
    let Narrow::Float(float) = from_str::<Narrow>("1e39").unwrap();
    assert!(float.is_infinite());
    // a number too large for the `f64` it is held as is still an error
    assert_out_of_range(from_str::<Narrow>("1e400"), "1e400");
}

#[test]
fn tokens_are_not_affected_by_overflow_handling() {
    // off by default, and then a syntax error, not a range error
    for json in ["Infinity", "-Infinity", "NaN"] {
        match from_str::<f64>(json) {
            Err(Error::Syntax(e)) => assert_ne!(e.error_type, jiter::JsonErrorType::NumberOutOfRange, "{json}"),
            other => panic!("{json}: {other:?}"),
        }
    }
    assert_eq!(from_str_inf_nan::<f64>("Infinity").unwrap(), f64::INFINITY);
    assert_eq!(from_str_inf_nan::<f64>("-Infinity").unwrap(), f64::NEG_INFINITY);
    assert!(from_str_inf_nan::<f64>("NaN").unwrap().is_nan());
    assert_eq!(from_str_inf_nan::<f32>("-Infinity").unwrap(), f32::NEG_INFINITY);
    assert!(from_str_inf_nan::<f32>("NaN").unwrap().is_nan());
    assert_eq!(
        from_str_inf_nan::<Vec<NumberOrText>>("[Infinity, -Infinity, NaN, 1.5]").unwrap(),
        vec![
            NumberOrText::Text("Infinity".into()),
            NumberOrText::Text("-Infinity".into()),
            NumberOrText::Text("NaN".into()),
            NumberOrText::Number(1.5),
        ]
    );
}

#[test]
fn too_large_number_in_a_skipped_field() {
    // a value that is skipped is not decoded, as in serde_json
    #[derive(Deserialize, PartialEq, Debug)]
    struct Doc {
        kept: u8,
    }
    let json = r#"{"dropped": 1e400, "kept": 1}"#;
    assert_eq!(from_str::<Doc>(json).unwrap(), Doc { kept: 1 });
    assert_eq!(serde_json::from_str::<Doc>(json).unwrap(), Doc { kept: 1 });
}

#[test]
fn matches_serde_json() {
    #[derive(Deserialize, PartialEq, Debug)]
    struct Doc {
        id: u64,
        title: String,
        tags: Vec<String>,
        active: bool,
        score: f64,
        meta: Option<BTreeMap<String, String>>,
    }
    let data = r#"
        {
            "id": 12345,
            "title": "A \"quoted\" title",
            "tags": ["a", "b", "c"],
            "active": true,
            "score": 9.5,
            "meta": {"k": "v"}
        }"#;
    let from_jiter: Doc = from_str(data).unwrap();
    let from_serde: Doc = serde_json::from_str(data).unwrap();
    assert_eq!(from_jiter, from_serde);
}

// --- differential property tests against serde_json ---------------------------------------------
//
// We generate an arbitrary `serde_json::Value`, serialize it, then parse it back with both
// `jiter::serde` and `serde_json`, asserting the two agree. Generation is constrained to the part
// of the search space both parsers handle identically, sidestepping jiter's documented divergences:
//   * integers are bounded to `i64`, so we never hit the `i128`/`u128`/`f64` widening that differs
//     from serde_json's arbitrary-precision representation (covered by `big_integers`);
//   * floats are always finite, so we never produce `NaN`/`Infinity` (covered by the `non_finite_*`
//     and `nan_and_infinity_*` tests).

use proptest::prelude::*;
use serde_json::Value;

/// Strategy for a finite `f64` (excludes `NaN`/`±Infinity`, which `Number::from_f64` rejects).
fn finite_f64() -> impl Strategy<Value = f64> {
    prop::num::f64::NORMAL | prop::num::f64::SUBNORMAL | prop::num::f64::ZERO
}

/// Strategy for an integer both parsers decode identically.
///
/// With `num-bigint` the full `i64` range works. Without it, jiter's decoder rejects integers of 19+
/// digits even when they fit in `i64` (it accumulates in 18-digit chunks, then needs the bigint
/// path), so we keep generation within ±10^18 to stay inside the shared search space.
#[cfg(feature = "num-bigint")]
fn json_int() -> impl Strategy<Value = i64> {
    any::<i64>()
}
#[cfg(not(feature = "num-bigint"))]
fn json_int() -> impl Strategy<Value = i64> {
    -999_999_999_999_999_999_i64..=999_999_999_999_999_999_i64
}

/// Strategy for arbitrary JSON values both parsers agree on (see module note above).
fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        json_int().prop_map(|i| Value::Number(i.into())),
        finite_f64().prop_map(|f| Value::Number(serde_json::Number::from_f64(f).unwrap())),
        any::<String>().prop_map(Value::String),
    ];
    leaf.prop_recursive(5, 64, 10, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..10).prop_map(Value::Array),
            prop::collection::hash_map(any::<String>(), inner, 0..10)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

/// Compare two numbers by value rather than representation: with serde_json's `arbitrary_precision`
/// a `Number` stores its source text, so `9.5` parsed by serde_json and the same `f64` round-tripped
/// by jiter would compare unequal under `==` despite being the same number.
fn number_eq(a: &serde_json::Number, b: &serde_json::Number) -> bool {
    if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
        return x == y;
    }
    if let (Some(x), Some(y)) = (a.as_u64(), b.as_u64()) {
        return x == y;
    }
    matches!((a.as_f64(), b.as_f64()), (Some(x), Some(y)) if x == y)
}

/// Structural equality with by-value number comparison (see [`number_eq`]).
fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => number_eq(x, y),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| json_eq(a, b)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => false,
    }
}

proptest! {
    #![proptest_config(if cfg!(miri) { ProptestConfig::with_cases(2) } else { ProptestConfig::default() })]

    #[test]
    fn proptest_matches_serde_json(value in json_value()) {
        let json = serde_json::to_string(&value).unwrap();
        let jiter: Value = from_str(&json).unwrap();
        let serde: Value = serde_json::from_str(&json).unwrap();
        prop_assert!(
            json_eq(&jiter, &serde),
            "mismatch for {json}\n  jiter: {jiter:?}\n  serde: {serde:?}"
        );
    }
}

/// A number in a map key is read by the JSON grammar, as serde_json reads it, so two keys that
/// are different strings only become the same key when they are the same JSON number.
#[test]
fn numeric_map_keys_follow_the_json_grammar() {
    macro_rules! check {
        ($ty:ty, $key:expr) => {{
            let json = format!(r#"{{"{}": true}}"#, $key);
            let jiter: Option<Vec<($ty, bool)>> = from_str(&json)
                .ok()
                .map(|m: BTreeMap<Key<$ty>, bool>| m.into_iter().map(|(k, v)| (k.0, v)).collect());
            let serde: Option<Vec<($ty, bool)>> = serde_json::from_str(&json)
                .ok()
                .map(|m: BTreeMap<Key<$ty>, bool>| m.into_iter().map(|(k, v)| (k.0, v)).collect());
            assert_eq!(jiter, serde, "{} as {}", json, stringify!($ty));
            jiter.is_some()
        }};
    }
    let valid = "0|1|-1|7|42|255|256|-128|-129|65536|18446744073709551615|18446744073709551616";
    let not_integers = "1.0|1e0|0.5|-0.5|1.5e3|1E-2";
    let not_json = "01|001|+1|+0|-01|00||-|+| 1|1 |1_0|0x1|.5|5.|+1.5|01.5|1e|1e+|1.5f";
    let not_finite = "NaN|nan|inf|-inf|infinity|Infinity|-Infinity|1e999|-1e999|2e999|1e39|-1e39|1e-999";
    let bounds = [
        i128::from(i16::MIN) - 1,
        i128::from(i16::MIN),
        i128::from(u16::MAX),
        i128::from(u16::MAX) + 1,
        i128::from(i32::MIN) - 1,
        i128::from(i32::MIN),
        i128::from(u32::MAX),
        i128::from(u32::MAX) + 1,
        i128::from(i64::MIN) - 1,
        i128::from(i64::MIN),
        i128::from(i64::MAX),
        i128::from(i64::MAX) + 1,
        i128::MIN,
        i128::MAX,
    ]
    .map(|bound| bound.to_string())
    .join("|");
    let wide = format!(
        "{}|{}0|-{}0|{}|1{}",
        u128::MAX,
        u128::MAX,
        i128::MAX,
        "9".repeat(400),
        "0".repeat(5000)
    );
    let keys = [valid, &bounds, &wide, not_integers, not_json, not_finite].join("|");
    let mut accepted = 0;
    for key in keys.split('|') {
        accepted += usize::from(check!(u8, key));
        accepted += usize::from(check!(i8, key));
        accepted += usize::from(check!(u16, key));
        accepted += usize::from(check!(i16, key));
        accepted += usize::from(check!(u32, key));
        accepted += usize::from(check!(i32, key));
        accepted += usize::from(check!(u64, key));
        accepted += usize::from(check!(i64, key));
        accepted += usize::from(check!(u128, key));
        accepted += usize::from(check!(i128, key));
        accepted += usize::from(check!(f64, key));
        accepted += usize::from(check!(f32, key));
    }
    assert!(accepted > 200, "{accepted}");

    // an escape is decoded first, the key is the same string either way; serde_json refuses it
    assert_eq!(
        from_str::<BTreeMap<u8, bool>>(r#"{"\u0031": true}"#).unwrap(),
        BTreeMap::from([(1, true)])
    );
    // serde_json takes `-0` as an `i128` key but not as any narrower integer; here it is never one
    assert!(from_str::<BTreeMap<i64, bool>>(r#"{"-0": true}"#).is_err());
    assert!(from_str::<BTreeMap<i128, bool>>(r#"{"-0": true}"#).is_err());
    assert!(from_str::<BTreeMap<Key<f64>, bool>>(r#"{"-0": true}"#).is_ok());

    // `with_allow_inf_nan` is for number tokens, a key that is not finite stays refused with it
    for key in not_finite.split('|') {
        let json = format!(r#"{{"{key}": true}}"#);
        let mut de = JiterDeserializer::new(json.as_bytes()).with_allow_inf_nan();
        let f64_keys = BTreeMap::<Key<f64>, bool>::deserialize(&mut de);
        let mut de = JiterDeserializer::new(json.as_bytes()).with_allow_inf_nan();
        let f32_keys = BTreeMap::<Key<f32>, bool>::deserialize(&mut de);
        if key == "1e-999" {
            assert_eq!(f64_keys.unwrap().into_keys().next().unwrap().0, 0.0);
            assert_eq!(f32_keys.unwrap().into_keys().next().unwrap().0, 0.0);
        } else if key.ends_with("e39") {
            assert!(f64_keys.is_ok(), "{json}");
            assert!(f32_keys.is_err(), "{json}");
        } else {
            assert!(f64_keys.is_err(), "{json}");
            assert!(f32_keys.is_err(), "{json}");
        }
    }

    let e = from_str::<BTreeMap<u32, String>>(r#"{"1": "user", "01": "admin"}"#).unwrap_err();
    assert_eq!(e.to_string(), r#"invalid type: string "01", expected u32 at index 19"#);
}

#[derive(PartialEq, Debug)]
struct Key<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Key<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Key)
    }
}

impl<T: PartialOrd> Eq for Key<T> {}

impl<T: PartialOrd> PartialOrd for Key<T> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<T: PartialOrd> Ord for Key<T> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.partial_cmp(&other.0).unwrap()
    }
}

mod serialize {
    use std::collections::{BTreeMap, HashMap};
    use std::fmt::Debug;

    use serde::ser::{Error as _, SerializeMap};
    use serde::{Serialize, Serializer};

    use jiter::JsonWriter;
    use jiter::serde::{Error, to_string, to_string_pretty, to_vec, to_vec_pretty, write_to_vec, write_to_vec_pretty};

    /// jiter's output is meant to match serde_json's byte for byte.
    #[track_caller]
    fn check<T: Serialize + Debug>(value: &T) -> String {
        let expected = serde_json::to_string(value).unwrap();
        assert_eq!(to_string(value).unwrap(), expected, "{value:?}");
        assert_eq!(to_vec(value).unwrap(), expected.as_bytes(), "{value:?}");
        let mut buf = b"prefix".to_vec();
        write_to_vec(&mut buf, value).unwrap();
        assert_eq!(buf, format!("prefix{expected}").as_bytes(), "{value:?}");
        check_pretty(value);
        expected
    }

    /// As for the compact output, with every width of indentation.
    #[track_caller]
    fn check_pretty<T: Serialize + Debug>(value: &T) {
        let expected = serde_json::to_string_pretty(value).unwrap();
        assert_eq!(to_string_pretty(value).unwrap(), expected, "{value:?}");
        assert_eq!(to_vec_pretty(value).unwrap(), expected.as_bytes(), "{value:?}");
        let mut buf = b"prefix".to_vec();
        write_to_vec_pretty(&mut buf, value).unwrap();
        assert_eq!(buf, format!("prefix{expected}").as_bytes(), "{value:?}");

        for width in [0, 1, 3, 4, 8, 33] {
            let indent = " ".repeat(width);
            let mut expected = Vec::new();
            let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
            value
                .serialize(&mut serde_json::Serializer::with_formatter(&mut expected, formatter))
                .unwrap();
            let mut json = Vec::new();
            let mut writer = JsonWriter::pretty(&mut json, width);
            value.serialize(&mut writer).unwrap();
            writer.finish();
            assert_eq!(
                String::from_utf8(json).unwrap(),
                String::from_utf8(expected).unwrap(),
                "indent {width}: {value:?}"
            );
        }
    }

    #[test]
    fn wide_integer_keys() {
        for key in [0, 7, -1, i128::from(i64::MIN) - 1, i128::MAX, i128::MIN] {
            check(&BTreeMap::from([(key, key)]));
        }
        for key in [0, 9, u128::from(u64::MAX) + 1, u128::MAX] {
            check(&BTreeMap::from([(key, key)]));
        }
    }

    #[test]
    fn allocation_failure() {
        let mut json = b"prefix".to_vec();
        let mut writer = JsonWriter::pretty(&mut json, usize::MAX);
        let error = [[1]].serialize(&mut writer).unwrap_err();
        assert!(matches!(error, Error::Allocation(_)), "{error:?}");
        assert_eq!(
            error.to_string(),
            "cannot allocate the memory for the JSON: memory allocation failed because the computed capacity exceeded the collection's maximum"
        );
        assert_eq!(error.index(), None);
        assert_eq!(error.description(b""), error.to_string());
        assert!(std::error::Error::source(&error).is_some());
    }

    /// Both have to fail, with the same message.
    #[track_caller]
    fn check_error<T: Serialize>(value: &T) -> String {
        let expected = serde_json::to_string(value).unwrap_err().to_string();
        let error = to_vec(value).unwrap_err();
        assert_eq!(error.to_string(), expected);
        let mut buf = b"prefix".to_vec();
        write_to_vec(&mut buf, value).unwrap_err();
        assert_eq!(buf, b"prefix");
        assert_eq!(to_vec_pretty(value).unwrap_err().to_string(), expected);
        write_to_vec_pretty(&mut buf, value).unwrap_err();
        assert_eq!(buf, b"prefix");
        expected
    }

    #[derive(Debug, Serialize)]
    struct Unit;

    #[derive(Debug, Serialize)]
    struct Newtype(u32);

    #[derive(Debug, Serialize)]
    struct Pair(i8, &'static str);

    #[derive(Debug, Serialize)]
    struct Empty {}

    #[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy)]
    enum Colour {
        Red,
        #[serde(rename = "dark \"blue\"")]
        Blue,
    }

    #[derive(Debug, Serialize)]
    enum Shape {
        Empty,
        Circle(f64),
        Line(i16, i16),
        NoFields(),
        Rect { width: u16, height: u16 },
        NoNames {},
        Nested(Box<Shape>),
        Many(Vec<Shape>),
    }

    #[derive(Debug, Serialize)]
    #[serde(tag = "type")]
    enum Internally {
        A { x: u8 },
        B,
    }

    #[derive(Debug, Serialize)]
    #[serde(tag = "t", content = "c")]
    enum Adjacently {
        A(u8, u8),
        B { x: Option<bool> },
    }

    #[derive(Debug, Serialize)]
    #[serde(untagged)]
    enum Untagged {
        Int(i64),
        Text(String),
        List(Vec<Untagged>),
    }

    #[derive(Debug, Serialize)]
    struct Inner {
        b: u8,
        c: Option<&'static str>,
    }

    #[derive(Debug, Serialize)]
    struct Record<'a> {
        id: u64,
        name: &'a str,
        #[serde(rename = "a \"quoted\" name\n")]
        renamed: char,
        #[serde(skip_serializing_if = "Option::is_none")]
        skipped: Option<u8>,
        #[serde(skip)]
        #[allow(dead_code)]
        never: u8,
        #[serde(flatten)]
        inner: Inner,
        unit: (),
        tuple: (u8, f32, bool),
        shapes: Vec<Shape>,
        map: BTreeMap<String, Vec<u8>>,
    }

    #[test]
    fn primitives() {
        assert_eq!(check(&true), "true");
        assert_eq!(check(&()), "null");
        assert_eq!(check(&Unit), "null");
        assert_eq!(check(&None::<u8>), "null");
        assert_eq!(check(&Some(Some(1u8))), "1");
        assert_eq!(check(&Newtype(7)), "7");
        assert_eq!(check(&Pair(-1, "x")), r#"[-1,"x"]"#);
        assert_eq!(check(&Empty {}), "{}");
        assert_eq!(check(&'"'), r#""\"""#);
        assert_eq!(check(&'€'), r#""€""#);
        assert_eq!(check(&"a\tb"), r#""a\tb""#);
        assert_eq!(check(&String::new()), r#""""#);
        check(&(i8::MIN, i16::MIN, i32::MIN, i64::MIN, i128::MIN));
        check(&(i8::MAX, i16::MAX, i32::MAX, i64::MAX, i128::MAX));
        check(&(u8::MAX, u16::MAX, u32::MAX, u64::MAX, u128::MAX));
        assert_eq!(
            check(&(1.5f32, 0.1f32, 0.1f64, 2.0f32, -0.0f64)),
            "[1.5,0.1,0.1,2.0,-0.0]"
        );
        assert_eq!(check(&[f64::NAN, f64::INFINITY, f64::NEG_INFINITY]), "[null,null,null]");
        assert_eq!(check(&[f32::NAN, f32::INFINITY]), "[null,null]");
    }

    #[test]
    fn sequences() {
        assert_eq!(check(&Vec::<u8>::new()), "[]");
        assert_eq!(check(&[[0u8; 0]; 2]), "[[],[]]");
        assert_eq!(check(&vec![vec![1], vec![], vec![2, 3]]), "[[1],[],[2,3]]");
        assert_eq!(check(&[(); 3]), "[null,null,null]");
        assert_eq!(check(&(1,)), "[1]");
        assert_eq!(check(&[Some("a"), None]), r#"["a",null]"#);
        assert_eq!(check(&[BTreeMap::<String, u8>::new()]), "[{}]");
    }

    #[test]
    fn enums() {
        assert_eq!(check(&Colour::Blue), r#""dark \"blue\"""#);
        assert_eq!(check(&Shape::Empty), r#""Empty""#);
        assert_eq!(check(&Shape::Circle(1.5)), r#"{"Circle":1.5}"#);
        assert_eq!(check(&Shape::Line(-1, 2)), r#"{"Line":[-1,2]}"#);
        assert_eq!(check(&Shape::NoFields()), r#"{"NoFields":[]}"#);
        assert_eq!(
            check(&Shape::Rect { width: 1, height: 2 }),
            r#"{"Rect":{"width":1,"height":2}}"#
        );
        assert_eq!(check(&Shape::NoNames {}), r#"{"NoNames":{}}"#);
        check(&Shape::Nested(Box::new(Shape::Many(vec![
            Shape::Empty,
            Shape::Line(0, 0),
            Shape::Many(vec![]),
            Shape::NoNames {},
        ]))));
        assert_eq!(
            check(&[Internally::A { x: 1 }, Internally::B]),
            r#"[{"type":"A","x":1},{"type":"B"}]"#
        );
        check(&[Adjacently::A(1, 2), Adjacently::B { x: None }]);
        check(&Untagged::List(vec![
            Untagged::Int(-5),
            Untagged::Text("x".to_owned()),
            Untagged::List(vec![]),
        ]));
    }

    #[test]
    fn structs() {
        let record = Record {
            id: 12_345_678_901_234_567_890,
            name: "a name which is longer than sixteen bytes, with \"quotes\"",
            renamed: 'x',
            skipped: None,
            never: 1,
            inner: Inner { b: 2, c: Some("c") },
            unit: (),
            tuple: (3, 0.25, false),
            shapes: vec![Shape::Empty, Shape::Circle(2.0)],
            map: BTreeMap::from([("k".to_owned(), vec![1, 2]), (String::new(), vec![])]),
        };
        let json = check(&record);
        assert!(json.starts_with(r#"{"id":12345678901234567890,"name":"#), "{json}");
        check(&vec![record]);
    }

    #[test]
    fn map_keys() {
        assert_eq!(check(&BTreeMap::from([("a", 1), ("b\n", 2)])), r#"{"a":1,"b\n":2}"#);
        assert_eq!(check(&BTreeMap::from([(-1i8, 1), (2, 2)])), r#"{"-1":1,"2":2}"#);
        check(&BTreeMap::from([(i64::MIN, 1), (i64::MAX, 2)]));
        check(&BTreeMap::from([
            (u64::MAX, 1),
            (0, 2),
            (99_999_999, 3),
            (100_000_000, 4),
        ]));
        check(&BTreeMap::from([(i128::MIN, 1), (i128::MAX, 2)]));
        check(&BTreeMap::from([(u128::MAX, 1)]));
        check(&BTreeMap::from([(u16::MAX, 1u8)]));
        check(&BTreeMap::from([(i16::MIN, 1u8)]));
        check(&BTreeMap::from([(u8::MAX, 1u8)]));
        check(&BTreeMap::from([(i32::MIN, 1u8)]));
        check(&BTreeMap::from([(u32::MAX, 1u8)]));
        assert_eq!(
            check(&BTreeMap::from([(true, 1), (false, 2)])),
            r#"{"false":2,"true":1}"#
        );
        assert_eq!(check(&BTreeMap::from([('"', 1)])), r#"{"\"":1}"#);
        assert_eq!(check(&BTreeMap::from([(Colour::Red, 1)])), r#"{"Red":1}"#);
        assert_eq!(check(&HashMap::from([(Newtype(3), 1)])), r#"{"3":1}"#);
        assert_eq!(check(&HashMap::from([(Some("k"), 1)])), r#"{"k":1}"#);
        assert_eq!(check(&HashMap::from([(Float(1.5), 1)])), r#"{"1.5":1}"#);
        assert_eq!(check(&HashMap::from([(Float(2.0), 1)])), r#"{"2.0":1}"#);
        assert_eq!(check(&HashMap::from([(Float32(0.1), 1)])), r#"{"0.1":1}"#);
    }

    impl PartialEq for Newtype {
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    impl Eq for Newtype {}
    impl std::hash::Hash for Newtype {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.hash(state);
        }
    }

    /// A float as a map key, which needs `Eq` and `Hash`.
    #[derive(Debug)]
    struct Float(f64);

    impl Serialize for Float {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_f64(self.0)
        }
    }
    impl PartialEq for Float {
        fn eq(&self, other: &Self) -> bool {
            self.0.to_bits() == other.0.to_bits()
        }
    }
    impl Eq for Float {}
    impl std::hash::Hash for Float {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.to_bits().hash(state);
        }
    }

    #[derive(Debug)]
    struct Float32(f32);

    impl Serialize for Float32 {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_f32(self.0)
        }
    }
    impl PartialEq for Float32 {
        fn eq(&self, other: &Self) -> bool {
            self.0.to_bits() == other.0.to_bits()
        }
    }
    impl Eq for Float32 {}
    impl std::hash::Hash for Float32 {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.to_bits().hash(state);
        }
    }

    /// A map with one entry, whose key is whatever `K` serializes as.
    struct OneKey<K>(K);

    impl<K: Serialize> Serialize for OneKey<K> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_entry(&self.0, &1)?;
            map.end()
        }
    }

    #[test]
    fn invalid_map_keys() {
        assert_eq!(check_error(&OneKey(vec![1])), "key must be a string");
        check_error(&OneKey(None::<u8>));
        check_error(&OneKey(()));
        check_error(&OneKey(Unit));
        check_error(&OneKey((1, 2)));
        check_error(&OneKey(Pair(1, "x")));
        check_error(&OneKey(Shape::Circle(1.0)));
        check_error(&OneKey(Shape::Line(1, 2)));
        check_error(&OneKey(Shape::Rect { width: 1, height: 2 }));
        check_error(&OneKey(Inner { b: 1, c: None }));
        check_error(&OneKey(BTreeMap::from([(1, 2)])));
        check_error(&OneKey(Bytes(b"ab")));
        assert_eq!(
            check_error(&OneKey(f64::NAN)),
            "float key must be finite (got NaN or +/-inf)"
        );
        check_error(&OneKey(f32::INFINITY));
        // an error part of the way through leaves nothing behind
        check_error(&vec![OneKey(Some(1)), OneKey(None)]);
    }

    #[derive(Debug)]
    struct Bytes(&'static [u8]);

    impl Serialize for Bytes {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_bytes(self.0)
        }
    }

    #[test]
    fn bytes() {
        assert_eq!(check(&Bytes(b"")), "[]");
        assert_eq!(check(&Bytes(&[0, 9, 10, 99, 100, 255])), "[0,9,10,99,100,255]");
    }

    #[derive(Debug)]
    struct Displayed(&'static str);

    impl Serialize for Displayed {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.collect_str(self.0)
        }
    }

    #[test]
    fn collect_str() {
        assert_eq!(check(&Displayed("a \"b\"\n")), r#""a \"b\"\n""#);
        assert_eq!(check(&HashMap::from([(Displayed("k"), 1)])), r#"{"k":1}"#);
    }

    impl PartialEq for Displayed {
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    impl Eq for Displayed {}
    impl std::hash::Hash for Displayed {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.hash(state);
        }
    }

    struct Failing;

    impl Serialize for Failing {
        fn serialize<S: Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(S::Error::custom("no good"))
        }
    }

    #[test]
    fn custom_error() {
        assert_eq!(check_error(&Failing), "no good");
        assert_eq!(to_vec(&[Failing]).unwrap_err(), Error::Message("no good".to_owned()));
    }

    #[test]
    fn deep_nesting() {
        #[derive(Debug, Serialize)]
        struct Node {
            children: Vec<Node>,
            value: u32,
        }
        let mut node = Node {
            children: vec![],
            value: 0,
        };
        // miri runs this a few hundred times slower
        let depth = if cfg!(miri) { 40 } else { 150 };
        for value in 1..depth {
            node = Node {
                children: vec![
                    node,
                    Node {
                        children: vec![],
                        value: value * 1000,
                    },
                ],
                value,
            };
        }
        check(&node);
    }

    #[test]
    fn round_trip() {
        #[derive(Debug, PartialEq, Serialize, serde::Deserialize)]
        struct Person {
            name: String,
            age: Option<u8>,
            scores: Vec<f64>,
            tags: BTreeMap<String, (i64, bool)>,
        }
        let person = Person {
            name: "Jo \"the\" \u{1f600}\n".to_owned(),
            age: None,
            scores: vec![0.1, -2.0, 1e300, 5e-324],
            tags: BTreeMap::from([("a".to_owned(), (i64::MIN, true))]),
        };
        let json = to_vec(&person).unwrap();
        assert_eq!(jiter::serde::from_slice::<Person>(&json).unwrap(), person);
    }
}

#[test]
fn jsonc() {
    #[derive(Deserialize, Debug, PartialEq)]
    struct Config<'a> {
        name: &'a str,
        values: Vec<u8>,
        #[serde(default)]
        skipped: Option<u8>,
    }
    let data = r#"
        // a config file
        {
            "name": "jiter", /* borrowed */
            "values": [1, /* two */ 2, 3,], // not allowed: trailing comma
        }
    "#;
    assert!(from_str_jsonc::<Config>(data).is_err());
    let data = r#"
        // a config file
        {
            "name": "jiter", /* borrowed */
            "ignored": {"deep": [1, /* c */ 2]}, // skipped via ignored_any
            "values": [1, /* two */ 2, 3] // three values
        }
    "#;
    let expected = Config {
        name: "jiter",
        values: vec![1, 2, 3],
        skipped: None,
    };
    assert_eq!(from_str_jsonc::<Config>(data).unwrap(), expected);
    assert_eq!(from_slice_jsonc::<Config>(data.as_bytes()).unwrap(), expected);
    assert!(from_str::<Config>(data).is_err());

    let mut de = JiterDeserializer::new(b"/* c */ NaN // c")
        .with_allow_inf_nan()
        .with_allow_comments();
    assert!(f64::deserialize(&mut de).unwrap().is_nan());
    de.finish().unwrap();
}
