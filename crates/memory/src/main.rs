//! The most memory `JsonValue::parse` and `serde_json::from_slice::<serde_json::Value>` hold at
//! once while reading each benchmark document, the value they return included.
//!
//! Run from the repository root, after `crates/jiter/benches/prepare_documents.py`:
//!
//! ```bash
//! cargo run --release --manifest-path crates/memory/Cargo.toml
//! ```
#![allow(clippy::print_stdout, clippy::cast_precision_loss)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The documents measured, from `crates/jiter/benches`.
const DOCUMENTS: [&str; 8] = [
    "twitter",
    "citm_catalog",
    "canada",
    "big",
    "medium_response",
    "string_array",
    "floats_array",
    "bigints_array",
];

fn main() {
    println!(
        "{:<20} {:>10} {:>12} {:>12} {:>8}",
        "document", "size", "jiter", "serde_json", "ratio"
    );
    for name in DOCUMENTS {
        let path = format!("crates/jiter/benches/{name}.json");
        let Ok(data) = std::fs::read(&path) else {
            println!("{name:<20} not found at {path}");
            continue;
        };
        let jiter = peak(|| jiter::JsonValue::parse(&data, false).unwrap());
        let serde = peak(|| serde_json::from_slice::<serde_json::Value>(&data).unwrap());
        println!(
            "{name:<20} {:>10} {:>12} {:>12} {:>7.2}x",
            data.len(),
            jiter,
            serde,
            serde as f64 / jiter as f64
        );
    }
}

/// The most bytes allocated at once while `parse` runs, the value it returns included.
fn peak<T>(parse: impl FnOnce() -> T) -> usize {
    let base = HELD.load(Relaxed);
    PEAK.store(base, Relaxed);
    let value = parse();
    let peak = PEAK.load(Relaxed) - base;
    drop(value);
    peak
}

static HELD: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

/// The system's allocator, which records the bytes held and the most held at once.
struct Counting;

impl Counting {
    fn grow(size: usize) {
        let held = HELD.fetch_add(size, Relaxed) + size;
        PEAK.fetch_max(held, Relaxed);
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::grow(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new = unsafe { System.realloc(ptr, layout, new_size) };
        if new.is_null() {
            return new;
        }
        if new == ptr {
            // resized in place
            if new_size >= layout.size() {
                Self::grow(new_size - layout.size());
            } else {
                HELD.fetch_sub(layout.size() - new_size, Relaxed);
            }
        } else {
            // moved: the old block is held until the new one is filled
            Self::grow(new_size);
            HELD.fetch_sub(layout.size(), Relaxed);
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;
