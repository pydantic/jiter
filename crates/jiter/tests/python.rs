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
fn duplicate_key_retains_decoded_text() {
    Python::attach(|py| {
        let parse = PythonParse {
            catch_duplicate_keys: true,
            cache_mode: StringCacheMode::None,
            ..PythonParse::default()
        };
        let data = br#"{"a\n\"\\ud800":1,"a\n\"\u005cud800":2}"#;
        let err = parse.python_parse(py, data).unwrap_err();
        assert_eq!(
            err.error_type,
            jiter::JsonErrorType::DuplicateKey("a\n\"\\ud800".to_owned())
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

/// [`CustomFormat`] against Python's `json.dumps`, which is what it has to match for a caller that
/// implements `json.dumps` with it.
mod custom_format_matches_json_dumps {
    use std::borrow::Cow;
    use std::sync::Arc;

    use pyo3::prelude::*;
    use pyo3::types::{PyDict, PyTuple};

    use jiter::{AsciiFormat, CompactFormat, CustomFormat, JsonFormat, JsonValue, JsonWriter, PrettyFormat};

    /// SplitMix64, the cases have to be the same on every run.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % n as u64).unwrap()
        }

        fn pick<T: Copy>(&mut self, options: &[T]) -> T {
            options[self.below(options.len())]
        }

        /// A string with the characters that are written in a way of their own, and of every
        /// length in UTF-8.
        fn string(&mut self) -> String {
            // the ends of each range of code points which UTF-8 or the escaping treats alike
            const CODE_POINTS: [u32; 22] = [
                0x00, 0x08, 0x09, 0x0a, 0x0c, 0x0d, 0x1f, 0x20, 0x22, 0x5b, 0x5c, 0x7b, 0x7e, 0x7f, 0x80, 0xe9, 0x7ff,
                0x800, 0xd7ff, 0xffff, 0x1_0000, 0x10_ffff,
            ];
            let len = self.pick(&[0, 1, 2, 3, 5, 8, 9, 17, 40, 300]);
            (0..len)
                .map(|_| {
                    if self.below(3) == 0 {
                        char::from_u32(self.pick(&CODE_POINTS)).unwrap()
                    } else {
                        char::from(b'a' + u8::try_from(self.below(26)).unwrap())
                    }
                })
                .collect()
        }

        /// A value whose numbers Python and jiter write the same way.
        fn value(&mut self, depth: usize) -> JsonValue<'static> {
            let kinds = if depth < 4 { 8 } else { 6 };
            match self.below(kinds) {
                0 => JsonValue::Null,
                1 => JsonValue::Bool(self.below(2) == 0),
                2 => JsonValue::Int(self.pick(&[0, 7, -1, 1234, -98_765_432, i64::MAX, i64::MIN])),
                3 => JsonValue::Float(self.pick(&[0.5, -1.25, 1.0, 3.75, -100.0, 0.1])),
                4 | 5 => JsonValue::Str(Cow::Owned(self.string())),
                6 => {
                    let len = self.pick(&[0, 0, 1, 2, 5]);
                    JsonValue::Array(Arc::new((0..len).map(|_| self.value(depth + 1)).collect()))
                }
                _ => {
                    let len = self.pick(&[0, 0, 1, 2, 5]);
                    // a `dict` holds a key once, so each key is made different from the others
                    let members = (0..len).map(|index| {
                        let key = if index == 0 {
                            self.string()
                        } else {
                            format!("{index}{}", self.string())
                        };
                        (Cow::Owned(key), self.value(depth + 1))
                    });
                    JsonValue::Object(Arc::new(members.collect()))
                }
            }
        }
    }

    /// Write `value` with `end_array` and `end_object`, which have to find out for themselves
    /// whether a container is empty, where `JsonValue::write_json` tells the writer.
    fn write_detecting<F: JsonFormat>(value: &JsonValue, writer: &mut JsonWriter<F>) {
        match value {
            JsonValue::Array(array) => {
                writer.start_array().unwrap();
                for item in array.iter() {
                    write_detecting(item, writer);
                }
                writer.end_array().unwrap();
            }
            JsonValue::Object(object) => {
                writer.start_object().unwrap();
                for (key, item) in object.iter() {
                    writer.write_key(key).unwrap();
                    write_detecting(item, writer);
                }
                writer.end_object().unwrap();
            }
            scalar => scalar.write_json(writer).unwrap(),
        }
    }

    #[test]
    fn random_values_and_arguments() {
        const ITEM_SEPARATORS: [&str; 8] = [",", ", ", ";", "", " ,  ", "é", "=>", "]["];
        const KEY_SEPARATORS: [&str; 6] = [":", ": ", "=", "", " => ", "€"];
        const INDENTS: [Option<&str>; 7] = [None, None, Some(""), Some(" "), Some("    "), Some("\t"), Some("-é-")];
        // longer than one write of indentation holds, once it is nested
        let long_indent = " ".repeat(20);

        Python::attach(|py| {
            let dumps = py.import("json").unwrap().getattr("dumps").unwrap();
            let mut rng = Rng(1);
            for case in 0..3000 {
                let value = rng.value(0);
                // one case in four has the separators of the compact and pretty formats
                let (item, key) = match rng.below(8) {
                    0 => (",", ":"),
                    1 => (",", ": "),
                    _ => (rng.pick(&ITEM_SEPARATORS), rng.pick(&KEY_SEPARATORS)),
                };
                let indent = if case % 50 == 0 {
                    Some(long_indent.as_str())
                } else {
                    rng.pick(&INDENTS)
                };
                let ensure_ascii = rng.below(2) == 0;

                let kwargs = PyDict::new(py);
                kwargs.set_item("ensure_ascii", ensure_ascii).unwrap();
                kwargs.set_item("indent", indent).unwrap();
                kwargs
                    .set_item("separators", PyTuple::new(py, [item, key]).unwrap())
                    .unwrap();
                let python_value = value.clone().into_pyobject(py).unwrap();
                let expected: String = dumps.call((python_value,), Some(&kwargs)).unwrap().extract().unwrap();

                let mut format = CustomFormat::new()
                    .separators(item, key)
                    .ensure_ascii(ensure_ascii)
                    .escape_delete(true);
                if let Some(indent) = indent {
                    format = format.indent(indent);
                }
                let context = format!("case {case}: {format:?}");

                let mut json = b"prefix".to_vec();
                let mut writer = JsonWriter::with_format(&mut json, format);
                value.write_json(&mut writer).unwrap();
                writer.finish();
                assert_eq!(std::str::from_utf8(&json[6..]).unwrap(), expected, "{context}");

                // the layouts of the other formats, which an `AsciiFormat` can wrap
                if ensure_ascii && (item, key, indent) == (",", ":", None) {
                    let mut json = Vec::new();
                    let format = AsciiFormat::new(CompactFormat).escape_delete(true);
                    let mut writer = JsonWriter::with_format(&mut json, format);
                    write_detecting(&value, &mut writer);
                    writer.finish();
                    assert_eq!(std::str::from_utf8(&json).unwrap(), expected, "compact, {context}");
                }
                if let Some(indent) = indent
                    && ensure_ascii
                    && (item, key) == (",", ": ")
                    && indent.bytes().all(|byte| byte == b' ')
                {
                    let mut json = Vec::new();
                    let format = AsciiFormat::new(PrettyFormat::new(indent.len())).escape_delete(true);
                    let mut writer = JsonWriter::with_format(&mut json, format);
                    write_detecting(&value, &mut writer);
                    writer.finish();
                    assert_eq!(std::str::from_utf8(&json).unwrap(), expected, "pretty, {context}");
                }

                // an item separator that ends in a bracket is the one that cannot be told from a
                // container with nothing in it
                if !item.ends_with('[') {
                    let mut json = Vec::new();
                    let mut writer = JsonWriter::with_format(&mut json, format);
                    write_detecting(&value, &mut writer);
                    writer.finish();
                    assert_eq!(std::str::from_utf8(&json).unwrap(), expected, "detecting, {context}");
                }
            }
        });
    }
}
