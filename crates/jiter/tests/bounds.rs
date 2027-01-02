//! Time and memory grow in proportion to the input, for documents built to make a parser do more
//! work per byte than usual: duplicate keys, long strings of escapes, many big integers, nesting
//! at the depth limit, and documents that are cut off or wrong at the end. Several vulnerabilities
//! in other JSON libraries were quadratic time or memory on input of this kind.
//!
//! This is a test binary of its own because it replaces the allocator, with one that records the
//! most memory the current thread held at once.
#![allow(clippy::print_stdout, clippy::cast_precision_loss)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write as _;
use std::hint::black_box;
use std::time::{Duration, Instant};

use jiter::{Jiter, JsonValue, PartialMode};

/// The system's allocator, which counts what the current thread holds.
struct Counting;

thread_local! {
    /// The bytes the current thread holds, and the most it has held since [`peak_memory`] reset it.
    static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}

fn record(change: isize) {
    // a thread that is ending isn't measured
    let _ = HELD.try_with(|held| {
        let (now, peak) = held.get();
        let now = now + change;
        held.set((now, peak.max(now)));
    });
}

// SAFETY: every allocation is the system allocator's
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's guarantees are those `System` asks for
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(layout.size().cast_signed());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(-layout.size().cast_signed());
        // SAFETY: as for `alloc`
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as for `alloc`
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            record(new_size.cast_signed() - layout.size().cast_signed());
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The most memory `f` held at once, beyond what was held when it was called.
fn peak_memory(f: impl FnOnce()) -> usize {
    let start = HELD.with(|held| {
        let (now, _) = held.get();
        held.set((now, now));
        now
    });
    f();
    let (_, peak) = HELD.with(Cell::get);
    (peak - start).unsigned_abs()
}

/// The shortest of several runs of `f`, the one least disturbed by anything else on the machine.
fn fastest(f: impl Fn()) -> Duration {
    (0..7)
        .map(|_| {
            let start = Instant::now();
            f();
            start.elapsed()
        })
        .min()
        .unwrap()
}

/// A document made `n` times bigger by repeating something in it, and whether it is valid.
struct Case {
    name: &'static str,
    build: fn(usize) -> String,
    valid: bool,
}

const CASES: &[Case] = &[
    Case {
        name: "one key repeated",
        build: |n| format!("{{{}\"a\": 1}}", r#""a": 1, "#.repeat(n)),
        valid: true,
    },
    Case {
        name: "distinct keys",
        build: |n| {
            let mut json = String::from("{");
            for i in 0..n {
                write!(json, r#""key{i}": {i}, "#).unwrap();
            }
            json + r#""last": 0}"#
        },
        valid: true,
    },
    Case {
        name: "array of zeros",
        build: |n| format!("[{}0]", "0,".repeat(n)),
        valid: true,
    },
    Case {
        name: "string of escapes",
        build: |n| format!(r#""{}""#, r"\n\u00e9\ud83d\ude00".repeat(n)),
        valid: true,
    },
    Case {
        name: "string of non-ASCII",
        build: |n| format!(r#""{}""#, "é😀ü".repeat(n)),
        valid: true,
    },
    Case {
        name: "big integers",
        build: |n| format!("[{}1]", format!("{},", "9".repeat(4000)).repeat(n.div_ceil(400))),
        valid: true,
    },
    Case {
        name: "floats",
        build: |n| format!("[{}1]", "1.2345678901234567e-300,".repeat(n)),
        valid: true,
    },
    Case {
        name: "nesting at the limit",
        build: |n| {
            let nested = format!("{}{}", "[".repeat(199), "]".repeat(199));
            format!("[{}[]]", format!("{nested},").repeat(n.div_ceil(100)))
        },
        valid: true,
    },
    Case {
        name: "objects nested at the limit",
        build: |n| {
            let nested = format!("{}1{}", r#"{"a":"#.repeat(199), "}".repeat(199));
            format!("[{}1]", format!("{nested},").repeat(n.div_ceil(400)))
        },
        valid: true,
    },
    Case {
        name: "whitespace",
        build: |n| format!("[{}1]", " \n\t\r".repeat(n)),
        valid: true,
    },
    Case {
        name: "cut off in a string",
        build: |n| format!(r#"[{}"abc"#, r#""abc", "#.repeat(n)),
        valid: false,
    },
    Case {
        name: "cut off in an object",
        build: |n| format!("{{{}", r#""a": [1, {"b": 2}], "#.repeat(n)),
        valid: false,
    },
    Case {
        name: "wrong at the end",
        build: |n| format!("[{}x]", r#"{"a": "b"}, "#.repeat(n)),
        valid: false,
    },
    Case {
        name: "too deep",
        build: |n| "[".repeat(n),
        valid: false,
    },
];

/// A way of reading a document, and its name.
type Reader = (&'static str, fn(&[u8]));

/// The ways a document is read, each of which must stay in proportion.
const READERS: &[Reader] = &[
    ("JsonValue::parse", |data| {
        let _ = black_box(JsonValue::parse(data, false));
    }),
    ("JsonValue::parse in partial mode", |data| {
        let _ = black_box(JsonValue::parse_with_config(data, false, PartialMode::TrailingStrings));
    }),
    ("Jiter::next_skip", |data| {
        let mut jiter = Jiter::new(data);
        let _ = black_box(jiter.next_skip().and_then(|()| jiter.finish()));
    }),
    #[cfg(feature = "serde")]
    ("jiter::serde::from_slice", |data| {
        let _ = black_box(jiter::serde::from_slice::<serde::de::IgnoredAny>(data));
    }),
];

/// How many times bigger the large document is than the small one.
const SCALE: usize = 16;

/// `n` for the small document.
const SMALL: usize = 10_000;

/// Time and memory may grow by up to this many times [`SCALE`]. Linear growth is 1, quadratic
/// growth is [`SCALE`]; the margin is for noise in the timing, and for the memory of the small
/// document being little more than fixed costs.
const ALLOWED: f64 = 3.0;

/// The most memory a reader may hold, as a multiple of the input's length.
const MEMORY_PER_BYTE: usize = 64;

#[test]
fn time_grows_with_the_input() {
    let mut failures = Vec::new();
    for case in CASES {
        let small = (case.build)(SMALL);
        let large = (case.build)(SMALL * SCALE);
        assert_eq!(
            JsonValue::parse(large.as_bytes(), false).is_ok(),
            case.valid,
            "{}",
            case.name
        );
        for (reader, read) in READERS {
            let small_time = fastest(|| read(small.as_bytes()));
            let large_time = fastest(|| read(large.as_bytes()));
            // the input grew by this much
            let size_ratio = large.len() as f64 / small.len() as f64;
            let ratio = large_time.as_secs_f64() / small_time.as_secs_f64().max(1e-6);
            println!(
                "{}, {reader}: {small_time:?} then {large_time:?}, {ratio:.1}x",
                case.name
            );
            if ratio > size_ratio * ALLOWED {
                failures.push(format!(
                    "{}, {reader}: {small_time:?} for {} bytes, {large_time:?} for {} bytes",
                    case.name,
                    small.len(),
                    large.len()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "time grew faster than the input:\n{}",
        failures.join("\n")
    );
}

/// A big array is not copied when it is complete, if no enclosing array has a value before it: its values would be in
/// memory twice.
#[test]
fn big_array_is_not_copied() {
    const COUNT: usize = 40_000;
    let json = format!(r#"[{{"data": [{}]}}]"#, vec!["1"; COUNT].join(", "));
    let held = peak_memory(|| {
        black_box(JsonValue::parse(json.as_bytes(), false).unwrap());
    });
    // a `Vec` that grows has room for a power of two
    let needed = COUNT.next_power_of_two() * size_of::<JsonValue>();
    assert!(held < needed * 5 / 4, "{held} bytes, where its values need {needed}");
}

#[test]
fn memory_grows_with_the_input() {
    let mut failures = Vec::new();
    for case in CASES {
        let small = (case.build)(SMALL);
        let large = (case.build)(SMALL * SCALE);
        for (reader, read) in READERS {
            let small_memory = peak_memory(|| read(small.as_bytes()));
            let large_memory = peak_memory(|| read(large.as_bytes()));
            println!(
                "{}, {reader}: {small_memory} bytes for {}, {large_memory} bytes for {}",
                case.name,
                small.len(),
                large.len()
            );
            let size_ratio = large.len() as f64 / small.len() as f64;
            if large_memory as f64 > small_memory.max(4096) as f64 * size_ratio * ALLOWED {
                failures.push(format!(
                    "{}, {reader}: grew from {small_memory} to {large_memory} bytes",
                    case.name
                ));
            }
            if large_memory > large.len() * MEMORY_PER_BYTE {
                failures.push(format!(
                    "{}, {reader}: {large_memory} bytes for {} bytes of input",
                    case.name,
                    large.len()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "memory grew faster than the input:\n{}",
        failures.join("\n")
    );
}
