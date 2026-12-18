#![no_main]
//! `PythonParse` builds Python objects directly, with its own string cache, so it is compared
//! with `JsonValue::parse`, whose value is converted to Python afterwards. Every cache mode and
//! partial mode must give the same object or the same error. The string caches are kept from one
//! input to the next, so a key cached for one document is looked up by the documents after it.

use jiter::{FloatMode, JsonErrorType, JsonValue, PartialMode, PythonParse, StringCacheMode};
use libfuzzer_sys::fuzz_target;
use pyo3::prelude::*;

fuzz_target!(|data: &[u8]| {
    Python::attach(|py| {
        for partial_mode in [PartialMode::Off, PartialMode::On, PartialMode::TrailingStrings] {
            let expected = JsonValue::parse_with_config(data, false, partial_mode, false);
            for cache_mode in [StringCacheMode::All, StringCacheMode::Keys, StringCacheMode::None] {
                let parse = PythonParse {
                    cache_mode,
                    partial_mode,
                    ..PythonParse::default()
                };
                match (parse.python_parse(py, data), &expected) {
                    (Ok(object), Ok(value)) => {
                        let value = value.into_pyobject(py).unwrap();
                        assert!(
                            object.eq(&value).unwrap(),
                            "{cache_mode:?} {partial_mode:?}: {object} from PythonParse, {value} from JsonValue"
                        );
                    }
                    (Err(error), Err(expected)) => {
                        assert_eq!(&error, expected, "{cache_mode:?} {partial_mode:?}");
                    }
                    (object, _) => {
                        panic!(
                            "{cache_mode:?} {partial_mode:?}: {object:?} from PythonParse, {expected:?} from JsonValue"
                        )
                    }
                }
            }
            check_options(py, data, partial_mode, &expected);
        }
    });
});

/// The other options change what is returned, not whether there is an error, apart from
/// `catch_duplicate_keys`, which is an error exactly where an object has a key twice.
fn check_options(
    py: Python<'_>,
    data: &[u8],
    partial_mode: PartialMode,
    expected: &Result<JsonValue, jiter::JsonError>,
) {
    for float_mode in [FloatMode::Decimal, FloatMode::LosslessFloat] {
        let parse = PythonParse {
            partial_mode,
            float_mode,
            ..PythonParse::default()
        };
        let result = parse.python_parse(py, data);
        match (&result, expected) {
            // `decimal.Decimal` refuses an exponent beyond its limit, about 10^18, where an `f64`
            // is infinite or zero
            (Err(error), Ok(_))
                if matches!(float_mode, FloatMode::Decimal)
                    && matches!(&error.error_type, JsonErrorType::InternalError(message) if message.starts_with("InvalidOperation")) =>
                {}
            _ => assert_eq!(
                result.is_ok(),
                expected.is_ok(),
                "{float_mode:?} {partial_mode:?}: {result:?}"
            ),
        }
    }

    let parse = PythonParse {
        partial_mode,
        catch_duplicate_keys: true,
        ..PythonParse::default()
    };
    let result = parse.python_parse(py, data);
    match expected {
        // in partial mode a key can be repeated by a member that is cut off, which the check
        // reports although the member is left out of the value
        Ok(value) if partial_mode.is_active() => assert!(
            result.is_err() || !has_duplicate_key(value),
            "{partial_mode:?}: {result:?}"
        ),
        Ok(value) => assert_eq!(
            result.is_err(),
            has_duplicate_key(value),
            "{partial_mode:?}: {result:?}"
        ),
        Err(_) => assert!(result.is_err(), "{partial_mode:?}: {result:?}"),
    }
}

fn has_duplicate_key(value: &JsonValue) -> bool {
    match value {
        JsonValue::Array(array) => array.iter().any(has_duplicate_key),
        JsonValue::Object(object) => {
            let mut keys = std::collections::HashSet::new();
            object
                .iter()
                .any(|(key, value)| !keys.insert(key) || has_duplicate_key(value))
        }
        _ => false,
    }
}
