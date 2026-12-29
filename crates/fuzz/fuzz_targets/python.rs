#![no_main]
//! `PythonParse` builds Python objects directly, with its own string cache, so it is compared
//! with `JsonValue::parse`, whose value is converted to Python afterwards. Every cache mode and
//! partial mode must give the same object or the same error. The string caches are kept from one
//! input to the next, so a key cached for one document is looked up by the documents after it.
//!
//! A lone surrogate is an error for `JsonValue` but not for `PythonParse`, whose object for a
//! complete document with one is compared with that of `json.loads`.

use jiter::{FloatMode, JsonErrorType, JsonValue, PartialMode, PythonParse, StringCacheMode};
use libfuzzer_sys::fuzz_target;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};

fuzz_target!(|data: &[u8]| {
    Python::attach(|py| {
        let loads = std::cell::OnceCell::new();
        for partial_mode in [PartialMode::Off, PartialMode::On, PartialMode::TrailingStrings] {
            let expected = JsonValue::parse_with_config(data, false, partial_mode);
            for cache_mode in [StringCacheMode::All, StringCacheMode::Keys, StringCacheMode::None] {
                let parse = PythonParse {
                    cache_mode,
                    partial_mode,
                    ..PythonParse::default()
                };
                let result = parse.python_parse(py, data);
                if matches!(cache_mode, StringCacheMode::All) {
                    check_options(py, data, partial_mode, result.is_ok(), expected.as_ref().ok());
                }
                match (result, &expected) {
                    (Ok(object), Ok(value)) => {
                        let value = value.into_pyobject(py).unwrap();
                        assert!(
                            object.eq(&value).unwrap(),
                            "{cache_mode:?} {partial_mode:?}: {object} from PythonParse, {value} from JsonValue"
                        );
                    }
                    (result, Err(expected)) if is_lone_surrogate(expected) => {
                        let loads = loads.get_or_init(|| {
                            py.import("json")
                                .unwrap()
                                .call_method1("loads", (PyBytes::new(py, data),))
                        });
                        let agree = match (&result, loads) {
                            (Ok(object), Ok(value)) => object.eq(value).unwrap(),
                            // the input ends early, or goes on after the first value
                            (Ok(_), Err(_)) => partial_mode.is_active(),
                            (Err(error), Ok(_)) => json_loads_accepts(&error.error_type, data),
                            (Err(error), Err(_)) => {
                                !is_lone_surrogate(error)
                                    && !matches!(error.error_type, JsonErrorType::InternalError(_))
                            }
                        };
                        assert!(
                            agree,
                            "{cache_mode:?} {partial_mode:?}: {result:?} from PythonParse, {loads:?} from json.loads"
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
        }
    });
});

/// Whether `JsonValue` stopped at half of a surrogate pair without the other half, which a Python
/// `str` can hold.
fn is_lone_surrogate(error: &jiter::JsonError) -> bool {
    matches!(
        error.error_type,
        JsonErrorType::LoneLeadingSurrogateInHexEscape | JsonErrorType::UnexpectedEndOfHexEscape
    )
}

/// Whether `json.loads` can accept a document for which `PythonParse` gives this error. It accepts a
/// surrogate that is not escaped, `NaN` and `Infinity`, longer numbers and deeper nesting.
fn json_loads_accepts(error: &JsonErrorType, data: &[u8]) -> bool {
    match error {
        JsonErrorType::InvalidUnicodeCodePoint => std::str::from_utf8(data).is_err(),
        JsonErrorType::ExpectedSomeValue
        | JsonErrorType::InvalidNumber
        | JsonErrorType::NumberOutOfRange
        | JsonErrorType::RecursionLimitExceeded => true,
        _ => false,
    }
}

/// The other options change what is returned, not whether there is an error, apart from
/// `catch_duplicate_keys`, which is an error exactly where an object has a key twice.
fn check_options(py: Python<'_>, data: &[u8], partial_mode: PartialMode, accepted: bool, value: Option<&JsonValue>) {
    for float_mode in [FloatMode::Decimal, FloatMode::LosslessFloat] {
        let parse = PythonParse {
            partial_mode,
            float_mode,
            ..PythonParse::default()
        };
        let result = parse.python_parse(py, data);
        match (&result, accepted) {
            // `decimal.Decimal` refuses an exponent beyond its limit, about 10^18, where an `f64`
            // is infinite or zero
            (Err(error), true)
                if matches!(float_mode, FloatMode::Decimal)
                    && matches!(&error.error_type, JsonErrorType::InternalError(message) if message.starts_with("InvalidOperation")) =>
                {}
            _ => assert_eq!(result.is_ok(), accepted, "{float_mode:?} {partial_mode:?}: {result:?}"),
        }
    }

    let parse = PythonParse {
        partial_mode,
        catch_duplicate_keys: true,
        ..PythonParse::default()
    };
    let result = parse.python_parse(py, data);
    if !accepted {
        assert!(result.is_err(), "{partial_mode:?}: {result:?}");
        return;
    }
    let duplicate = match value {
        Some(value) if has_duplicate_key(value) => Some(true),
        // in partial mode a key can be repeated by a member that is cut off, which the check
        // reports although the member is left out of the value
        Some(_) if partial_mode.is_active() => None,
        Some(_) => Some(false),
        None => python_duplicate_keys(py, data),
    };
    if let Err(error) = &result {
        assert!(
            matches!(error.error_type, JsonErrorType::DuplicateKey(_)),
            "{partial_mode:?}: {error:?}"
        );
    }
    if let Some(duplicate) = duplicate {
        assert_eq!(result.is_err(), duplicate, "{partial_mode:?}: {result:?}");
    }
}

/// For a document with a lone surrogate, collect each object's pairs before a dict drops duplicate
/// keys. In a partial document only closed objects reach the hook, so a duplicate can go unseen.
fn python_duplicate_keys(py: Python<'_>, data: &[u8]) -> Option<bool> {
    let objects = PyList::empty(py);
    let kwargs = PyDict::new(py);
    kwargs
        .set_item("object_pairs_hook", objects.getattr("append").unwrap())
        .unwrap();
    let json = py.import("json").unwrap();
    let complete = json
        .call_method("loads", (PyBytes::new(py, data),), Some(&kwargs))
        .is_ok();
    let dict = py.get_type::<PyDict>();
    if objects
        .iter()
        .any(|pairs| dict.call1((&pairs,)).unwrap().len().unwrap() < pairs.len().unwrap())
    {
        Some(true)
    } else {
        complete.then_some(false)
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
