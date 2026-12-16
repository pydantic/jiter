use pyo3::prelude::*;
use pyo3::types::PyString;

use jiter::{JsonValue, PythonParse, StringCacheMode, cached_py_string, cached_py_string_ascii, pystring_ascii_new};

/// The string cache is process-global, so tests that parse with it on, or that read `cache_usage`,
/// take this first: the harness runs the tests in this binary on several threads at once.
static CACHE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn cache_lock() -> std::sync::MutexGuard<'static, ()> {
    CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(feature = "num-bigint")]
#[test]
fn test_to_py_object_numeric() {
    let value = JsonValue::parse(
        br#"  { "int": 1, "bigint": 123456789012345678901234567890, "float": 1.2}  "#,
        false,
    )
    .unwrap();
    Python::attach(|py| {
        let python_value = value.into_pyobject(py).unwrap();
        let string = python_value.to_string();
        assert_eq!(
            string,
            "{'int': 1, 'bigint': 123456789012345678901234567890, 'float': 1.2}"
        );
    });
}

#[test]
fn test_to_py_object_other() {
    let value = JsonValue::parse(
        br#"["string", "\u00a3", true, false, null, NaN, Infinity, -Infinity]"#,
        true,
    )
    .unwrap();
    Python::attach(|py| {
        let python_value = value.into_pyobject(py).unwrap();
        let string = python_value.to_string();
        assert_eq!(string, "['string', '£', True, False, None, nan, inf, -inf]");
    });
}

#[test]
fn test_cache_into() {
    Python::attach(|py| {
        let c: StringCacheMode = true.into_pyobject(py).unwrap().extract().unwrap();
        assert!(matches!(c, StringCacheMode::All));

        let c: StringCacheMode = false.into_pyobject(py).unwrap().extract().unwrap();
        assert!(matches!(c, StringCacheMode::None));

        let c: StringCacheMode = PyString::new(py, "all").extract().unwrap();
        assert!(matches!(c, StringCacheMode::All));

        let c: StringCacheMode = PyString::new(py, "keys").extract().unwrap();
        assert!(matches!(c, StringCacheMode::Keys));

        let c: StringCacheMode = PyString::new(py, "none").extract().unwrap();
        assert!(matches!(c, StringCacheMode::None));

        let e = PyString::new(py, "wrong").extract::<StringCacheMode>().unwrap_err();
        assert_eq!(
            e.to_string(),
            "ValueError: Invalid string cache mode, should be `'all'`, '`keys`', `'none`' or a `bool`"
        );
        let e = 123i32
            .into_pyobject(py)
            .unwrap()
            .extract::<StringCacheMode>()
            .unwrap_err();
        assert_eq!(
            e.to_string(),
            "TypeError: Invalid string cache mode, should be `'all'`, '`keys`', `'none`' or a `bool`"
        );
    });
}

#[test]
fn test_pystring_ascii_new() {
    let json = "100abc";
    Python::attach(|py| {
        // SAFETY: `json` contains only ASCII characters.
        let s = unsafe { pystring_ascii_new(py, json) };
        assert_eq!(s.to_string(), "100abc");
    });
}

/// Strings of under two bytes and of 64 or more are not cached, so both sides of each limit are
/// covered.
#[test]
fn test_cached_py_string() {
    let _cache = cache_lock();
    Python::attach(|py| {
        for _ in 0..2 {
            for len in [0, 1, 2, 3, 63, 64, 65] {
                let ascii = "a".repeat(len);
                assert_py_str(cached_py_string(py, &ascii).as_any(), &ascii);
                // SAFETY: `ascii` contains only ASCII characters.
                assert_py_str(unsafe { cached_py_string_ascii(py, &ascii) }.as_any(), &ascii);

                let non_ascii = format!("{ascii}\u{e9}");
                assert_py_str(cached_py_string(py, &non_ascii).as_any(), &non_ascii);
            }
        }
        jiter::cache_clear();
    });
}

#[test]
fn test_python_parse_default() {
    let _cache = cache_lock();
    Python::attach(|py| {
        let v = PythonParse::default().python_parse(py, b"[123]").unwrap();
        assert_eq!(v.to_string(), "[123]");
    });
}

#[test]
fn test_string_cache_pool() {
    // one test, not several: these assertions read the process-global pool, so they must not run
    // beside each other
    let _cache = cache_lock();
    let json = br#"{"some_key": "some_value", "another_key": "another_value"}"#;
    Python::attach(|py| {
        // dropping cached strings releases Python objects, so clear while attached
        jiter::cache_clear();
        let parse = PythonParse {
            cache_mode: StringCacheMode::All,
            ..Default::default()
        };
        parse.python_parse(py, json).unwrap();
        // the parse put its cache back, with the keys and values it interned still in it
        assert_eq!(jiter::cache_usage(), 4);
        // a second parse takes that same cache back out and finds them already there
        parse.python_parse(py, json).unwrap();
        assert_eq!(jiter::cache_usage(), 4);
        jiter::cache_clear();
        assert_eq!(jiter::cache_usage(), 0);
    });

    // parses from several threads must not lose or double-free a cache, and must not deadlock
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                Python::attach(|py| {
                    let parse = PythonParse {
                        cache_mode: StringCacheMode::All,
                        ..Default::default()
                    };
                    for _ in 0..200 {
                        parse.python_parse(py, json).unwrap();
                    }
                });
            });
        }
    });
    // every cache a thread built came back to the pool or was dropped, and each holds the same
    // four strings, so usage is a multiple of four and bounded by the pool
    Python::attach(|_| {
        let usage = jiter::cache_usage();
        assert_eq!(usage % 4, 0, "unexpected cache usage {usage}");
        assert!(usage <= 4 * 8, "pool grew past its bound: {usage}");
        jiter::cache_clear();
    });
}

const CACHE_MODES: [StringCacheMode; 3] = [StringCacheMode::All, StringCacheMode::Keys, StringCacheMode::None];

/// A parsed string must be the string in the document and report its own contents correctly,
/// whichever way it was built.
fn assert_py_str(value: &Bound<'_, PyAny>, expected: &str) {
    let value = value.cast::<PyString>().unwrap();
    assert_eq!(value.to_str().unwrap(), expected);
    assert_eq!(value.len().unwrap(), expected.chars().count());
    let is_ascii: bool = value.call_method0("isascii").unwrap().extract().unwrap();
    assert_eq!(is_ascii, expected.is_ascii(), "{expected:?}");
}

/// What a document parses to must not depend on what the string cache holds from earlier
/// documents: a key is only ever served from the cache as itself.
#[test]
fn test_string_cache_does_not_alter_results() {
    let _cache = cache_lock();
    Python::attach(|py| {
        jiter::cache_clear();
        let parse = PythonParse::default();
        parse.python_parse(py, br#"{"admin":false}"#).unwrap();
        let v = parse
            .python_parse(py, br#"{"group:tkim2bobgfja6gmln7n":true}"#)
            .unwrap();
        assert_eq!(v.to_string(), "{'group:tkim2bobgfja6gmln7n': True}");

        // more distinct strings than the cache has slots, so entries are evicted and replaced all
        // the way through, and a second pass that meets whatever the first left behind
        for cache_mode in CACHE_MODES {
            let parse = PythonParse {
                cache_mode,
                ..Default::default()
            };
            for _pass in 0..2 {
                for doc in 0..40 {
                    let strings: Vec<String> = (0..1000)
                        .map(|i| format!("{}:{}", if i % 7 == 0 { "cl\u{e9}" } else { "key" }, doc * 1000 + i))
                        .collect();
                    let members: Vec<String> = strings.iter().map(|s| format!(r#""{s}": "{s}""#)).collect();
                    let json = format!("{{{}}}", members.join(", "));
                    let v = parse.python_parse(py, json.as_bytes()).unwrap();
                    let dict = v.cast::<pyo3::types::PyDict>().unwrap();
                    assert_eq!(dict.len(), strings.len());
                    for ((key, value), expected) in dict.iter().zip(&strings) {
                        assert_py_str(&key, expected);
                        assert_py_str(&value, expected);
                    }
                }
            }
        }
        jiter::cache_clear();
    });
}

/// Strings take the ASCII fast path on the say-so of the scan, so a non-ASCII character or an
/// escape at any offset into a 16-byte chunk has to be seen.
#[test]
fn test_parsed_strings_match_their_ascii_flag() {
    let _cache = cache_lock();
    Python::attach(|py| {
        for cache_mode in CACHE_MODES {
            let parse = PythonParse {
                cache_mode,
                ..Default::default()
            };
            for prefix in 0..34 {
                for piece in [
                    "",
                    "\u{e9}",
                    "\u{20ac}",
                    "\u{1f600}",
                    r"é",
                    r"A",
                    r"\n",
                    r"😀",
                    "\u{7f}",
                ] {
                    for suffix in [0, 1, 17] {
                        let literal = format!(r#""{}{piece}{}""#, "a".repeat(prefix), "b".repeat(suffix));
                        let expected: String = serde_json::from_str(&literal).unwrap();
                        let json = format!("{{{literal}: [{literal}]}}");
                        let v = parse.python_parse(py, json.as_bytes()).unwrap();
                        let dict = v.cast::<pyo3::types::PyDict>().unwrap();
                        let (key, value) = dict.iter().next().unwrap();
                        assert_py_str(&key, &expected);
                        assert_py_str(&value.get_item(0).unwrap(), &expected);
                    }
                }
            }
        }
        jiter::cache_clear();
    });
}

/// Indented JSON takes a different way through the parser, to the same objects.
#[test]
fn test_python_parse_indented() {
    let _guard = cache_lock();
    let pretty = "{\n    \"a\": [\n        1,\n        2.5,\n        \"x\"\n    ],\n    \"b\": {\n        \"c\": null,\n        \"a\": true\n    }\n}\n";
    let compact: String = pretty.split_whitespace().collect();
    Python::attach(|py| {
        for catch_duplicate_keys in [false, true] {
            let parse = PythonParse {
                catch_duplicate_keys,
                ..Default::default()
            };
            let from_pretty = parse.python_parse(py, pretty.as_bytes()).unwrap();
            let from_compact = parse.python_parse(py, compact.as_bytes()).unwrap();
            assert!(from_pretty.eq(&from_compact).unwrap());
            assert_eq!(
                from_pretty.repr().unwrap().to_string(),
                "{'a': [1, 2.5, 'x'], 'b': {'c': None, 'a': True}}"
            );
        }
        let error = PythonParse::default()
            .python_parse(py, b"[\n    1,\n    x\n]")
            .unwrap_err();
        assert_eq!(error.index, 13);
    });
}
