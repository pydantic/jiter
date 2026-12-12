//! Tests for behaviour that mutation testing with `cargo-mutants` showed nothing else checked.

#[cfg(feature = "num-bigint")]
use std::str::FromStr;

#[cfg(feature = "num-bigint")]
use num_bigint::BigInt;

#[cfg(feature = "num-bigint")]
use jiter::NumberAny;
use jiter::{Jiter, JiterErrorType, JsonErrorType, JsonType, JsonValue, NumberInt, PartialMode, Peek};

#[cfg(feature = "num-bigint")]
fn big(int: NumberInt) -> BigInt {
    match int {
        NumberInt::Int(int) => int.into(),
        NumberInt::BigInt(big) => big,
    }
}

#[test]
fn partial_mode_from_bool() {
    assert!(PartialMode::from(true).is_active());
    assert!(matches!(PartialMode::from(true), PartialMode::On));
    assert!(!PartialMode::from(false).is_active());
}

#[test]
fn peek_debug() {
    let cases = [
        (Peek::Null, "Null"),
        (Peek::True, "True"),
        (Peek::False, "False"),
        (Peek::Minus, "Minus"),
        (Peek::Infinity, "Infinity"),
        (Peek::NaN, "NaN"),
        (Peek::String, "String"),
        (Peek::Array, "Array"),
        (Peek::Object, "Object"),
        (Peek::new(b'7'), "Peek('7')"),
    ];
    for (peek, expected) in cases {
        assert_eq!(format!("{peek:?}"), expected);
    }
}

#[test]
fn next_int_on_a_float_is_a_wrong_type() {
    for json in ["NaN", "Infinity", "0.5", "0e3", "0E3", "-0.5", "1.5", "1e3"] {
        let error = Jiter::new(json.as_bytes()).with_allow_inf_nan().next_int().unwrap_err();
        let expected = JiterErrorType::WrongType {
            expected: JsonType::Int,
            actual: JsonType::Float,
        };
        assert_eq!(error.error_type, expected, "{json}");
        assert_eq!(error.index, 0, "{json}");
    }
}

#[test]
fn next_int_leading_zero() {
    for (json, index) in [("01", 1), ("-01", 2), ("00", 1), ("[09]", 2)] {
        let mut jiter = Jiter::new(json.as_bytes());
        if json.starts_with('[') {
            jiter.next_array().unwrap();
        }
        let error = jiter.next_int().unwrap_err();
        assert_eq!(
            error.error_type,
            JiterErrorType::JsonError(JsonErrorType::InvalidNumber),
            "{json}"
        );
        assert_eq!(error.index, index, "{json}");
    }

    let mut jiter = Jiter::new(b"[0, -0,0]");
    jiter.next_array().unwrap();
    assert_eq!(jiter.next_int().unwrap(), NumberInt::Int(0));
    jiter.array_step().unwrap();
    assert_eq!(jiter.next_int().unwrap(), NumberInt::Int(0));
    jiter.array_step().unwrap();
    assert_eq!(jiter.next_int().unwrap(), NumberInt::Int(0));
    assert_eq!(jiter.array_step().unwrap(), None);
    jiter.finish().unwrap();
}

#[test]
fn skip_reports_the_same_error_as_parse() {
    let cases = [
        ("x", JsonErrorType::ExpectedSomeValue, 0),
        ("+1", JsonErrorType::ExpectedSomeValue, 0),
        ("[1, x]", JsonErrorType::ExpectedSomeValue, 4),
        (r#"{"a": x}"#, JsonErrorType::ExpectedSomeValue, 6),
        ("-a", JsonErrorType::InvalidNumber, 1),
        ("[-]", JsonErrorType::InvalidNumber, 2),
        ("[1, -a]", JsonErrorType::InvalidNumber, 5),
        ("[1, 01]", JsonErrorType::InvalidNumber, 5),
        ("[1, 1.]", JsonErrorType::InvalidNumber, 6),
        ("[1, 1e]", JsonErrorType::InvalidNumber, 6),
        ("[1, 1e+]", JsonErrorType::InvalidNumber, 7),
        ("1.", JsonErrorType::EofWhileParsingValue, 2),
        ("1e", JsonErrorType::EofWhileParsingValue, 2),
        ("1e-", JsonErrorType::EofWhileParsingValue, 3),
    ];
    for (json, error_type, index) in cases {
        let parse_error = JsonValue::parse(json.as_bytes(), false).unwrap_err();
        assert_eq!(parse_error.error_type, error_type, "{json}");
        assert_eq!(parse_error.index, index, "{json}");

        let skip_error = Jiter::new(json.as_bytes()).next_skip().unwrap_err();
        assert_eq!(skip_error.error_type, JiterErrorType::JsonError(error_type), "{json}");
        assert_eq!(skip_error.index, index, "{json}");
    }
}

#[test]
fn skip_resumes_an_object_after_a_nested_container() {
    for json in [
        r#"{"a":{"b":[1],"c":2}}"#,
        r#"[{"b":[1],"c":2}]"#,
        r#"[[{"b":{},"c":[2]},3]]"#,
        r#"{"a":[{"b":[[1]],"c":{"d":[]},"e":2},3],"f":4}"#,
        r#"[{"a":[1],"b":2},[[1],2]]"#,
        r#"[[[1],2],{"a":[1],"b":2},[[1],2]]"#,
        r#"{"a":{"b":[1],"c":2},"d":[[1],2],"e":{"f":{},"g":3}}"#,
    ] {
        JsonValue::parse(json.as_bytes(), false).unwrap();
        let mut jiter = Jiter::new(json.as_bytes());
        jiter.next_skip().unwrap_or_else(|e| panic!("{json}: {e}"));
        jiter.finish().unwrap();
    }
    for json in [
        r#"{"a":{"b":[1]:"c"}}"#,
        r#"[{"b":[1],"c"}]"#,
        r#"[[{"b":[1]},"c":2]]"#,
        r#"[{"a":[1],"b":2},[[1],"b":2]]"#,
    ] {
        JsonValue::parse(json.as_bytes(), false).unwrap_err();
        Jiter::new(json.as_bytes()).next_skip().unwrap_err();
    }
}

/// Integers past 18 digits are decoded 16 bytes at a time when that many bytes of input are
/// left, so these are followed by enough input to take that path whatever their length.
#[test]
#[cfg(feature = "num-bigint")]
fn long_integers_before_more_input() {
    let digits = "1234567890987654321012345678909876543210123456789098765432101234567890";
    for sign in ["", "-"] {
        for len in 1..=digits.len() {
            let number = format!("{sign}{}", &digits[..len]);
            let expected = BigInt::from_str(&number).unwrap();

            for (suffix, float) in [("", false), (".5", true), ("e2", true), ("E-2", true)] {
                let json = format!("[{number}{suffix}, \"0123456789abcdef0123456789abcdef\"]");
                let mut jiter = Jiter::new(json.as_bytes());
                jiter.next_array().unwrap();
                match jiter.next_number().unwrap() {
                    NumberAny::Float(parsed) => {
                        assert!(float, "{json}");
                        let expected: f64 = format!("{number}{suffix}").parse().unwrap();
                        assert_eq!(parsed.to_bits(), expected.to_bits(), "{json}");
                    }
                    NumberAny::Int(int) => {
                        assert!(!float, "{json}");
                        assert_eq!(big(int), expected, "{json}");
                    }
                }
                assert_eq!(jiter.array_step().unwrap(), Some(Peek::String), "{json}");

                let mut jiter = Jiter::new(json.as_bytes());
                jiter.next_array().unwrap();
                if float {
                    let error = jiter.next_int().unwrap_err();
                    let expected = JiterErrorType::WrongType {
                        expected: JsonType::Int,
                        actual: JsonType::Float,
                    };
                    assert_eq!(error.error_type, expected, "{json}");
                } else {
                    assert_eq!(big(jiter.next_int().unwrap()), expected, "{json}");
                    assert_eq!(jiter.array_step().unwrap(), Some(Peek::String), "{json}");
                }

                let mut jiter = Jiter::new(json.as_bytes());
                jiter.next_array().unwrap();
                let bytes = jiter.next_number_bytes().unwrap();
                assert_eq!(bytes, format!("{number}{suffix}").as_bytes(), "{json}");

                let mut jiter = Jiter::new(json.as_bytes());
                jiter.next_skip().unwrap();
                jiter.finish().unwrap();
            }
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn serde_enum_error_messages() {
    #[derive(Debug, serde::Deserialize)]
    #[allow(dead_code)]
    enum Kind {
        A(u8),
    }

    for (json, expected) in [
        ("1", "expected a string or single-key object for an enum at index 0"),
        ("[1]", "expected a string or single-key object for an enum at index 0"),
        ("{}", "expected a single-key object for an enum at index 0"),
        (
            r#"{"A": 1, "A": 2}"#,
            "expected a single-key object for an enum at index 13",
        ),
    ] {
        let error = jiter::serde::from_str::<Kind>(json).unwrap_err();
        assert_eq!(error.to_string(), expected, "{json}");
    }
}
