//! [`JsonWriter`] is checked against serde_json, whose output it is meant to match byte for byte.
use std::collections::TryReserveError;
use std::convert::Infallible;

use jiter::{AsciiFormat, CompactFormat, CustomFormat, JsonValue, JsonWriter, PrettyFormat};

/// What a closure given to [`write`] returns: nothing, or the result of the one value it wrote.
trait Written {
    fn check(self);
}

impl Written for () {
    fn check(self) {}
}

impl Written for Result<(), TryReserveError> {
    fn check(self) {
        self.unwrap();
    }
}

fn write<W: Written>(f: impl FnOnce(&mut JsonWriter) -> W) -> String {
    let mut json = Vec::new();
    let mut writer = JsonWriter::new(&mut json);
    f(&mut writer).check();
    writer.finish();
    String::from_utf8(json).unwrap()
}

/// SplitMix64, the random cases have to be the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

#[test]
#[allow(clippy::redundant_closure_for_method_calls)] // the method path is not general enough
fn literals() {
    assert_eq!(write(|w| w.write_null()), "null");
    assert_eq!(write(|w| w.write_bool(true)), "true");
    assert_eq!(write(|w| w.write_bool(false)), "false");
}

#[test]
fn containers() {
    assert_eq!(
        write(|w| {
            w.start_array().unwrap();
            w.end_array().unwrap();
        }),
        "[]"
    );
    assert_eq!(
        write(|w| {
            w.start_object().unwrap();
            w.end_object().unwrap();
        }),
        "{}"
    );
    let json = write(|w| {
        w.start_object().unwrap();
        w.write_key("a").unwrap();
        w.start_array().unwrap();
        w.write_u64(1).unwrap();
        w.start_array().unwrap();
        w.end_array().unwrap();
        w.start_object().unwrap();
        w.end_object().unwrap();
        w.write_null().unwrap();
        w.end_array().unwrap();
        w.write_key("b").unwrap();
        w.start_object().unwrap();
        w.write_key("c").unwrap();
        w.write_str("d").unwrap();
        w.end_object().unwrap();
        w.write_key_u64(7).unwrap();
        w.write_bool(true).unwrap();
        w.write_key_i64(-7).unwrap();
        w.write_raw("1e999").unwrap();
        w.end_object().unwrap();
    });
    assert_eq!(json, r#"{"a":[1,[],{},null],"b":{"c":"d"},"7":true,"-7":1e999}"#);
}

#[test]
fn containers_of_known_size() {
    let json = write(|w| {
        w.start_array().unwrap();
        w.start_array().unwrap();
        w.end_array_of(true).unwrap();
        w.start_object().unwrap();
        w.end_object_of(true).unwrap();
        w.start_object().unwrap();
        w.write_key("a").unwrap();
        w.write_i64(-1).unwrap();
        w.end_object_of(false).unwrap();
        w.end_array_of(false).unwrap();
    });
    assert_eq!(json, r#"[[],{},{"a":-1}]"#);
}

#[test]
fn appends_to_the_vec() {
    let mut json = b"data: ".to_vec();
    let mut writer = JsonWriter::new(&mut json);
    writer.write_str("x").unwrap();
    writer.finish();
    assert_eq!(json, b"data: \"x\"");

    // a comma that was there before is not the writer's to remove
    let mut json = b"1,".to_vec();
    JsonWriter::new(&mut json).finish();
    assert_eq!(json, b"1,");

    let mut json = b"1,".to_vec();
    let mut writer = JsonWriter::new(&mut json);
    writer.write_u64(2).unwrap();
    writer.finish();
    assert_eq!(json, b"1,2");
}

#[test]
fn a_writer_for_each_value() {
    let long = "x".repeat(200);
    for spare in [0, 1, 63, 64, 65, 200, 2000] {
        for before in [0, 5, 100] {
            let mut json = Vec::with_capacity(before + spare);
            json.resize(before, b' ');
            let mut expected = json.clone();
            for value in ["", "short", long.as_str()] {
                let mut writer = JsonWriter::new(&mut json);
                writer.write_str(value).unwrap();
                writer.finish();
                let mut writer = JsonWriter::new(&mut json);
                writer.write_i64(i64::MIN).unwrap();
                writer.finish();
                JsonWriter::new(&mut json).finish();
                expected.extend_from_slice(format!("\"{value}\"{}", i64::MIN).as_bytes());
                assert_eq!(json, expected, "spare={spare} before={before}");
            }
        }
    }
}

#[test]
fn reuses_capacity() {
    let mut json = Vec::with_capacity(4096);
    let pointer = json.as_ptr();
    for _ in 0..3 {
        json.clear();
        let mut writer = JsonWriter::new(&mut json);
        writer.write_str(&"x".repeat(2000)).unwrap();
        writer.finish();
        assert_eq!(json.len(), 2002);
        assert_eq!(json.as_ptr(), pointer);
    }
}

fn check_str(value: &str) {
    let expected = serde_json::to_string(value).unwrap();
    assert_eq!(write(|w| w.write_str(value)), expected, "{value:?}");
    assert_eq!(write(|w| w.write_key(value)), format!("{expected}:"), "key {value:?}");
    // after other output, so that the string starts at a different offset
    let json = write(|w| {
        w.start_array().unwrap();
        w.write_str(value).unwrap();
        w.write_str(value).unwrap();
        w.end_array().unwrap();
    });
    assert_eq!(json, format!("[{expected},{expected}]"), "{value:?}");
}

#[test]
fn every_single_character() {
    for c in (0..0x300).filter_map(char::from_u32) {
        check_str(&c.to_string());
    }
    check_str("");
    check_str("\u{2028}\u{2029}\u{ffff}\u{10ffff}");
}

/// A character to escape, or of more than one byte, at every position of strings of every length
/// which takes a different path through the writer.
#[test]
fn escapes_at_every_position() {
    let plain: String = ('a'..='z').chain('A'..='Z').chain('0'..='9').cycle().take(80).collect();
    for len in 0..80 {
        check_str(&plain[..len]);
        for special in ["\"", "\\", "\n", "\0", "\u{1f}", "\u{7f}", "é", "€", "🚀"] {
            for at in 0..=len {
                let mut value = plain[..len].to_owned();
                value.insert_str(at, special);
                check_str(&value);
            }
        }
    }
}

#[test]
fn random_strings() {
    let alphabet = [
        'a', 'b', ' ', '"', '\\', '\n', '\t', '\u{1}', '/', 'é', '日', '🚀', '\u{7f}', '\u{80}',
    ];
    let mut rng = Rng(1);
    for _ in 0..20_000 {
        let len = rng.next() % 70;
        // mostly plain characters in some strings, mostly escapes in others
        let plain_share = rng.next() % 20;
        let value: String = (0..len)
            .map(|_| {
                if rng.next() % 20 < plain_share {
                    'x'
                } else {
                    alphabet[(rng.next() % alphabet.len() as u64) as usize]
                }
            })
            .collect();
        check_str(&value);
    }
}

#[test]
fn long_strings() {
    let mut rng = Rng(2);
    for len in [1000, 4096, 100_000] {
        let mut value = "the quick brown fox ".repeat(len / 20);
        check_str(&value);
        for _ in 0..50 {
            let at = (rng.next() % value.len() as u64) as usize;
            value.insert(at, '\n');
        }
        check_str(&value);
    }
    // nothing but escapes, each six times its size
    check_str(&"\u{1}".repeat(10_000));
}

#[test]
fn strings_longer_than_a_step() {
    // a `Vec` is made longer by at most 8192 bytes at a time, and a string longer than that is
    // written a step at a time
    for len in [8191, 8192, 8193, 8200, 16383, 16384, 16385, 24581, 70_000] {
        let plain = "x".repeat(len);
        check_str(&plain);
        for at in [
            0,
            1,
            15,
            16,
            8175,
            8176,
            8190,
            8191,
            8192,
            8193,
            16384,
            len - 17,
            len - 16,
            len - 1,
        ] {
            if at < len {
                let mut value = plain.clone();
                value.replace_range(at..=at, "\n");
                check_str(&value);
            }
        }
        // into a `Vec` that has the room, with other output before it or not
        for before in [0, 100, 9000] {
            let mut json = Vec::with_capacity(before + len + 100);
            json.resize(before, b' ');
            let mut writer = JsonWriter::new(&mut json);
            writer.write_str(&plain).unwrap();
            writer.finish();
            assert_eq!(json.len(), before + len + 2);
            assert_eq!(&json[before..], format!("\"{plain}\"").as_bytes());
        }
    }
}

#[test]
fn capacity_for_the_json_is_enough() {
    let long = "x".repeat(20_000);
    for count in [0, 1, 10, 1000, 100_000] {
        for text in ["", "short", "new\nline", long.as_str()] {
            let write = |json: &mut Vec<u8>| {
                let mut writer = JsonWriter::new(json);
                writer.start_array().unwrap();
                for n in 0..count {
                    writer.write_u64(n).unwrap();
                }
                writer.write_str(text).unwrap();
                writer.end_array().unwrap();
                writer.finish();
            };
            let mut expected = Vec::new();
            write(&mut expected);
            // 64 bytes more than the JSON, which a writer needs for what it writes ahead
            let mut json = Vec::with_capacity(expected.len() + 64);
            let pointer = json.as_ptr();
            write(&mut json);
            assert_eq!(json, expected);
            assert_eq!(json.as_ptr(), pointer, "count={count} text={}", text.len());
        }
    }
}

#[test]
fn escaped_string_at_the_end_of_the_buffer() {
    // the buffer is first 1024 bytes, then twice that
    for before in 900..2100 {
        let first = "x".repeat(before);
        for second in ["\n", "ab\"cd", "\u{1}\u{1}\u{1}\u{1}\u{1}\u{1}\u{1}", "0123456\u{1}"] {
            let json = write(|w| {
                w.start_array().unwrap();
                w.write_str(&first).unwrap();
                w.write_str(second).unwrap();
                w.end_array().unwrap();
            });
            assert_eq!(
                json,
                serde_json::to_string(&[first.as_str(), second]).unwrap(),
                "{before}"
            );
        }
    }
}

fn check_u64(value: u64) {
    let expected = value.to_string();
    assert_eq!(write(|w| w.write_u64(value)), expected);
    assert_eq!(write(|w| w.write_u128(value.into())), expected);
    assert_eq!(write(|w| w.write_key_u64(value)), format!("\"{expected}\":"));
}

fn check_i64(value: i64) {
    let expected = value.to_string();
    assert_eq!(write(|w| w.write_i64(value)), expected);
    assert_eq!(write(|w| w.write_i128(value.into())), expected);
    assert_eq!(write(|w| w.write_key_i64(value)), format!("\"{expected}\":"));
}

#[test]
fn integers() {
    for value in 0..200_000 {
        check_u64(value);
    }
    for exponent in 0..20 {
        let power = 10u64.pow(exponent);
        for value in [
            power - 1,
            power,
            power + 1,
            power.wrapping_mul(9),
            power.wrapping_mul(18),
        ] {
            check_u64(value);
            check_i64(value as i64);
            check_i64((value as i64).wrapping_neg());
        }
    }
    for value in [u64::MAX, u64::MAX - 1, 1 << 63, (1 << 63) - 1] {
        check_u64(value);
    }
    for value in [i64::MIN, i64::MIN + 1, i64::MAX, -1, 0] {
        check_i64(value);
    }
}

#[test]
fn random_integers() {
    let mut rng = Rng(3);
    for _ in 0..200_000 {
        // of every length
        let value = rng.next() >> (rng.next() % 64);
        check_u64(value);
        check_i64(value as i64);
        check_i64((value as i64).wrapping_neg());
    }
}

#[test]
fn wide_integers() {
    for value in [u128::MAX, u128::from(u64::MAX) + 1, 0] {
        assert_eq!(write(|w| w.write_u128(value)), value.to_string());
    }
    for value in [i128::MIN, i128::MAX, i128::from(i64::MIN) - 1, i128::from(i64::MAX) + 1] {
        assert_eq!(write(|w| w.write_i128(value)), value.to_string());
    }
}

fn check_f64(value: f64) {
    let expected = serde_json::to_string(&value).unwrap();
    assert_eq!(write(|w| w.write_f64(value)), expected, "{value:e}");
    if value.is_finite() {
        let parsed: f64 = expected.parse().unwrap();
        assert_eq!(parsed.to_bits(), value.to_bits(), "{value:e}");
    }
}

fn check_f32(value: f32) {
    let expected = serde_json::to_string(&value).unwrap();
    assert_eq!(write(|w| w.write_f32(value)), expected, "{value:e}");
    if value.is_finite() {
        let parsed: f32 = expected.parse().unwrap();
        assert_eq!(parsed.to_bits(), value.to_bits(), "{value:e}");
    }
}

#[test]
fn floats() {
    let two_53 = 9_007_199_254_740_992.0;
    let values = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.1,
        0.5,
        1.5,
        -2.5,
        12.34,
        100.0,
        1e15,
        1e16,
        1e17,
        1e21,
        1e22,
        1e-5,
        1e-7,
        123_456_789.0,
        999_999_999_999_999.0,
        9_999_999_999_999_998.0,
        two_53 - 1.0,
        two_53,
        two_53 + 2.0,
        -two_53 + 1.0,
        -two_53,
        9.223_372_036_854_776e18,
        -9.223_372_036_854_776e18,
        1.844_674_407_370_955_2e19,
        f64::MAX,
        f64::MIN,
        f64::MIN_POSITIVE,
        f64::EPSILON,
        5e-324,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ];
    for value in values {
        check_f64(value);
        check_f32(value as f32);
    }
    let two_24 = 16_777_216.0;
    for value in [
        two_24 - 1.0,
        two_24,
        two_24 + 2.0,
        -two_24,
        3e10,
        1e10,
        f32::MAX,
        f32::MIN_POSITIVE,
        1e-45,
    ] {
        check_f32(value);
    }
    assert_eq!(write(|w| w.write_f64(f64::NAN)), "null");
    assert_eq!(write(|w| w.write_f64(-0.0)), "-0.0");
    assert_eq!(write(|w| w.write_f64(3.0)), "3.0");
}

/// Floats with few digits after the point are not written by the general algorithm, nor are the
/// floats on either side of one, which are as close as a float can be to having few digits.
#[test]
fn short_decimal_floats() {
    fn check_around(value: f64) {
        for bits in value.to_bits().saturating_sub(2)..=value.to_bits() + 2 {
            check_f64(f64::from_bits(bits));
            check_f64(-f64::from_bits(bits));
        }
    }

    for text in [
        "0.1",
        "0.3",
        "0.5",
        "1.5",
        "0.00001",
        "0.000011",
        "0.00001234",
        "0.0000099",
        "0.00000999",
        "0.000009999999",
        "0.00000001",
        "0.000000015",
        "0.99999999",
        "0.999999999",
        "0.12345678",
        "0.123456789",
        "1.00000001",
        "1.000000001",
        "9999.5",
        "9999.99999999",
        "10000.5",
        "10000.00000001",
        "9999999.5",
        "9999999.99999999",
        "9999999.999999999",
        "10000000.5",
        "10000000.25",
        "12345678.5",
        "123456.789",
        "4503599627370496.5",
        "9007199254740993",
        "1e22",
        "1.7976931348623157e308",
        "2.2250738585072014e-308",
    ] {
        check_around(text.parse().unwrap());
    }
    check_f64(0.1 + 0.2);
    check_f64(1.0 / 3.0);
    check_f64(f64::MIN_POSITIVE);
    check_f64(5e-324);

    let mut rng = Rng(11);
    for _ in 0..100_000 {
        let digits = rng.next() % 17 + 1;
        let number = rng.next() % 10u64.pow(digits as u32);
        let places = rng.next() % 12;
        check_around(format!("{number}e-{places}").parse().unwrap());
    }
}

#[test]
fn integral_floats() {
    for value in -2000..2000 {
        check_f64(f64::from(value));
        check_f32(value as f32);
        check_f64(f64::from(value) + 0.5);
    }
    for exponent in 0..64 {
        for offset in [-1i64, 0, 1] {
            let value = (1i64 << exponent).wrapping_add(offset);
            check_f64(value as f64);
            check_f64(-(value as f64));
            check_f32(value as f32);
            check_f32(-(value as f32));
        }
    }
}

#[test]
fn random_floats() {
    let mut rng = Rng(4);
    for _ in 0..200_000 {
        let bits = rng.next();
        check_f64(f64::from_bits(bits));
        check_f32(f32::from_bits(bits as u32));
        // integers, and numbers of a few decimal places
        let integer = (bits >> (bits % 64)) as i64;
        check_f64(integer as f64);
        check_f32(integer as f32);
        check_f64((integer % 1_000_000) as f64 / 100.0);
    }
}

fn check_value(json: &str) {
    let value = JsonValue::parse(json.as_bytes(), true).unwrap();
    let written = value.to_json();
    let expected: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(String::from_utf8(written.clone()).unwrap(), expected.to_string());
    assert_eq!(JsonValue::parse(&written, true).unwrap(), value);
    let pretty = value.to_json_pretty(2);
    assert_eq!(
        String::from_utf8(pretty.clone()).unwrap(),
        serde_json::to_string_pretty(&expected).unwrap()
    );
    assert_eq!(JsonValue::parse(&pretty, true).unwrap(), value);
}

#[test]
fn json_value() {
    check_value("null");
    check_value("[]");
    check_value("{}");
    check_value("[[], {}, [[]], [{}], {\"a\": {}}]");
    check_value(r#"{"a": 1, "b": [true, false, null], "c": {"d": "e\n\"f\""}, "g": -12, "h": "日本"}"#);
    check_value("[123456789012345678901234567890, -123456789012345678901234567890]");
    assert_eq!(
        JsonValue::parse(b"[1.5, 2.0, 1e3]", false).unwrap().to_json(),
        b"[1.5,2.0,1000.0]"
    );
    assert_eq!(
        JsonValue::parse(b"[NaN, Infinity, -Infinity]", true).unwrap().to_json(),
        b"[null,null,null]"
    );
    assert_eq!(JsonValue::Float(f64::NAN).to_json(), b"null");
    assert_eq!(JsonValue::Float(f64::NEG_INFINITY).to_json(), b"null");
}

#[test]
fn json_value_documents() {
    for name in [
        "pass1",
        "pass2",
        "medium_response",
        "sentence",
        "unicode",
        "string_array",
        "x100",
        "true_object",
    ] {
        let json = std::fs::read(format!("./benches/{name}.json")).unwrap();
        let value = JsonValue::parse(&json, false).unwrap();
        let written = value.to_json();
        assert_eq!(JsonValue::parse(&written, false).unwrap(), value, "{name}");
        for indent in [0, 2, 7] {
            let pretty = value.to_json_pretty(indent);
            assert_eq!(JsonValue::parse(&pretty, false).unwrap(), value, "{name}");
        }
    }
}

#[test]
fn pretty_indent_too_large_to_allocate() {
    for indent in [usize::MAX, usize::MAX - 1, usize::MAX / 2 + 1] {
        let mut json = b"prefix".to_vec();
        let mut writer = JsonWriter::pretty(&mut json, indent);
        let error: TryReserveError = writer.start_array().unwrap_err();
        assert_eq!(error.to_string(), TOO_LARGE, "indent {indent}");
        writer.finish();
        assert!(json.starts_with(b"prefix"), "indent {indent}");
    }
}

/// What a `Vec` says when it is asked for more than it can ever hold.
const TOO_LARGE: &str = "memory allocation failed because the computed capacity exceeded the collection's maximum";

#[test]
fn json_value_too_large_to_allocate() {
    let value = JsonValue::parse(b"[[1]]", false).unwrap();
    let mut json = Vec::new();
    let mut writer = JsonWriter::pretty(&mut json, usize::MAX);
    let error = value.write_json(&mut writer).unwrap_err();
    assert_eq!(error.to_string(), TOO_LARGE);

    let panic = std::panic::catch_unwind(|| value.to_json_pretty(usize::MAX)).unwrap_err();
    assert_eq!(
        panic.downcast_ref::<String>().unwrap(),
        &format!("cannot allocate the memory for the JSON: {TOO_LARGE}")
    );
}

fn write_pretty<W: Written>(indent: usize, f: impl FnOnce(&mut JsonWriter<PrettyFormat>) -> W) -> String {
    let mut json = b"prefix".to_vec();
    let mut writer = JsonWriter::pretty(&mut json, indent);
    f(&mut writer).check();
    writer.finish();
    String::from_utf8(json)
        .unwrap()
        .strip_prefix("prefix")
        .unwrap()
        .to_owned()
}

#[test]
#[allow(clippy::redundant_closure_for_method_calls)] // the method path is not general enough
fn pretty_scalars() {
    assert_eq!(write_pretty(2, |_| ()), "");
    assert_eq!(write_pretty(2, |w| w.write_null()), "null");
    assert_eq!(write_pretty(2, |w| w.write_bool(false)), "false");
    assert_eq!(write_pretty(2, |w| w.write_u64(0)), "0");
    assert_eq!(write_pretty(2, |w| w.write_i64(-12)), "-12");
    assert_eq!(write_pretty(2, |w| w.write_f64(1.0)), "1.0");
    assert_eq!(write_pretty(2, |w| w.write_f32(f32::NAN)), "null");
    assert_eq!(write_pretty(2, |w| w.write_str("a,\n")), r#""a,\n""#);
    assert_eq!(write_pretty(2, |w| w.write_raw("[1,2]")), "[1,2]");
    assert_eq!(write_pretty(2, |w| w.write_u128(u128::MAX)), u128::MAX.to_string());
}

#[test]
fn pretty_containers() {
    for indent in [0, 1, 2, 4, 40] {
        let pad = " ".repeat(indent);
        assert_eq!(
            write_pretty(indent, |w| {
                w.start_array().unwrap();
                w.end_array().unwrap();
            }),
            "[]"
        );
        assert_eq!(
            write_pretty(indent, |w| {
                w.start_object().unwrap();
                w.end_object_of(true).unwrap();
            }),
            "{}"
        );
        let json = write_pretty(indent, |w| {
            w.start_object().unwrap();
            w.write_key("a").unwrap();
            w.start_array().unwrap();
            w.write_u64(1).unwrap();
            w.start_array().unwrap();
            w.end_array().unwrap();
            w.start_object().unwrap();
            w.end_object().unwrap();
            w.write_str(",").unwrap();
            w.end_array_of(false).unwrap();
            w.write_key_u64(7).unwrap();
            w.write_null().unwrap();
            w.write_key_i64(-7).unwrap();
            w.start_object().unwrap();
            w.write_key("b").unwrap();
            w.write_raw("{\"raw\":1}").unwrap();
            w.end_object().unwrap();
            w.end_object().unwrap();
        });
        let expected = [
            "{",
            "_\"a\": [",
            "__1,",
            "__[],",
            "__{},",
            "__\",\"",
            "_],",
            "_\"7\": null,",
            "_\"-7\": {",
            "__\"b\": {\"raw\":1}",
            "_}",
            "}",
        ]
        .join("\n")
        .replace('_', &pad);
        assert_eq!(json, expected, "indent {indent}");
    }
}

/// A buffer of another type than `Vec<u8>`, which starts small and counts how often it grows.
#[derive(Debug, Default)]
struct Counted {
    bytes: Vec<u8>,
    grown: usize,
}

impl std::ops::Deref for Counted {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::ops::DerefMut for Counted {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl jiter::JsonBuffer for Counted {
    type Error = Infallible;

    const MIN_LEN: usize = 16;

    fn extend_zeroed(&mut self, len: usize) -> Result<(), Infallible> {
        assert!(len > self.bytes.len());
        self.grown += 1;
        self.bytes.resize(len, 0);
        Ok(())
    }

    fn truncate(&mut self, len: usize) {
        assert!(len <= self.bytes.len());
        self.bytes.truncate(len);
    }
}

#[test]
fn another_buffer() {
    let mut buf = Counted::default();
    let mut writer = JsonWriter::new(&mut buf);
    writer.start_array().unwrap();
    writer.write_u64(1).unwrap();
    writer.end_array().unwrap();
    writer.finish();
    assert_eq!(buf.bytes, b"[1]");
    // from nothing to `MIN_LEN`, which holds this
    assert_eq!(buf.grown, 1);

    let mut buf = Counted::default();
    let mut writer = JsonWriter::pretty(&mut buf, 2);
    writer.start_object().unwrap();
    writer.write_key("text").unwrap();
    writer.write_str(&"a\n".repeat(100)).unwrap();
    writer.write_key("numbers").unwrap();
    writer.start_array().unwrap();
    for n in 0..100 {
        writer.write_f64(f64::from(n) / 4.0).unwrap();
    }
    writer.end_array().unwrap();
    writer.end_object().unwrap();
    writer.finish();
    let value: serde_json::Value = serde_json::from_slice(&buf.bytes).unwrap();
    assert_eq!(value["text"], "a\n".repeat(100));
    assert_eq!(value["numbers"][99], 24.75);
    assert_eq!(buf.bytes, serde_json::to_vec_pretty(&value).unwrap());
    assert!(buf.grown > 1);
}

#[test]
fn raw_ascii() {
    let json = write(|w| {
        w.start_array().unwrap();
        w.write_raw_ascii(br#""2024-01-02""#).unwrap();
        w.write_raw_ascii(b"1").unwrap();
        w.write_raw_ascii(br#"{"a": [1,  2]}"#).unwrap();
        w.end_array().unwrap();
    });
    assert_eq!(json, r#"["2024-01-02",1,{"a": [1,  2]}]"#);
    let pretty = write_pretty(2, |w| {
        w.start_object().unwrap();
        w.write_key("a").unwrap();
        w.write_raw_ascii(br#""x""#).unwrap();
        w.end_object().unwrap();
    });
    assert_eq!(pretty, "{\n  \"a\": \"x\"\n}");
}

/// A byte that is not ASCII is found wherever it is: in a value shorter than a chunk of eight
/// bytes, in the first chunk, in one in the middle and in the bytes after the last.
#[test]
fn raw_ascii_not_ascii() {
    for len in [1, 4, 7, 8, 9, 15, 16, 17, 31, 40] {
        for at in 0..len {
            let mut json = vec![b'1'; len];
            json[at] = 0x80;
            let caught = std::panic::catch_unwind(|| write(|w| w.write_raw_ascii(&json)));
            let message = *caught.unwrap_err().downcast::<&str>().unwrap();
            assert_eq!(
                message, "`write_raw_ascii` was given a byte that is not ASCII",
                "{len} {at}"
            );
        }
        let json = vec![b'1'; len];
        assert_eq!(write(|w| w.write_raw_ascii(&json)), "1".repeat(len));
    }
    // and however many there are: none hides another
    for json in [
        vec![0x80; 2],
        vec![0x80; 7],
        vec![0x80; 16],
        [vec![0x80; 16], vec![b'1'; 8]].concat(),
        [vec![0x80; 16], vec![b'1'; 3]].concat(),
        [vec![b'1'; 8], vec![0x80; 16], vec![b'1'; 9]].concat(),
    ] {
        let caught = std::panic::catch_unwind(|| write(|w| w.write_raw_ascii(&json)));
        // by the writer, and not when what it wrote turns out not to be UTF-8
        let message = *caught.unwrap_err().downcast::<&str>().unwrap();
        assert_eq!(
            message, "`write_raw_ascii` was given a byte that is not ASCII",
            "{json:?}"
        );
    }
}

#[test]
fn float_keys() {
    let json = write(|w| {
        w.start_object().unwrap();
        for key in [1.5, -0.25, 2.0, 0.1 + 0.2, 1e300, -0.0, f64::NAN, f64::INFINITY] {
            w.write_key_f64(key).unwrap();
            w.write_null().unwrap();
        }
        w.end_object().unwrap();
    });
    assert_eq!(
        json,
        r#"{"1.5":null,"-0.25":null,"2.0":null,"0.30000000000000004":null,"1e+300":null,"-0.0":null,"null":null,"null":null}"#
    );
    let pretty = write_pretty(1, |w| {
        w.start_object().unwrap();
        w.write_key_f64(1.5).unwrap();
        w.write_f64(1.5).unwrap();
        w.end_object().unwrap();
    });
    assert_eq!(pretty, "{\n \"1.5\": 1.5\n}");
}

#[test]
fn integers_by_digit_count() {
    // each digit count, either side of each power of ten, as a value and as a key
    let mut values = vec![0u64, u64::MAX];
    for exponent in 0..=19 {
        let power = 10u64.pow(exponent);
        values.extend([power - 1, power, power + 1, power.saturating_mul(5), power / 2 * 3 + 1]);
    }
    values.extend((0..=10_100).chain(99_990..100_010).chain(99_999_990..100_000_010));
    for value in values {
        assert_eq!(write(|w| w.write_u64(value)), value.to_string());
        assert_eq!(write(|w| w.write_key_u64(value)), format!("\"{value}\":"));
        if let Ok(signed) = i64::try_from(value) {
            assert_eq!(write(|w| w.write_i64(-signed)), (-signed).to_string());
        }
        #[allow(clippy::cast_precision_loss)]
        let float = value as f64;
        if float < 1e15 {
            assert_eq!(write(|w| w.write_f64(float)), serde_json::to_string(&float).unwrap());
        }
    }
}

/// A buffer that cannot be made longer than `limit`, which fails with an `E`.
struct Limited<E> {
    bytes: Vec<u8>,
    limit: usize,
    error: std::marker::PhantomData<E>,
}

/// The most a write stores beyond the JSON it keeps, which is how far below its limit a buffer
/// can be when a write to it fails, for a format whose separators and indentation are short.
const ROOM_AHEAD: usize = 64;

/// What a [`Limited`] buffer that is full fails with.
trait Fail {
    fn full() -> Self;
}

#[derive(Debug, PartialEq)]
struct Full;

impl Fail for Full {
    fn full() -> Self {
        Self
    }
}

/// An error that has a destructor, as the Python package's has.
impl Fail for String {
    fn full() -> Self {
        "full".to_owned()
    }
}

impl<E> std::ops::Deref for Limited<E> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl<E> std::ops::DerefMut for Limited<E> {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl<E: Fail> jiter::JsonBuffer for Limited<E> {
    type Error = E;

    const MIN_LEN: usize = 1;

    const ROOM: usize = 1;

    fn extend_zeroed(&mut self, len: usize) -> Result<(), E> {
        assert!(len > self.bytes.len());
        if len > self.limit {
            return Err(E::full());
        }
        self.bytes.resize(len, 0);
        Ok(())
    }

    fn truncate(&mut self, len: usize) {
        self.bytes.truncate(len);
    }

    fn capacity(&self) -> usize {
        self.limit
    }
}

/// One of every kind of value, with strings and indentation that take each path of the writer.
fn write_everything<F: jiter::JsonFormat, B: jiter::JsonBuffer>(w: &mut JsonWriter<F, B>) -> Result<(), B::Error> {
    w.start_object()?;
    w.write_key("null")?;
    w.write_null()?;
    w.write_key("bools")?;
    w.start_array()?;
    w.write_bool(true)?;
    w.write_bool(false)?;
    w.end_array()?;
    w.write_key("ints")?;
    w.start_array()?;
    for int in [0, 7, -12_345, 123_456_789, i64::MIN] {
        w.write_i64(int)?;
    }
    w.write_u64(u64::MAX)?;
    w.write_u128(u128::MAX)?;
    w.write_i128(i128::MIN)?;
    w.end_array_of(false)?;
    w.write_key("floats")?;
    w.start_array()?;
    for float in [1.0, -2.5, 0.1 + 0.2, 1e300, f64::NAN] {
        w.write_f64(float)?;
    }
    w.write_f32(1.5)?;
    w.write_f32(0.1)?;
    w.end_array()?;
    w.write_key("strings")?;
    w.start_array()?;
    w.write_str("")?;
    w.write_str("short")?;
    w.write_str("a \"quoted\" line\n")?;
    w.write_str(&"long ".repeat(40))?;
    w.write_str(&"long\twith escapes ".repeat(20))?;
    w.write_str("é and 😀 and \x7f")?;
    w.end_array()?;
    w.write_key("raw")?;
    w.write_raw("[1,2]")?;
    w.write_key("ascii")?;
    w.write_raw_ascii(b"\"2024-01-02\"")?;
    w.write_key("keys")?;
    w.start_object()?;
    w.write_key_u64(1)?;
    w.write_null()?;
    w.write_key_i64(-2)?;
    w.write_null()?;
    w.write_key_f64(2.5)?;
    w.write_null()?;
    w.write_key_f64(f64::INFINITY)?;
    w.start_array()?;
    w.start_array()?;
    w.start_array()?;
    w.end_array()?;
    w.end_array()?;
    w.end_array()?;
    w.end_object_of(false)?;
    w.write_key("empty")?;
    w.start_object()?;
    w.end_object()?;
    w.end_object()
}

/// Write [`write_everything`] to a buffer that holds `limit` bytes.
///
/// Returns the JSON, or `None` if a write failed for the want of room.
fn write_limited<F: jiter::JsonFormat, E: Fail>(
    limit: usize,
    writer: impl FnOnce(&mut Limited<E>) -> JsonWriter<'_, F, Limited<E>>,
) -> Option<Vec<u8>> {
    let mut buf = Limited {
        bytes: b"prefix".to_vec(),
        limit,
        error: std::marker::PhantomData,
    };
    let mut writer = writer(&mut buf);
    let result = write_everything(&mut writer);
    writer.finish();
    assert!(buf.bytes.len() <= limit.max(6), "limit {limit}");
    assert!(buf.bytes.starts_with(b"prefix"), "limit {limit}");
    match result {
        Ok(()) => Some(buf.bytes.split_off(6)),
        Err(_) => None,
    }
}

#[test]
fn buffer_that_fails() {
    every_write_fails::<Full>();
}

/// The writer returns an error that has a destructor with other code than one that has none.
#[test]
fn buffer_that_fails_with_an_owned_error() {
    every_write_fails::<String>();
}

fn every_write_fails<E: Fail>() {
    let compact = write_limited::<_, E>(usize::MAX, |buf| JsonWriter::new(buf)).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&compact).unwrap();
    assert_eq!(compact, serde_json::to_vec(&value).unwrap());
    // deep enough that a line's indentation is longer than one write of it
    let pretty = write_limited::<_, E>(usize::MAX, |buf| JsonWriter::pretty(buf, 12)).unwrap();
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&pretty).unwrap(), value);

    // every write that needs room fails at some limit, and none of them panics
    let mut failed = 0;
    for limit in 0..compact.len() + 200 {
        if let Some(json) = write_limited::<_, E>(limit, |buf| JsonWriter::new(buf)) {
            assert_eq!(json, compact, "limit {limit}");
        } else {
            assert!(limit < 6 + compact.len() + ROOM_AHEAD, "limit {limit}");
            failed += 1;
        }
    }
    assert!(failed > compact.len());
    // and with no indentation, where a line break is shorter than what is written before it
    for indent in [12, 0] {
        let pretty = write_limited::<_, E>(usize::MAX, |buf| JsonWriter::pretty(buf, indent)).unwrap();
        let mut failed = 0;
        for limit in 0..pretty.len() + 200 {
            if let Some(json) = write_limited::<_, E>(limit, |buf| JsonWriter::pretty(buf, indent)) {
                assert_eq!(json, pretty, "limit {limit}");
            } else {
                assert!(limit < 6 + pretty.len() + ROOM_AHEAD, "limit {limit}");
                failed += 1;
            }
        }
        assert!(failed > pretty.len());
    }
}

/// What a [`CustomFormat`] is meant to write for `value`, worked out the slow way.
fn custom_reference(value: &JsonValue, format: &Layout, depth: usize, out: &mut String) {
    let line = |out: &mut String, depth: usize| {
        if let Some(indent) = format.indent {
            out.push('\n');
            out.push_str(&indent.repeat(depth));
        }
    };
    match value {
        JsonValue::Array(array) if !array.is_empty() => {
            out.push('[');
            for (index, item) in array.iter().enumerate() {
                if index > 0 {
                    out.push_str(format.item);
                }
                line(out, depth + 1);
                custom_reference(item, format, depth + 1, out);
            }
            line(out, depth);
            out.push(']');
        }
        JsonValue::Object(object) if !object.is_empty() => {
            out.push('{');
            for (index, (key, item)) in object.iter().enumerate() {
                if index > 0 {
                    out.push_str(format.item);
                }
                line(out, depth + 1);
                string_reference(key, format, out);
                out.push_str(format.key);
                custom_reference(item, format, depth + 1, out);
            }
            line(out, depth);
            out.push('}');
        }
        JsonValue::Str(s) => string_reference(s, format, out),
        scalar => out.push_str(std::str::from_utf8(&scalar.to_json()).unwrap()),
    }
}

fn string_reference(s: &str, format: &Layout, out: &mut String) {
    use std::fmt::Write;

    if !format.ascii {
        out.push_str(std::str::from_utf8(&JsonValue::Str(s.into()).to_json()).unwrap());
        return;
    }
    out.push('"');
    for c in s.chars() {
        if c.is_ascii() && !(c == '\x7f' && format.escape_delete) {
            let quoted = JsonValue::Str(c.to_string().into()).to_json();
            out.push_str(std::str::from_utf8(&quoted[1..quoted.len() - 1]).unwrap());
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(out, "\\u{unit:04x}").unwrap();
            }
        }
    }
    out.push('"');
}

/// The settings of a [`CustomFormat`], which keeps them to itself.
#[derive(Debug, Clone, Copy)]
struct Layout {
    item: &'static str,
    key: &'static str,
    indent: Option<&'static str>,
    ascii: bool,
    escape_delete: bool,
}

impl Layout {
    fn format(&self) -> CustomFormat<'static> {
        let format = CustomFormat::new()
            .separators(self.item, self.key)
            .ensure_ascii(self.ascii)
            .escape_delete(self.escape_delete);
        match self.indent {
            Some(indent) => format.indent(indent),
            None => format,
        }
    }

    /// What [`custom_reference`] has for `value`.
    fn reference(&self, value: &JsonValue) -> String {
        let mut out = String::new();
        custom_reference(value, self, 0, &mut out);
        out
    }

    fn write(&self, value: &JsonValue) -> String {
        let mut json = b"prefix".to_vec();
        let mut writer = JsonWriter::with_format(&mut json, self.format());
        value.write_json(&mut writer).unwrap();
        writer.finish();
        String::from_utf8(json.split_off(6)).unwrap()
    }
}

const LAYOUTS: [Layout; 9] = [
    Layout {
        item: ",",
        key: ":",
        indent: None,
        ascii: false,
        escape_delete: false,
    },
    Layout {
        item: ", ",
        key: ": ",
        indent: None,
        ascii: true,
        escape_delete: true,
    },
    Layout {
        item: ",",
        key: ": ",
        indent: Some("  "),
        ascii: false,
        escape_delete: false,
    },
    Layout {
        item: ",",
        key: ": ",
        indent: Some("\t"),
        ascii: true,
        escape_delete: false,
    },
    Layout {
        item: ";",
        key: "=",
        indent: Some(""),
        ascii: false,
        escape_delete: true,
    },
    Layout {
        item: "",
        key: "",
        indent: None,
        ascii: true,
        escape_delete: true,
    },
    Layout {
        item: "",
        key: " => ",
        indent: Some("-->"),
        ascii: false,
        escape_delete: false,
    },
    Layout {
        item: " ,é, ",
        key: "",
        indent: None,
        ascii: true,
        escape_delete: false,
    },
    Layout {
        item: ",",
        key: ":",
        indent: Some(LONG_INDENT),
        ascii: false,
        escape_delete: false,
    },
];

/// Longer than one write of indentation holds.
const LONG_INDENT: &str = "                                                 ";

#[test]
fn custom_format_documents() {
    let mut values = vec![
        JsonValue::parse(b"1", false).unwrap(),
        JsonValue::parse(b"[]", false).unwrap(),
        JsonValue::parse(b"{}", false).unwrap(),
        JsonValue::parse(br#"[[],{},[[]],{"a":{}},[{}],"[","{",[["["]]]"#, false).unwrap(),
        JsonValue::parse(
            "[\"\", \"\x7f\", \"é\", \"a\\u0000\\n\\\"\\\\ 😀 \u{ffff}\u{10000}\u{10ffff}z\"]".as_bytes(),
            false,
        )
        .unwrap(),
    ];
    for name in [
        "pass1",
        "pass2",
        "medium_response",
        "sentence",
        "unicode",
        "string_array",
    ] {
        let json = std::fs::read(format!("./benches/{name}.json")).unwrap();
        values.push(JsonValue::parse(&json, false).unwrap().into_static());
    }
    for value in &values {
        for layout in &LAYOUTS {
            let mut expected = String::new();
            custom_reference(value, layout, 0, &mut expected);
            assert_eq!(layout.write(value), expected, "{layout:?}");
        }
        // the layouts that the other formats have
        assert_eq!(LAYOUTS[0].write(value).as_bytes(), value.to_json());
        assert_eq!(LAYOUTS[2].write(value).as_bytes(), value.to_json_pretty(2));
    }
}

/// What Python's `json.dumps` writes for the same values and arguments.
#[test]
fn custom_format_like_python() {
    let value = JsonValue::parse(br#"[1,{"a":[],"b":{}}]"#, false).unwrap();
    let layout = Layout {
        item: ";",
        key: "=",
        indent: Some("\t"),
        ascii: true,
        escape_delete: true,
    };
    assert_eq!(
        layout.write(&value),
        "[\n\t1;\n\t{\n\t\t\"a\"=[];\n\t\t\"b\"={}\n\t}\n]"
    );

    let value = JsonValue::parse(br#"{"a":[1,2]}"#, false).unwrap();
    let python = Layout {
        item: ", ",
        key: ": ",
        indent: None,
        ascii: true,
        escape_delete: true,
    };
    assert_eq!(python.write(&value), r#"{"a": [1, 2]}"#);

    let value = JsonValue::Str("a\x7fb\u{e9}\u{1f600}\x1f\n".into());
    assert_eq!(python.write(&value), r#""a\u007fb\u00e9\ud83d\ude00\u001f\n""#);
    let pydantic = Layout {
        escape_delete: false,
        ..python
    };
    assert_eq!(pydantic.write(&value), "\"a\x7fb\\u00e9\\ud83d\\ude00\\u001f\\n\"");
}

#[test]
fn custom_format_keys_and_scalars() {
    let format = CustomFormat::new().separators(", ", ": ").indent(" ");
    let mut json = Vec::new();
    let mut writer = JsonWriter::with_format(&mut json, format);
    writer.start_object().unwrap();
    writer.write_key_u64(1).unwrap();
    writer.write_null().unwrap();
    writer.write_key_i64(-2).unwrap();
    writer.write_bool(true).unwrap();
    writer.write_key_f64(2.5).unwrap();
    writer.write_f64(0.5).unwrap();
    writer.write_key("raw").unwrap();
    writer.write_raw("[1,2]").unwrap();
    writer.write_key("nested").unwrap();
    writer.start_array().unwrap();
    let mut nested = writer.nested();
    nested.write_raw_ascii(b"1").unwrap();
    nested.start_array().unwrap();
    nested.end_array_of(true).unwrap();
    let position = nested.position();
    writer.resume(position);
    writer.end_array_of(false).unwrap();
    writer.end_object().unwrap();
    writer.finish();
    assert_eq!(
        String::from_utf8(json).unwrap(),
        "{\n \"1\": null, \n \"-2\": true, \n \"2.5\": 0.5, \n \"raw\": [1,2], \n \"nested\": [\n  1, \n  []\n ]\n}"
    );

    // nothing written, and a format which writes nothing after a value
    for format in [CustomFormat::default(), CustomFormat::new().separators("", "")] {
        let mut json = b"prefix".to_vec();
        JsonWriter::with_format(&mut json, format).finish();
        assert_eq!(json, b"prefix");
        let mut writer = JsonWriter::with_format(&mut json, format);
        writer.write_u64(7).unwrap();
        writer.finish();
        assert_eq!(json, b"prefix7");
    }
}

#[test]
fn other_formats_buffer_that_fails() {
    other_formats_fail::<Full>();
    other_formats_fail::<String>();
}

/// Every write of a [`CustomFormat`] and an [`AsciiFormat`] fails at some limit, as
/// [`every_write_fails`] has it for the other formats.
fn other_formats_fail<E: Fail>() {
    let custom = CustomFormat::new()
        .separators(" , ", " : ")
        .indent("\t\t")
        .ensure_ascii(true)
        .escape_delete(true);
    let long = CustomFormat::new()
        // longer than one write of each
        .separators("         ,         ", "         :         ")
        .indent("                                        ");
    let compact = AsciiFormat::new(CompactFormat).escape_delete(true);
    let pretty = AsciiFormat::new(PrettyFormat::new(40));
    // what follows a value, a separator and a line at the deepest level of `write_everything`, is
    // written before it is known whether it stays
    let deepest = 4;
    check_limits::<E, _>(3 + 1 + 2 * deepest, |buf| JsonWriter::with_format(buf, custom));
    check_limits::<E, _>(19 + 1 + 40 * deepest, |buf| JsonWriter::with_format(buf, long));
    check_limits::<E, _>(0, |buf| JsonWriter::with_format(buf, compact));
    check_limits::<E, _>(1 + 40 * deepest, |buf| JsonWriter::with_format(buf, pretty));
}

/// Write [`write_everything`] at every limit up to more than it needs, where a write fails only
/// when the limit leaves no more than the writer's room and `ahead` bytes after the JSON.
fn check_limits<E: Fail, F: jiter::JsonFormat>(
    ahead: usize,
    writer: impl Fn(&mut Limited<E>) -> JsonWriter<'_, F, Limited<E>>,
) {
    let whole = write_limited::<F, E>(usize::MAX, &writer).unwrap();
    serde_json::from_slice::<serde_json::Value>(&whole).unwrap();
    let mut failed = 0;
    // up to and past the most a write can need, so that every limit that has to be enough is tried
    for limit in 0..6 + whole.len() + ROOM_AHEAD + ahead + 32 {
        if let Some(json) = write_limited::<F, E>(limit, &writer) {
            assert_eq!(json, whole, "limit {limit}");
        } else {
            // the room a writer keeps beyond the JSON, after the six bytes of the prefix
            assert!(limit < 6 + whole.len() + ROOM_AHEAD + ahead, "limit {limit}");
            failed += 1;
        }
    }
    assert!(failed > whole.len());
}

#[test]
fn split_writer() {
    let mut json = Vec::new();
    let mut writer = JsonWriter::new(&mut json);
    writer.start_array().unwrap();
    let (mut nested, position) = writer.split();
    nested.write_str("a").unwrap();
    nested.write_str("b").unwrap();
    *position = nested.position();
    writer.end_array().unwrap();
    writer.finish();
    assert_eq!(json, br#"["a","b"]"#);
}

/// An [`AsciiFormat`] writes what a [`CustomFormat`] with the same layout does, which the tests
/// above check.
#[test]
fn ascii_format() {
    fn check(value: &JsonValue) {
        for delete in [false, true] {
            let custom = Layout {
                item: ",",
                key: ":",
                indent: None,
                ascii: true,
                escape_delete: delete,
            };
            let mut json = b"prefix".to_vec();
            let format = AsciiFormat::new(CompactFormat).escape_delete(delete);
            let mut writer = JsonWriter::with_format(&mut json, format);
            value.write_json(&mut writer).unwrap();
            writer.finish();
            assert_eq!(std::str::from_utf8(&json[6..]).unwrap(), custom.reference(value));

            let custom = Layout {
                key: ": ",
                indent: Some("   "),
                ..custom
            };
            let mut json = Vec::new();
            let format = AsciiFormat::new(PrettyFormat::new(3)).escape_delete(delete);
            let mut writer = JsonWriter::with_format(&mut json, format);
            value.write_json(&mut writer).unwrap();
            writer.finish();
            assert_eq!(std::str::from_utf8(&json).unwrap(), custom.reference(value));
        }
    }

    for name in [
        "pass1",
        "pass2",
        "medium_response",
        "sentence",
        "unicode",
        "string_array",
    ] {
        let json = std::fs::read(format!("./benches/{name}.json")).unwrap();
        check(&JsonValue::parse(&json, false).unwrap());
    }
    // each kind of character at each place in strings of each length, so in each part of every
    // way a string is copied
    let special = ['\x7f', '\u{e9}', '\u{800}', '\u{10000}', '"', '\n', '\x01'];
    for len in 0..70 {
        let plain = "a".repeat(len);
        let mut strings = vec![JsonValue::Str(plain.clone().into())];
        for at in 0..=len {
            for c in special {
                let mut string = plain.clone();
                string.insert(at, c);
                strings.push(JsonValue::Str(string.into()));
            }
        }
        // as values and as keys
        let object = strings.iter().map(|s| match s {
            JsonValue::Str(s) => (s.clone(), JsonValue::Null),
            _ => unreachable!(),
        });
        let object = JsonValue::Object(std::sync::Arc::new(object.collect()));
        check(&object);
        check(&JsonValue::Array(std::sync::Arc::new(strings)));
    }
    // runs of each, which fill both halves of a chunk that is tested at once
    for c in special {
        let runs = [1, 7, 8, 9, 15, 16, 17, 33].map(|len| JsonValue::Str(c.to_string().repeat(len).into()));
        check(&JsonValue::Array(std::sync::Arc::new(runs.to_vec())));
    }
    // longer than the step a `Vec` is made longer by
    for c in special {
        for at in [0, 5_000, 20_000, 39_999] {
            let mut string = "b".repeat(40_000);
            string.insert(at, c);
            check(&JsonValue::Str(string.into()));
        }
    }
}

/// A buffer that is made only as long as a write asks for, so that a write which asks for less
/// room than it uses panics.
#[derive(Default)]
struct Exact(Vec<u8>);

impl std::ops::Deref for Exact {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl std::ops::DerefMut for Exact {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

impl jiter::JsonBuffer for Exact {
    type Error = std::convert::Infallible;

    const MIN_LEN: usize = 1;

    const ROOM: usize = 1;

    const MAX_STEP: std::num::NonZeroUsize = std::num::NonZeroUsize::MIN;

    fn extend_zeroed(&mut self, len: usize) -> Result<(), Self::Error> {
        self.0.resize(len, 0);
        Ok(())
    }

    fn truncate(&mut self, len: usize) {
        self.0.truncate(len);
    }
}

#[test]
fn buffer_made_only_as_long_as_asked() {
    fn check<F: jiter::JsonFormat>(format: F) {
        let mut exact = Exact::default();
        let mut writer = JsonWriter::with_format(&mut exact, format);
        write_everything(&mut writer).unwrap();
        writer.finish();
        let mut json = Vec::new();
        let mut writer = JsonWriter::with_format(&mut json, format);
        write_everything(&mut writer).unwrap();
        writer.finish();
        assert_eq!(exact.0, json);
    }

    check(CompactFormat);
    check(PrettyFormat::new(2));
    check(PrettyFormat::new(40));
    check(AsciiFormat::new(CompactFormat).escape_delete(true));
    check(AsciiFormat::new(PrettyFormat::new(40)));
    check(
        CustomFormat::new()
            .separators(", ", ": ")
            .indent("\t")
            .ensure_ascii(true),
    );
    check(
        CustomFormat::new()
            .separators("         ,         ", "         :         ")
            .indent("                                        ")
            .ensure_ascii(true)
            .escape_delete(true),
    );
}

/// A string longer than the step a `Vec` is made longer by, with a character to escape and one
/// that is not ASCII, from a format that can escape what is not ASCII but does not.
#[test]
fn long_string_not_escaped_to_ascii() {
    let mut string = "é".repeat(10_000);
    string.push('\n');
    let value = JsonValue::Str(string.into());
    let custom = Layout {
        item: ",",
        key: ":",
        indent: None,
        ascii: false,
        escape_delete: false,
    };
    assert_eq!(custom.write(&value).as_bytes(), value.to_json());
    let ascii = Layout { ascii: true, ..custom };
    assert_eq!(ascii.write(&value), ascii.reference(&value));
}

/// A buffer made only as long as each write asks for, up to a limit.
struct Bounded {
    bytes: Vec<u8>,
    limit: usize,
}

impl std::ops::Deref for Bounded {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::ops::DerefMut for Bounded {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl jiter::JsonBuffer for Bounded {
    type Error = Full;

    const MIN_LEN: usize = 1;

    const ROOM: usize = 1;

    const MAX_STEP: std::num::NonZeroUsize = std::num::NonZeroUsize::MIN;

    fn extend_zeroed(&mut self, len: usize) -> Result<(), Full> {
        if len > self.limit {
            return Err(Full);
        }
        self.bytes.resize(len, 0);
        Ok(())
    }

    fn truncate(&mut self, len: usize) {
        self.bytes.truncate(len);
    }
}

/// A string escaped to ASCII, which is written a character at a time, is written to a buffer that
/// holds the JSON and [`ROOM_AHEAD`] more, as any value is: no write asks for much more room than
/// the next character needs.
#[test]
fn ascii_string_in_a_bounded_buffer() {
    // with the delete character, which `escape_delete` decides the writing of
    let value = "é😀\x01\x7fa".repeat(200);
    for delete in [false, true] {
        let format = AsciiFormat::new(CompactFormat).escape_delete(delete);
        let mut expected = Vec::new();
        let mut writer = JsonWriter::with_format(&mut expected, format);
        writer.write_str(&value).unwrap();
        writer.finish();

        for limit in expected.len() + ROOM_AHEAD..expected.len() + 2 * ROOM_AHEAD {
            let mut buf = Bounded {
                bytes: Vec::new(),
                limit,
            };
            let mut writer = JsonWriter::with_format(&mut buf, format);
            writer.write_str(&value).unwrap();
            writer.finish();
            assert_eq!(buf.bytes, expected, "limit {limit}");
        }
    }
}
