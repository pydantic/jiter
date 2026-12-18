mod documents;

use codspeed_criterion_compat::{Criterion, criterion_group, criterion_main};

use std::fs::File;
use std::hint::black_box;
use std::io::Read;
use std::path::Path;

use jiter::{Jiter, JsonValue, JsonValueScratch, PartialMode, Peek};
use serde_json::Value;

/// serde_json is the local comparison baseline; CodSpeed tracks jiter's own history, so the serde
/// benchmarks are left out of it, as monty leaves its CPython benchmarks out of CI.
///
/// This is a runtime check rather than `cfg(codspeed)`: `cargo-codspeed` only sets that cfg for
/// instrumentation builds, so under the walltime mode CI runs in it would leave the serde
/// benchmarks in, and they are several times slower than the jiter ones they compare against.
fn skip_under_codspeed() -> bool {
    std::env::var_os("CODSPEED_ENV").is_some()
}

fn read_title(path: &str) -> String {
    let path = Path::new(path);
    let file_stem = path.file_stem().unwrap();

    file_stem.to_str().unwrap().to_owned()
}

fn read_file(path: &str) -> String {
    let mut file = File::open(path).unwrap();
    let mut contents = String::new();
    file.read_to_string(&mut contents).unwrap();
    contents
}

fn jiter_value(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_value";
    let json = read_file(path);
    let json_data = json.as_bytes();

    let mut scratch = JsonValueScratch::new();
    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let v = scratch.parse(black_box(json_data), false, PartialMode::Off).unwrap();
            black_box(v)
        });
    });
}

/// Like `jiter_value`, without a scratch.
fn jiter_value_parse(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_value_parse";
    let json = read_file(path);
    let json_data = json.as_bytes();

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let v = JsonValue::parse(black_box(json_data), false).unwrap();
            black_box(v)
        });
    });
}

fn jiter_skip(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_skip";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            jiter.next_skip().unwrap();
        });
    });
}

fn jiter_iter_big(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            jiter.next_array().unwrap();

            loop {
                if let Some(peek) = jiter.next_array().unwrap() {
                    let i = jiter.known_float(peek).unwrap();
                    black_box(i);
                    while let Some(peek) = jiter.array_step().unwrap() {
                        let i = jiter.known_float(peek).unwrap();
                        black_box(i);
                    }
                }
                if jiter.array_step().unwrap().is_none() {
                    break;
                }
            }
        });
    });
}

fn find_string(jiter: &mut Jiter) -> String {
    let peek = jiter.peek().unwrap();
    match peek {
        Peek::String => jiter.known_str().unwrap().to_string(),
        Peek::Array => {
            assert!(jiter.known_array().unwrap().is_some());
            let s = find_string(jiter).to_string();
            assert!(jiter.array_step().unwrap().is_none());
            s
        }
        _ => panic!("Expected string or array"),
    }
}

fn jiter_iter_pass2(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            let string = find_string(&mut jiter);
            jiter.finish().unwrap();
            black_box(string)
        });
    });
}

fn jiter_iter_string_array(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            jiter.next_array().unwrap();
            let i = jiter.known_str().unwrap();
            // record len instead of allocating the string to simulate something like constructing a PyString
            black_box(i.len());
            while jiter.array_step().unwrap().is_some() {
                let i = jiter.known_str().unwrap();
                black_box(i.len());
            }
            jiter.finish().unwrap();
        });
    });
}

fn jiter_iter_true_array(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            let first_peek = jiter.next_array().unwrap().unwrap();
            let i = jiter.known_bool(first_peek).unwrap();
            black_box(i);
            while let Some(peek) = jiter.array_step().unwrap() {
                let i = jiter.known_bool(peek).unwrap();
                black_box(i);
            }
        });
    });
}

fn jiter_iter_true_object(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            if let Some(first_key) = jiter.next_object().unwrap() {
                let first_key = first_key.to_string();
                let first_value = jiter.next_bool().unwrap();
                black_box((first_key, first_value));
                while let Some(key) = jiter.next_key().unwrap() {
                    let key = key.to_string();
                    let value = jiter.next_bool().unwrap();
                    black_box((key, value));
                }
            }
        });
    });
}

fn jiter_iter_ints_array(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            let first_peek = jiter.next_array().unwrap().unwrap();
            let i = jiter.known_int(first_peek).unwrap();
            black_box(i);
            while let Some(peek) = jiter.array_step().unwrap() {
                let i = jiter.known_int(peek).unwrap();
                black_box(i);
            }
        });
    });
}

fn jiter_iter_floats_array(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            let first_peek = jiter.next_array().unwrap().unwrap();
            let i = jiter.known_float(first_peek).unwrap();
            black_box(i);
            while let Some(peek) = jiter.array_step().unwrap() {
                let i = jiter.known_float(peek).unwrap();
                black_box(i);
            }
        });
    });
}

fn jiter_string(path: &str, c: &mut Criterion) {
    let title = read_title(path) + "_jiter_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            let string = jiter.next_str().unwrap();
            black_box(string);
            jiter.finish().unwrap();
        });
    });
}

fn serde_value(path: &str, c: &mut Criterion) {
    if skip_under_codspeed() {
        return;
    }
    let title = read_title(path) + "_serde_value";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let value: Value = serde_json::from_slice(json_data).unwrap();
            black_box(value);
        });
    });
}

fn serde_str(path: &str, c: &mut Criterion) {
    if skip_under_codspeed() {
        return;
    }
    let title = read_title(path) + "_serde_iter";
    let json = read_file(path);
    let json_data = black_box(json.as_bytes());

    c.bench_function(&title, |bench| {
        bench.iter(|| {
            let value: String = serde_json::from_slice(json_data).unwrap();
            black_box(value);
        });
    });
}

macro_rules! test_cases {
    ($file_name:ident) => {
        paste::item! {
            fn [< $file_name _jiter_value >](c: &mut Criterion) {
                let file_path = format!("./benches/{}.json", stringify!($file_name));
                jiter_value(&file_path, c);
            }

            fn [< $file_name _jiter_iter >](c: &mut Criterion) {
                let file_name = stringify!($file_name);
                let file_path = format!("./benches/{}.json", file_name);
                if file_name == "big" {
                    jiter_iter_big(&file_path, c);
                } else if file_name == "pass2" {
                    jiter_iter_pass2(&file_path, c);
                } else if file_name == "string_array" {
                    jiter_iter_string_array(&file_path, c);
                } else if file_name == "true_array" {
                    jiter_iter_true_array(&file_path, c);
                } else if file_name == "true_object" {
                    jiter_iter_true_object(&file_path, c);
                } else if file_name == "bigints_array" {
                    jiter_iter_ints_array(&file_path, c);
                } else if file_name == "massive_ints_array" {
                    jiter_iter_ints_array(&file_path, c);
                } else if file_name == "floats_array"
                    || file_name == "short_floats"
                    || file_name == "doubles_array"
                    || file_name == "long_significand_floats"
                {
                    jiter_iter_floats_array(&file_path, c);
                } else if file_name == "x100" || file_name == "sentence" || file_name == "unicode" || file_name == "unicode_dense" {
                    jiter_string(&file_path, c);
                }
            }

            fn [< $file_name _serde_value >](c: &mut Criterion) {
                let file_path = format!("./benches/{}.json", stringify!($file_name));
                serde_value(&file_path, c);
            }
        }
    };
}

/// Whole-document parser cases, without an iterator benchmark that would need a document schema.
macro_rules! document_case {
    ($file_name:ident) => {
        paste::item! {
            fn [< $file_name _jiter_value >](c: &mut Criterion) {
                documents::prepare();
                jiter_value(concat!("./benches/", stringify!($file_name), ".json"), c);
            }

            fn [< $file_name _jiter_value_parse >](c: &mut Criterion) {
                documents::prepare();
                jiter_value_parse(concat!("./benches/", stringify!($file_name), ".json"), c);
            }

            fn [< $file_name _serde_value >](c: &mut Criterion) {
                documents::prepare();
                serde_value(concat!("./benches/", stringify!($file_name), ".json"), c);
            }
        }
    };
}

document_case!(twitter);
document_case!(canada);
document_case!(citm_catalog);

/// `next_skip` is one code path that decodes neither numbers nor strings, so it is benchmarked
/// over a few shapes rather than over every file `test_cases!` covers: `big` for a large mixed
/// document, `pass1`/`pass2` for a shallow grab-bag and a deep nest, `string_array` and
/// `unicode_dense` for the ASCII and non-ASCII string scanners it does still run, and
/// `massive_ints_array` and `true_array` for dense runs of number and literal tokens.
macro_rules! skip_case {
    ($file_name:ident) => {
        paste::item! {
            fn [< $file_name _jiter_skip >](c: &mut Criterion) {
                let file_path = format!("./benches/{}.json", stringify!($file_name));
                jiter_skip(&file_path, c);
            }
        }
    };
}

skip_case!(big);
skip_case!(pass1);
skip_case!(pass2);
skip_case!(string_array);
skip_case!(unicode_dense);
skip_case!(massive_ints_array);
skip_case!(true_array);

/// `next_skip` on each element of an array of small containers, most of them shorter than the
/// distance after which a container is handed over to the structural scan, as serde's
/// `deserialize_ignored_any` sees them in members such as `"tags": []` or `"indices": [3, 9]`.
fn small_containers_jiter_skip_each(c: &mut Criterion) {
    let elements = [
        "[]",
        "{}",
        "[1,2]",
        r#"{"a":1}"#,
        "[117,140]",
        r#"{"id":123,"name":"abc","tags":["x","y"]}"#,
        "[-65.613616999999977,43.420273000000009]",
        r#"{"id":1234567,"name":"some longer name here","tags":["alpha","beta","gamma"],"ok":true,"score":1.5}"#,
    ];
    let json = format!("[{}]", vec![elements.join(","); 100].join(","));
    let json_data = black_box(json.as_bytes());
    c.bench_function("small_containers_jiter_skip_each", |bench| {
        bench.iter(|| {
            let mut jiter = Jiter::new(json_data);
            let mut next = jiter.next_array().unwrap();
            while next.is_some() {
                jiter.next_skip().unwrap();
                next = jiter.array_step().unwrap();
            }
        });
    });
}

// https://json.org/JSON_checker/test/pass1.json
// see https://github.com/python/cpython/blob/main/Lib/test/test_json/test_pass1.py
test_cases!(pass1);
// this needs ./benches/generate_big.py to be called
test_cases!(big);
// https://json.org/JSON_checker/test/pass2.json
test_cases!(pass2);
test_cases!(string_array);
test_cases!(true_array);
test_cases!(true_object);
test_cases!(bigints_array);
test_cases!(massive_ints_array);
test_cases!(floats_array);
// the float shapes the number decoder treats differently: short fractions, round-tripped doubles
// (17 significant digits), and significands too long for an exact u64 mantissa
test_cases!(short_floats);
test_cases!(doubles_array);
test_cases!(long_significand_floats);
// from https://github.com/json-iterator/go-benchmark/blob/179abe5e3f72acce34fb5a16f3473b901fbdd6b9/
// src/github.com/json-iterator/go-benchmark/benchmark.go#L30C17-L30C29
test_cases!(medium_response);
test_cases!(x100);
test_cases!(sentence);
test_cases!(unicode);
test_cases!(unicode_dense);
test_cases!(short_numbers);

fn string_array_jiter_value_owned(c: &mut Criterion) {
    let json = read_file("./benches/string_array.json");
    let json_data = json.as_bytes();

    let mut scratch = JsonValueScratch::new();
    c.bench_function("string_array_jiter_value_owned", |bench| {
        bench.iter(|| {
            let v = scratch
                .parse_owned(black_box(json_data), false, PartialMode::Off)
                .unwrap();
            black_box(v)
        });
    });
}

fn medium_response_jiter_value_owned(c: &mut Criterion) {
    let json = read_file("./benches/medium_response.json");
    let json_data = json.as_bytes();

    let mut scratch = JsonValueScratch::new();
    c.bench_function("medium_response_jiter_value_owned", |bench| {
        bench.iter(|| {
            let v = scratch
                .parse_owned(black_box(json_data), false, PartialMode::Off)
                .unwrap();
            black_box(v)
        });
    });
}

fn x100_serde_iter(c: &mut Criterion) {
    serde_str("./benches/x100.json", c);
}

criterion_group!(
    benches,
    big_jiter_iter,
    big_jiter_skip,
    small_containers_jiter_skip_each,
    big_jiter_value,
    big_serde_value,
    bigints_array_jiter_iter,
    bigints_array_jiter_value,
    bigints_array_serde_value,
    floats_array_jiter_iter,
    floats_array_jiter_value,
    floats_array_serde_value,
    short_floats_jiter_iter,
    short_floats_jiter_value,
    short_floats_serde_value,
    doubles_array_jiter_iter,
    doubles_array_jiter_value,
    doubles_array_serde_value,
    long_significand_floats_jiter_iter,
    long_significand_floats_jiter_value,
    long_significand_floats_serde_value,
    massive_ints_array_jiter_iter,
    massive_ints_array_jiter_skip,
    massive_ints_array_jiter_value,
    massive_ints_array_serde_value,
    medium_response_jiter_iter,
    medium_response_jiter_value,
    medium_response_jiter_value_owned,
    medium_response_serde_value,
    x100_jiter_iter,
    x100_jiter_value,
    x100_serde_iter,
    x100_serde_value,
    sentence_jiter_iter,
    sentence_jiter_value,
    sentence_serde_value,
    unicode_jiter_iter,
    unicode_jiter_value,
    unicode_serde_value,
    unicode_dense_jiter_iter,
    unicode_dense_jiter_skip,
    unicode_dense_jiter_value,
    unicode_dense_serde_value,
    pass1_jiter_iter,
    pass1_jiter_skip,
    pass1_jiter_value,
    pass1_serde_value,
    pass2_jiter_iter,
    pass2_jiter_skip,
    pass2_jiter_value,
    pass2_serde_value,
    string_array_jiter_iter,
    string_array_jiter_skip,
    string_array_jiter_value,
    string_array_jiter_value_owned,
    string_array_serde_value,
    true_array_jiter_iter,
    true_array_jiter_skip,
    true_array_jiter_value,
    true_array_serde_value,
    true_object_jiter_iter,
    true_object_jiter_value,
    true_object_serde_value,
    short_numbers_jiter_iter,
    short_numbers_jiter_value,
    short_numbers_serde_value,
    twitter_jiter_value,
    twitter_jiter_value_parse,
    twitter_serde_value,
    canada_jiter_value,
    canada_jiter_value_parse,
    canada_serde_value,
    citm_catalog_jiter_value,
    citm_catalog_jiter_value_parse,
    citm_catalog_serde_value,
);
criterion_main!(benches);
