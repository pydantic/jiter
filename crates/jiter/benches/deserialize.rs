//! Deserialization benchmarks through `jiter::serde::from_slice`, see the "Deserialization" section
//! of `README.md` in this directory.
//!
//! Every benchmark is named `de_<payload>_<implementation>`:
//!
//! * `de_twitter_struct_*` reads twitter.json into the typed model in `payloads.rs`, which has a
//!   field for every member, so nothing is skipped
//! * `de_twitter_partial_*` reads the same document into a struct with only each status's `id` and
//!   `text`, so every other member is skipped with `deserialize_ignored_any`, most of it nested
//!   objects such as `user`, `entities` and `metadata`
mod documents;
mod payloads;

use std::hint::black_box;

use codspeed_criterion_compat::{Criterion, criterion_group, criterion_main};
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// serde_json is the local comparison baseline and is left out of CodSpeed, as in `main.rs`.
fn skip_under_codspeed() -> bool {
    std::env::var_os("CODSPEED_ENV").is_some()
}

/// The twitter document with only each status's `id` and `text` kept.
#[derive(Debug, PartialEq, Deserialize)]
struct TwitterPartial {
    statuses: Vec<StatusPartial>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct StatusPartial {
    id: u64,
    text: String,
}

/// Benchmark reading `json_data` into `T` with jiter, and locally with serde_json, after checking
/// that the two give the same value.
///
/// # Arguments
///
/// - `c`: where the benchmarks are registered
/// - `payload`: the middle of the benchmark names, `de_<payload>_<implementation>`
/// - `json_data`: the document to read
fn bench_from_slice<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
    c: &mut Criterion,
    payload: &str,
    json_data: &[u8],
) {
    assert_eq!(
        jiter::serde::from_slice::<T>(json_data).unwrap(),
        serde_json::from_slice::<T>(json_data).unwrap(),
        "{payload}: jiter and serde_json differ"
    );
    c.bench_function(&format!("de_{payload}_jiter"), |bench| {
        bench.iter(|| black_box(jiter::serde::from_slice::<T>(black_box(json_data)).unwrap()));
    });
    if !skip_under_codspeed() {
        c.bench_function(&format!("de_{payload}_serde"), |bench| {
            bench.iter(|| black_box(serde_json::from_slice::<T>(black_box(json_data)).unwrap()));
        });
    }
}

fn twitter(c: &mut Criterion) {
    documents::prepare();
    let json_data = std::fs::read("./benches/twitter.json").unwrap();
    bench_from_slice::<payloads::twitter::Twitter>(c, "twitter_struct", &json_data);
    bench_from_slice::<TwitterPartial>(c, "twitter_partial", &json_data);
}

criterion_group!(benches, twitter);
criterion_main!(benches);
