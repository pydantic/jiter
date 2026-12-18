//! Serialization benchmarks, see the "Serialization" section of `README.md` in this directory.
//!
//! Every benchmark is named `ser_<payload>_<implementation>`, `ser_<payload>_string_<implementation>`
//! where the JSON is returned as a `String`, or `ser_<payload>_pretty_<implementation>` for JSON
//! indented by two spaces. The payloads come in two groups:
//!
//! * the nativejson-benchmark documents, serialized from typed structs (`ser_twitter_struct_*`)
//!   and from a parsed [`JsonValue`] (`ser_twitter_value_*`), each into a fresh `Vec`
//! * `ser_micro_*`: synthetic payloads which each stress one part of a serializer, written into a
//!   buffer that is reused between iterations so that allocation doesn't hide the part under test,
//!   apart from `ser_micro_strings_huge`, which is written into a fresh `Vec` because making the
//!   buffer longer is the part under test
mod documents;
mod payloads;

use std::collections::BTreeMap;
use std::hint::black_box;

use codspeed_criterion_compat::{Criterion, criterion_group, criterion_main};
use serde::de::DeserializeOwned;
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};

use jiter::{JsonValue, JsonWriter};

/// serde_json is the local comparison baseline; CodSpeed tracks jiter's own history, so the serde
/// benchmarks are left out of it, as are the payloads given to [`bench_reuse_local`] and
/// [`bench_reuse_pretty_local`]. See `main.rs` for why this is a runtime check.
fn skip_under_codspeed() -> bool {
    std::env::var_os("CODSPEED_ENV").is_some()
}

/// Benchmark serializing `value` into a new `Vec` on every iteration.
fn bench_to_vec<T: Serialize>(c: &mut Criterion, payload: &str, value: &T) {
    assert_eq!(
        jiter::serde::to_vec(value).unwrap(),
        serde_json::to_vec(value).unwrap(),
        "{payload}: jiter and serde_json differ"
    );
    c.bench_function(&format!("ser_{payload}_jiter"), |bench| {
        bench.iter(|| black_box(jiter::serde::to_vec(black_box(value)).unwrap()));
    });
    if !skip_under_codspeed() {
        c.bench_function(&format!("ser_{payload}_serde"), |bench| {
            bench.iter(|| black_box(serde_json::to_vec(black_box(value)).unwrap()));
        });
    }
}

/// As [`bench_to_vec`], for JSON returned as a `String`.
fn bench_to_string<T: Serialize>(c: &mut Criterion, payload: &str, value: &T) {
    assert_eq!(
        jiter::serde::to_string(value).unwrap(),
        serde_json::to_string(value).unwrap(),
        "{payload}: jiter and serde_json differ"
    );
    c.bench_function(&format!("ser_{payload}_string_jiter"), |bench| {
        bench.iter(|| black_box(jiter::serde::to_string(black_box(value)).unwrap()));
    });
    if !skip_under_codspeed() {
        c.bench_function(&format!("ser_{payload}_string_serde"), |bench| {
            bench.iter(|| black_box(serde_json::to_string(black_box(value)).unwrap()));
        });
    }
}

/// As [`bench_to_vec`], for JSON indented by two spaces.
fn bench_to_vec_pretty<T: Serialize>(c: &mut Criterion, payload: &str, value: &T) {
    assert_eq!(
        jiter::serde::to_vec_pretty(value).unwrap(),
        serde_json::to_vec_pretty(value).unwrap(),
        "{payload}: jiter and serde_json differ"
    );
    c.bench_function(&format!("ser_{payload}_pretty_jiter"), |bench| {
        bench.iter(|| black_box(jiter::serde::to_vec_pretty(black_box(value)).unwrap()));
    });
    if !skip_under_codspeed() {
        c.bench_function(&format!("ser_{payload}_pretty_serde"), |bench| {
            bench.iter(|| black_box(serde_json::to_vec_pretty(black_box(value)).unwrap()));
        });
    }
}

/// As [`bench_reuse`], for JSON indented by two spaces.
fn bench_reuse_pretty<T: Serialize>(c: &mut Criterion, payload: &str, value: &T) {
    assert_eq!(
        jiter::serde::to_vec_pretty(value).unwrap(),
        serde_json::to_vec_pretty(value).unwrap(),
        "{payload}: jiter and serde_json differ"
    );
    let mut buf = Vec::new();
    c.bench_function(&format!("ser_{payload}_pretty_jiter"), |bench| {
        bench.iter(|| {
            buf.clear();
            jiter::serde::write_to_vec_pretty(&mut buf, black_box(value)).unwrap();
            black_box(&buf[..]);
            black_box(buf.len())
        });
    });
    if !skip_under_codspeed() {
        let mut buf = Vec::new();
        c.bench_function(&format!("ser_{payload}_pretty_serde"), |bench| {
            bench.iter(|| {
                buf.clear();
                serde_json::to_writer_pretty(&mut buf, black_box(value)).unwrap();
                black_box(&buf[..]);
                black_box(buf.len())
            });
        });
    }
}

/// Benchmark serializing `value` into a buffer which keeps its capacity between iterations.
fn bench_reuse<T: Serialize>(c: &mut Criterion, payload: &str, value: &T) {
    assert_eq!(
        jiter::serde::to_vec(value).unwrap(),
        serde_json::to_vec(value).unwrap(),
        "{payload}: jiter and serde_json differ"
    );
    let mut buf = Vec::new();
    c.bench_function(&format!("ser_{payload}_jiter"), |bench| {
        bench.iter(|| {
            buf.clear();
            jiter::serde::write_to_vec(&mut buf, black_box(value)).unwrap();
            black_box(&buf[..]);
            black_box(buf.len())
        });
    });
    if !skip_under_codspeed() {
        let mut buf = Vec::new();
        c.bench_function(&format!("ser_{payload}_serde"), |bench| {
            bench.iter(|| {
                buf.clear();
                serde_json::to_writer(&mut buf, black_box(value)).unwrap();
                black_box(&buf[..]);
                black_box(buf.len())
            });
        });
    }
}

/// As [`bench_reuse`], for a payload that takes the same path through the serializer as another
/// one. It is measured locally and left out of CodSpeed.
fn bench_reuse_local<T: Serialize>(c: &mut Criterion, payload: &str, value: &T) {
    if !skip_under_codspeed() {
        bench_reuse(c, payload, value);
    }
}

/// As [`bench_reuse_pretty`], for a payload whose indentation is written the same way as that of
/// another one. It is measured locally and left out of CodSpeed.
fn bench_reuse_pretty_local<T: Serialize>(c: &mut Criterion, payload: &str, value: &T) {
    if !skip_under_codspeed() {
        bench_reuse_pretty(c, payload, value);
    }
}

/// Serializes a [`JsonValue`] through serde, so that serde_json can be measured on the same DOM
/// as jiter. `serde_json::Value` would not do: this crate's dev-dependency on serde_json turns on
/// `arbitrary_precision`, under which a `Value` holds its numbers as text and never formats them.
struct SerdeJsonValue<'a>(&'a JsonValue<'a>);

impl Serialize for SerdeJsonValue<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            JsonValue::Null => serializer.serialize_unit(),
            JsonValue::Bool(b) => serializer.serialize_bool(*b),
            JsonValue::Int(i) => serializer.serialize_i64(*i),
            #[cfg(feature = "num-bigint")]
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

fn read_document(name: &str) -> Vec<u8> {
    documents::prepare();
    std::fs::read(format!("./benches/{name}.json")).unwrap()
}

/// Benchmark one of the nativejson-benchmark documents, both as the typed struct `T` and as a
/// [`JsonValue`].
///
/// # Arguments
///
/// - `c`: where the benchmarks are registered
/// - `name`: the name of the document
/// - `pretty_under_codspeed`: whether CodSpeed measures the document as indented JSON, which is
///   always measured locally
fn document<T: Serialize + DeserializeOwned + PartialEq>(c: &mut Criterion, name: &str, pretty_under_codspeed: bool) {
    let json_data = read_document(name);

    let typed: T = serde_json::from_slice(&json_data).unwrap();
    let round_trip: T = serde_json::from_slice(&serde_json::to_vec(&typed).unwrap()).unwrap();
    assert!(typed == round_trip, "{name}: typed model does not round trip");
    let pretty = pretty_under_codspeed || !skip_under_codspeed();
    bench_to_vec(c, &format!("{name}_struct"), &typed);
    // CodSpeed measures this for twitter alone, the document with text that is not ASCII
    if name == "twitter" || !skip_under_codspeed() {
        bench_to_string(c, &format!("{name}_struct"), &typed);
    }
    if pretty {
        bench_to_vec_pretty(c, &format!("{name}_struct"), &typed);
    }

    let value = JsonValue::parse(&json_data, false).unwrap();
    assert_eq!(
        value.to_json(),
        serde_json::to_vec(&SerdeJsonValue(&value)).unwrap(),
        "{name}: jiter and serde_json differ"
    );
    c.bench_function(&format!("ser_{name}_value_jiter"), |bench| {
        bench.iter(|| black_box(black_box(&value).to_json()));
    });
    if !skip_under_codspeed() {
        c.bench_function(&format!("ser_{name}_value_serde"), |bench| {
            bench.iter(|| black_box(serde_json::to_vec(black_box(&SerdeJsonValue(&value))).unwrap()));
        });
    }

    if !pretty {
        return;
    }
    assert_eq!(
        value.to_json_pretty(2),
        serde_json::to_vec_pretty(&SerdeJsonValue(&value)).unwrap(),
        "{name}: jiter and serde_json differ"
    );
    c.bench_function(&format!("ser_{name}_value_pretty_jiter"), |bench| {
        bench.iter(|| black_box(black_box(&value).to_json_pretty(2)));
    });
    if !skip_under_codspeed() {
        c.bench_function(&format!("ser_{name}_value_pretty_serde"), |bench| {
            bench.iter(|| black_box(serde_json::to_vec_pretty(black_box(&SerdeJsonValue(&value))).unwrap()));
        });
    }
}

fn documents(c: &mut Criterion) {
    document::<payloads::twitter::Twitter>(c, "twitter", true);
    document::<payloads::citm_catalog::CitmCatalog>(c, "citm_catalog", true);
    document::<payloads::canada::Canada>(c, "canada", false);
}

/// A small deterministic generator (SplitMix64), the payloads must be the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `low..high`.
    fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low)
    }

    /// A value in `0.0..1.0`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn pick<'a, T: ?Sized>(&mut self, choices: &[&'a T]) -> &'a T {
        choices[self.range(0, choices.len() as u64) as usize]
    }

    /// Text of `len` bytes built from `words`, separated by spaces.
    fn text(&mut self, words: &[&str], len: usize) -> String {
        let mut text = String::with_capacity(len + 16);
        while text.len() < len {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(self.pick(words));
        }
        let mut end = len;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text
    }
}

const ASCII_WORDS: &[&str] = &[
    "the",
    "quick",
    "brown",
    "fox",
    "jumps",
    "over",
    "a",
    "lazy",
    "dog",
    "serialize",
    "JSON",
    "value",
    "id",
    "of",
    "request",
    "2026-12-12",
    "https://example.com/path",
    "x",
];

const NON_ASCII_WORDS: &[&str] = &[
    "こんにちは",
    "世界",
    "données",
    "über",
    "naïve",
    "Привет",
    "мир",
    "🚀",
    "한국어",
    "café",
    "日本語のテキスト",
    "ελληνικά",
];

/// Integers whose number of digits is uniformly distributed over `1..=max_digits`, so the length
/// of each is unpredictable.
fn mixed_digits(rng: &mut Rng, count: usize, max_digits: u32) -> Vec<u64> {
    (0..count)
        .map(|_| {
            let digits = rng.range(1, u64::from(max_digits) + 1) as u32;
            let low = if digits == 1 { 0 } else { 10u64.pow(digits - 1) };
            let high = 10u64.checked_pow(digits).unwrap_or(u64::MAX);
            rng.range(low, high)
        })
        .collect()
}

fn micro_ints(c: &mut Criterion) {
    let mut rng = Rng(1);
    let small: Vec<u8> = (0..20_000).map(|_| rng.range(0, 100) as u8).collect();
    bench_reuse(c, "micro_ints_small", &small);
    bench_reuse_pretty(c, "micro_ints_small", &small);

    let u32s: Vec<u32> = (0..10_000).map(|_| rng.next() as u32).collect();
    bench_reuse_local(c, "micro_ints_u32", &u32s);

    let large: Vec<u64> = (0..5_000).map(|_| rng.range(10u64.pow(18), u64::MAX)).collect();
    bench_reuse(c, "micro_ints_large", &large);

    bench_reuse(c, "micro_ints_mixed", &mixed_digits(&mut rng, 10_000, 19));

    let negative: Vec<i64> = mixed_digits(&mut rng, 10_000, 18)
        .into_iter()
        .map(|i| if rng.next() & 1 == 0 { i as i64 } else { -(i as i64) })
        .collect();
    bench_reuse_local(c, "micro_ints_negative", &negative);
}

/// One writer for each value, as a caller has which wants the text of each number or string by
/// itself. What is measured is making and finishing a writer.
fn micro_scalars(c: &mut Criterion) {
    let mut rng = Rng(7);
    let ints: Vec<i64> = (0..10_000).map(|_| rng.range(0, 100_000) as i64 - 1_000).collect();
    let mut buf = Vec::new();
    let mut expected = Vec::new();
    for &int in &ints {
        buf.clear();
        expected.clear();
        let mut writer = JsonWriter::new(&mut buf);
        writer.write_i64(int).unwrap();
        writer.finish();
        serde_json::to_writer(&mut expected, &int).unwrap();
        assert_eq!(buf, expected);
    }
    c.bench_function("ser_micro_scalars_ints_jiter", |bench| {
        bench.iter(|| {
            let mut total = 0;
            for &int in black_box(&ints) {
                buf.clear();
                let mut writer = JsonWriter::new(&mut buf);
                writer.write_i64(int).unwrap();
                writer.finish();
                total += black_box(&buf[..]).len();
            }
            total
        });
    });
    if !skip_under_codspeed() {
        let mut buf = Vec::new();
        c.bench_function("ser_micro_scalars_ints_serde", |bench| {
            bench.iter(|| {
                let mut total = 0;
                for &int in black_box(&ints) {
                    buf.clear();
                    serde_json::to_writer(&mut buf, &int).unwrap();
                    total += black_box(&buf[..]).len();
                }
                total
            });
        });
    }
}

fn micro_floats(c: &mut Criterion) {
    let mut rng = Rng(2);
    let integral: Vec<f64> = (0..10_000).map(|_| rng.range(0, 1000) as f64).collect();
    bench_reuse(c, "micro_floats_integral", &integral);

    let short: Vec<f64> = (0..10_000).map(|_| rng.range(0, 100_000) as f64 / 100.0).collect();
    bench_reuse(c, "micro_floats_short", &short);
    bench_reuse_pretty_local(c, "micro_floats_short", &short);

    // a generator of its own, so that the payloads after this one are what they were without it
    let mut coordinates_rng = Rng(5);
    let coordinates: Vec<f64> = (0..10_000)
        .map(|_| (coordinates_rng.range(0, 360_000_000) as f64 - 180_000_000.0) / 1e6)
        .collect();
    bench_reuse(c, "micro_floats_coordinates", &coordinates);

    let full: Vec<f64> = (0..5_000).map(|_| rng.unit() * 360.0 - 180.0).collect();
    bench_reuse(c, "micro_floats_full", &full);

    let exponent: Vec<f64> = (0..5_000)
        .map(|_| f64::from_bits(rng.next()))
        .filter(|f| f.is_finite())
        .collect();
    bench_reuse_local(c, "micro_floats_exponent", &exponent);

    let f32s: Vec<f32> = (0..10_000).map(|_| (rng.unit() * 1000.0) as f32).collect();
    bench_reuse_local(c, "micro_floats_f32", &f32s);
}

fn micro_strings(c: &mut Criterion) {
    let mut rng = Rng(3);
    let short: Vec<String> = (0..10_000)
        .map(|_| {
            let len = rng.range(3, 13) as usize;
            (0..len).map(|_| (b'a' + rng.range(0, 26) as u8) as char).collect()
        })
        .collect();
    bench_reuse(c, "micro_strings_short", &short);
    bench_reuse_pretty_local(c, "micro_strings_short", &short);

    let medium: Vec<String> = (0..3_000)
        .map(|_| {
            let len = rng.range(20, 60) as usize;
            rng.text(ASCII_WORDS, len)
        })
        .collect();
    bench_reuse(c, "micro_strings_medium", &medium);

    let long: Vec<String> = (0..16).map(|_| rng.text(ASCII_WORDS, 8192)).collect();
    bench_reuse(c, "micro_strings_long", &long);

    // prose with line breaks, the shape of a document or a chat message held in a JSON string
    let lines: Vec<String> = (0..800)
        .map(|_| {
            let len = rng.range(40, 120) as usize;
            rng.text(ASCII_WORDS, len)
        })
        .collect();
    bench_reuse_local(c, "micro_strings_multiline", &vec![lines.join("\n")]);

    let escapes_sparse: Vec<String> = (0..1_000)
        .map(|_| {
            let mut text = rng.text(ASCII_WORDS, 120);
            let at = rng.range(0, text.len() as u64) as usize;
            text.insert_str(at, rng.pick(&["\"", "\\", "\n", "\t"]));
            text
        })
        .collect();
    bench_reuse(c, "micro_strings_escapes_sparse", &escapes_sparse);

    let escapes_dense: Vec<String> = (0..2_000)
        .map(|_| {
            (0..rng.range(10, 60))
                .map(|_| rng.pick(&["\"", "\\", "\n", "\r", "\t", "\u{1}", "\u{1f}", "a", "bc"]))
                .collect::<String>()
        })
        .collect();
    bench_reuse(c, "micro_strings_escapes_dense", &escapes_dense);

    let non_ascii: Vec<String> = (0..2_000)
        .map(|_| {
            let len = rng.range(30, 100) as usize;
            rng.text(NON_ASCII_WORDS, len)
        })
        .collect();
    bench_reuse_local(c, "micro_strings_non_ascii", &non_ascii);

    // strings far longer than the buffer is, which is new and has to be made longer for each
    let huge: Vec<String> = (0..8).map(|_| rng.text(ASCII_WORDS, 100_000)).collect();
    bench_to_vec(c, "micro_strings_huge", &huge);
}

#[derive(Serialize)]
struct Point {
    x: i32,
    y: i32,
    visible: bool,
}

#[derive(Serialize)]
struct Record<'a> {
    id: u64,
    name: &'a str,
    email: Option<&'a str>,
    score: f64,
    active: bool,
    tags: Vec<&'a str>,
}

#[derive(Serialize)]
#[allow(clippy::struct_excessive_bools)]
struct Flags {
    a: bool,
    b: bool,
    c: bool,
    d: bool,
    e: bool,
    f: bool,
    g: bool,
    h: bool,
    read: u8,
    write: u8,
    execute: u8,
    owner: u8,
    group: u8,
    other: u8,
    sticky: u8,
    hidden: u8,
}

#[derive(Serialize)]
enum Shape {
    Empty,
    Circle(u32),
    Line(i16, i16),
    Rect { width: u16, height: u16 },
}

fn micro_structure(c: &mut Criterion) {
    let mut rng = Rng(4);
    let bools: Vec<bool> = (0..20_000).map(|_| rng.next() & 1 == 0).collect();
    bench_reuse_local(c, "micro_bools", &bools);
    bench_reuse_pretty_local(c, "micro_bools", &bools);

    bench_reuse_local(c, "micro_nulls", &vec![(); 20_000]);

    let nested: Vec<Vec<Vec<u8>>> = (0..2_000)
        .map(|_| {
            (0..rng.range(0, 5))
                .map(|_| (0..rng.range(0, 4)).map(|_| rng.range(0, 10) as u8).collect())
                .collect()
        })
        .collect();
    bench_reuse(c, "micro_nested_arrays", &nested);
    bench_reuse_pretty(c, "micro_nested_arrays", &nested);

    let points: Vec<Point> = (0..5_000)
        .map(|_| Point {
            x: rng.range(0, 2000) as i32 - 1000,
            y: rng.range(0, 2000) as i32 - 1000,
            visible: rng.next() & 1 == 0,
        })
        .collect();
    bench_reuse_local(c, "micro_struct_points", &points);

    let records: Vec<Record> = (0..2_000)
        .map(|i| Record {
            id: 1_000_000 + i,
            name: rng.pick(&["Ada Lovelace", "Alan Turing", "Grace Hopper", "Edsger Dijkstra"]),
            email: (rng.range(0, 3) != 0).then(|| rng.pick(&["ada@example.com", "alan.turing@example.org"])),
            score: rng.range(0, 10_000) as f64 / 100.0,
            active: rng.next() & 1 == 0,
            tags: (0..rng.range(0, 4))
                .map(|_| rng.pick(&["admin", "staff", "beta", "new"]))
                .collect(),
        })
        .collect();
    bench_reuse(c, "micro_struct_records", &records);
    bench_reuse_pretty(c, "micro_struct_records", &records);

    let flags: Vec<Flags> = (0..1_000)
        .map(|_| {
            let bits = rng.next();
            let bit = |n: u32| bits >> n & 1 == 1;
            let octal = |n: u32| (bits >> n & 7) as u8;
            Flags {
                a: bit(0),
                b: bit(1),
                c: bit(2),
                d: bit(3),
                e: bit(4),
                f: bit(5),
                g: bit(6),
                h: bit(7),
                read: octal(8),
                write: octal(11),
                execute: octal(14),
                owner: octal(17),
                group: octal(20),
                other: octal(23),
                sticky: octal(26),
                hidden: octal(29),
            }
        })
        .collect();
    bench_reuse_local(c, "micro_struct_flags", &flags);

    let string_keys: Vec<BTreeMap<String, u32>> = (0..1_000)
        .map(|_| {
            (0..rng.range(1, 8))
                .map(|_| {
                    let len = rng.range(3, 16) as usize;
                    (rng.text(ASCII_WORDS, len), rng.next() as u32 % 1000)
                })
                .collect()
        })
        .collect();
    bench_reuse(c, "micro_map_string_keys", &string_keys);
    bench_reuse_pretty_local(c, "micro_map_string_keys", &string_keys);

    let int_keys: BTreeMap<u32, u32> = (0..5_000)
        .map(|_| (rng.next() as u32, rng.next() as u32 % 1000))
        .collect();
    bench_reuse(c, "micro_map_int_keys", &int_keys);

    let shapes: Vec<Shape> = (0..5_000)
        .map(|_| match rng.range(0, 4) {
            0 => Shape::Empty,
            1 => Shape::Circle(rng.range(0, 500) as u32),
            2 => Shape::Line(rng.range(0, 100) as i16 - 50, rng.range(0, 100) as i16 - 50),
            _ => Shape::Rect {
                width: rng.range(0, 1000) as u16,
                height: rng.range(0, 1000) as u16,
            },
        })
        .collect();
    bench_reuse(c, "micro_enums", &shapes);
    bench_reuse_pretty_local(c, "micro_enums", &shapes);
}

criterion_group!(
    benches,
    documents,
    micro_ints,
    micro_scalars,
    micro_floats,
    micro_strings,
    micro_structure
);
criterion_main!(benches);
