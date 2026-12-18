#![no_main]
#![allow(clippy::dbg_macro)]

use indexmap::IndexMap;
use jiter::{JsonError as JiterError, JsonErrorType as JiterJsonErrorType, JsonValue as JiterValue, LinePosition};
use serde_json::{Error as SerdeError, Number as SerdeNumber, Value as SerdeValue};

use libfuzzer_sys::fuzz_target;
use num_traits::ToPrimitive;

pub fn values_equal(jiter_value: &JiterValue, serde_value: &SerdeValue) -> bool {
    match (jiter_value, serde_value) {
        (JiterValue::Null, SerdeValue::Null) => true,
        (JiterValue::Bool(b1), SerdeValue::Bool(b2)) => b1 == b2,
        (JiterValue::Int(i1), SerdeValue::Number(n2)) => ints_equal(i1, n2),
        (JiterValue::BigInt(i1), SerdeValue::Number(n2)) => floats_approx(i1.to_f64(), n2.as_f64()),
        (JiterValue::Float(f1), SerdeValue::Number(n2)) => floats_approx(Some(*f1), n2.as_f64()),
        (JiterValue::Str(s1), SerdeValue::String(s2)) => s1 == s2,
        (JiterValue::Array(a1), SerdeValue::Array(a2)) => {
            if a1.len() != a2.len() {
                return false;
            }
            for (v1, v2) in a1.iter().zip(a2.iter()) {
                if !values_equal(v1, v2) {
                    return false;
                }
            }
            true
        }
        (JiterValue::Object(o1), SerdeValue::Object(o2)) => {
            // deduplicate, as `jiter` doesn't do this during parsing
            let o1: IndexMap<_, _> = o1.iter().map(|(k, v)| (k, v)).collect();
            if o1.len() != o2.len() {
                return false;
            }
            for (k1, v1) in o1 {
                if let Some(v2) = o2.get::<str>(k1.as_ref()) {
                    if !values_equal(v1, v2) {
                        return false;
                    }
                } else {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

fn floats_approx(f1: Option<f64>, f2: Option<f64>) -> bool {
    match (f1, f2) {
        (Some(f1), Some(f2)) => {
            let mut threshold = f1.abs() / 1_000_000_f64;
            if threshold < 0.000_000_1 {
                threshold = 0.000_000_1;
            }
            let diff = f1 - f2;
            diff.abs() <= threshold
        }
        _ => false,
    }
}

fn ints_equal(i1: &i64, n2: &SerdeNumber) -> bool {
    let i1 = *i1;
    if let Some(i2) = n2.as_i64() {
        if i1 == i2 {
            return true;
        }
    }
    floats_approx(i1.to_f64(), n2.as_f64())
}

fn remove_suffix(s: &str) -> &str {
    match s.find("line ") {
        Some(line_index) => &s[..line_index],
        None => s,
    }
}

fn errors_equal(jiter_error: &JiterError, serde_error: &SerdeError, json_data: &[u8]) -> bool {
    let jiter_error_str = jiter_error.description(json_data);
    let serde_error_str = serde_error.to_string();
    if serde_error_str.starts_with("number out of range") {
        // ignore this case as serde is stricter so fails on this before jiter does
        true
    } else if serde_error_str.starts_with("recursion limit exceeded") {
        // serde has a different recursion limit to jiter
        true
    } else if matches!(jiter_error.error_type, JiterJsonErrorType::InvalidUnicodeCodePoint) {
        // https://github.com/serde-rs/json/issues/1083
        remove_suffix(&jiter_error_str) == remove_suffix(&serde_error_str)
    } else if jiter_error_str.starts_with("invalid escape at line")
        && serde_error_str.starts_with("invalid escape at line")
    {
        // see fuzz failures on #130
        true
    } else {
        jiter_error_str == serde_error_str
    }
}

fuzz_target!(|json_data: &[u8]| {
    compare_deserializer(json_data);
    compare_value(json_data);
});

/// `jiter::serde::from_slice` into a `serde_json::Value` must agree with `serde_json::from_slice`.
fn compare_deserializer(json_data: &[u8]) {
    match (
        jiter::serde::from_slice::<SerdeValue>(json_data),
        serde_json::from_slice::<SerdeValue>(json_data),
    ) {
        (Ok(jiter_value), Ok(serde_value)) => {
            if !serde_values_equal(&jiter_value, &serde_value) {
                dbg!(jiter_value, serde_value);
                panic!("jiter::serde and serde_json deserialized different values");
            }
        }
        (Ok(jiter_value), Err(serde_error)) => {
            let serde_error = serde_error.to_string();
            if !serde_error.starts_with("recursion limit exceeded") {
                dbg!(jiter_value, serde_error);
                panic!("jiter::serde deserialized what serde_json rejected");
            }
        }
        // an integer outside the `i64` and `u64` ranges reaches the visitor as an `i128` or `u128`,
        // which `serde_json::Value` refuses without `arbitrary_precision`, where serde_json reads a
        // float; the message is the one `serde_json::Number` gives for that. serde_json goes on to
        // a value, or to an error further on
        (Err(jiter_error), Ok(_)) if jiter_error.to_string().starts_with("JSON number out of range") => {}
        (Err(jiter_error), Err(serde_error))
            if jiter_error.to_string().starts_with("JSON number out of range")
                && jiter_error.index().is_some_and(|index| {
                    let position = LinePosition::find(json_data, index);
                    (serde_error.line(), serde_error.column()) > (position.line, position.column)
                }) => {}
        (Err(jiter_error), Ok(serde_value)) => {
            dbg!(jiter_error, serde_value);
            panic!("serde_json deserialized what jiter::serde rejected");
        }
        (Err(jiter_error), Err(serde_error)) => {
            let jiter_error = jiter_error.description(json_data);
            let serde_error = serde_error.to_string();
            if !deserializer_errors_equal(&jiter_error, &serde_error) {
                dbg!(jiter_error, serde_error);
                panic!("jiter::serde and serde_json gave different errors");
            }
        }
    }
}

/// The differences between the two deserializers' errors that are accepted, see `errors_equal`.
fn deserializer_errors_equal(jiter_error: &str, serde_error: &str) -> bool {
    // the two have different recursion limits
    let recursion =
        serde_error.starts_with("recursion limit exceeded") || jiter_error.starts_with("recursion limit exceeded");
    // the same error at a different position: jiter points at the start of a number that is out of
    // range, serde_json at its end
    let moved = ["invalid unicode code point", "invalid escape", "number out of range"]
        .iter()
        .any(|message| jiter_error.starts_with(message))
        && remove_suffix(jiter_error) == remove_suffix(serde_error);
    recursion || moved || jiter_error == serde_error
}

fn serde_values_equal(v1: &SerdeValue, v2: &SerdeValue) -> bool {
    match (v1, v2) {
        (SerdeValue::Number(n1), SerdeValue::Number(n2)) => n1 == n2 || floats_approx(n1.as_f64(), n2.as_f64()),
        (SerdeValue::Array(a1), SerdeValue::Array(a2)) => {
            a1.len() == a2.len() && a1.iter().zip(a2).all(|(v1, v2)| serde_values_equal(v1, v2))
        }
        (SerdeValue::Object(o1), SerdeValue::Object(o2)) => {
            o1.len() == o2.len()
                && o1
                    .iter()
                    .zip(o2)
                    .all(|((k1, v1), (k2, v2))| k1 == k2 && serde_values_equal(v1, v2))
        }
        _ => v1 == v2,
    }
}

fn compare_value(json_data: &[u8]) {
    let jiter_value = match JiterValue::parse(json_data, false) {
        Ok(v) => v,
        Err(jiter_error) => {
            match serde_json::from_slice::<SerdeValue>(json_data) {
                Ok(serde_value) => {
                    dbg!(json_data, serde_value, jiter_error);
                    panic!("jiter failed to parse when serde passed");
                }
                Err(serde_error) => {
                    if errors_equal(&jiter_error, &serde_error, json_data) {
                        return;
                    } else {
                        eprintln!("============================");
                        dbg!(
                            &jiter_error,
                            jiter_error.description(json_data),
                            &serde_error,
                            serde_error.to_string()
                        );
                        panic!("errors not equal");
                        // return
                    }
                }
            }
        }
    };
    let serde_value: SerdeValue = match serde_json::from_slice(json_data) {
        Ok(v) => v,
        Err(error) => {
            let error_string = error.to_string();
            if error_string.starts_with("number out of range") {
                // this happens because of stricter behaviour on exponential floats in serde
                return;
            } else if error_string.starts_with("recursion limit exceeded") {
                // serde has a different recursion limit to jiter
                return;
            } else {
                dbg!(error, error_string, jiter_value);
                panic!("serde_json failed to parse json that Jiter did");
            }
        }
    };

    if !values_equal(&jiter_value, &serde_value) {
        dbg!(jiter_value, serde_value);
        panic!("values not equal");
    }
}
