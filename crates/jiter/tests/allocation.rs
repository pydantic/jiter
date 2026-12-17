//! What the serializers do when a `Vec` cannot be made longer, at each place they write to one.
//!
//! This is a test binary of its own because it replaces the allocator, with one that can be told
//! to refuse.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Debug;

use serde::{Serialize, Serializer};

use jiter::serde::{Error, to_vec, to_vec_pretty, write_to_vec, write_to_vec_pretty};
use jiter::{JsonValue, JsonWriter};

/// The system's allocator, which fails any allocation of a size in [`REFUSED`].
struct Limited;

thread_local! {
    /// The least and the most of the sizes that the current thread cannot allocate.
    static REFUSED: Cell<(usize, usize)> = const { Cell::new(NOTHING) };
}

/// A range of sizes with none in it.
const NOTHING: (usize, usize) = (usize::MAX, 0);

fn allowed(size: usize) -> bool {
    // a thread that is ending can allocate anything
    REFUSED
        .try_with(|refused| {
            let (least, most) = refused.get();
            size < least || size > most
        })
        .unwrap_or(true)
}

// SAFETY: every allocation is the system allocator's, or a failure, which a caller has to handle
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if allowed(layout.size()) {
            // SAFETY: the caller's guarantees are those `System` asks for
            unsafe { System.alloc(layout) }
        } else {
            std::ptr::null_mut()
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as for `alloc`
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if allowed(new_size) {
            // SAFETY: as for `alloc`
            unsafe { System.realloc(ptr, layout, new_size) }
        } else {
            std::ptr::null_mut()
        }
    }
}

#[global_allocator]
static ALLOCATOR: Limited = Limited;

/// Run `f` while no allocation of more than `limit` bytes succeeds.
fn with_limit<T>(limit: usize, f: impl FnOnce() -> T) -> T {
    REFUSED.set((limit + 1, usize::MAX));
    let result = f();
    REFUSED.set(NOTHING);
    result
}

/// The capacity of the `Vec` that each case writes to, which cannot be made longer.
const CAPACITY: usize = 1024;

/// The least capacity that the `Vec` is given when it is made longer, which is refused. Anything
/// smaller is allowed, since the test harness and the standard library allocate too.
const GROWN: usize = 2 * CAPACITY;

/// How many bytes are in the `Vec` before the JSON, one case for each.
fn prefixes() -> impl Iterator<Item = usize> {
    0..CAPACITY - 100
}

/// Serialize `value` into a `Vec` that runs out of room at each place in the JSON in turn, so
/// that each write of `value` is the one that fails in some case.
///
/// `value` has to be written as less than 800 bytes.
#[track_caller]
fn fails_everywhere<T: Serialize + Debug>(value: &T) {
    // enough before `value` that the room runs out in all of it, and enough after it that the
    // `Vec` is always too short
    let padded = ("before ".repeat(15), value, "after ".repeat(200));
    let compact = serde_json::to_vec(&padded).unwrap();
    let pretty = serde_json::to_vec_pretty(&padded).unwrap();
    assert!(compact.len() > CAPACITY && serde_json::to_vec(value).unwrap().len() < 800);

    for prefix in prefixes() {
        for indented in [false, true] {
            let mut buf = Vec::with_capacity(CAPACITY);
            buf.resize(prefix, b' ');
            let result = with_limit(GROWN - 1, || {
                if indented {
                    write_to_vec_pretty(&mut buf, &padded)
                } else {
                    write_to_vec(&mut buf, &padded)
                }
            });
            let error = result.unwrap_err();
            assert!(matches!(error, Error::Allocation(_)), "{error:?} for {value:?}");
            // the `Vec` is as it was
            assert_eq!(buf.len(), prefix);
            assert!(buf.iter().all(|&byte| byte == b' '));
        }
    }
    // and with room, it is what serde_json writes
    assert_eq!(to_vec(&padded).unwrap(), compact, "{value:?}");
    assert_eq!(to_vec_pretty(&padded).unwrap(), pretty, "{value:?}");
}

#[derive(Debug, Serialize)]
struct Unit;

#[derive(Debug, Serialize)]
struct Newtype(u8);

#[derive(Debug, Serialize)]
struct TupleStruct(u8, bool);

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Key {
    A,
    B,
}

#[derive(Debug, Serialize)]
enum Variant {
    Unit,
    Newtype(u8),
    Tuple(u8, bool),
    Struct { a: u8, b: bool },
}

/// Written with `serialize_bytes`, which a `Vec<u8>` is not.
#[derive(Debug)]
struct Bytes(&'static [u8]);

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(self.0)
    }
}

#[derive(Debug, Serialize)]
struct Scalars {
    bools: [bool; 2],
    i8: [i8; 2],
    i16: [i16; 2],
    i32: [i32; 2],
    i64: [i64; 2],
    i128: [i128; 3],
    u8: [u8; 2],
    u16: [u16; 2],
    u32: [u32; 2],
    u64: [u64; 2],
    u128: [u128; 3],
    f32: [f32; 4],
    f64: [f64; 5],
    chars: [char; 3],
    strings: [&'static str; 4],
    bytes: [Bytes; 2],
    options: [Option<u8>; 2],
    units: [(); 2],
}

fn scalars() -> Scalars {
    Scalars {
        bools: [true, false],
        i8: [0, i8::MIN],
        i16: [7, i16::MIN],
        i32: [-1234, i32::MIN],
        i64: [123_456_789, i64::MIN],
        i128: [5, -6, i128::MIN],
        u8: [0, u8::MAX],
        u16: [7, u16::MAX],
        u32: [1234, u32::MAX],
        u64: [123_456_789_012, u64::MAX],
        u128: [5, 6, u128::MAX],
        f32: [1.0, 0.1, f32::NAN, 1e30],
        f64: [1.0, -2.5, 0.1 + 0.2, f64::INFINITY, 1e300],
        chars: ['a', '"', '\u{1f600}'],
        strings: [
            "",
            "short",
            "a \"quoted\" line\n",
            "not so short, without anything to escape",
        ],
        bytes: [Bytes(b""), Bytes(b"\x00\xff")],
        options: [None, Some(1)],
        units: [(), ()],
    }
}

#[derive(Debug, Serialize)]
struct Compounds {
    unit_struct: [Unit; 2],
    newtype_struct: [Newtype; 2],
    tuple_struct: [TupleStruct; 2],
    tuple: [(u8, bool); 2],
    seq: [Vec<u8>; 3],
    variants: [Variant; 8],
    map: [BTreeMap<&'static str, u8>; 3],
    nested: Vec<Vec<Vec<BTreeMap<&'static str, Vec<u8>>>>>,
}

fn compounds() -> Compounds {
    Compounds {
        unit_struct: [Unit, Unit],
        newtype_struct: [Newtype(1), Newtype(2)],
        tuple_struct: [TupleStruct(1, true), TupleStruct(2, false)],
        tuple: [(1, true), (2, false)],
        seq: [vec![], vec![1], vec![1, 2, 3]],
        variants: [
            Variant::Unit,
            Variant::Unit,
            Variant::Newtype(1),
            Variant::Newtype(2),
            Variant::Tuple(1, true),
            Variant::Tuple(2, false),
            Variant::Struct { a: 1, b: true },
            Variant::Struct { a: 2, b: false },
        ],
        map: [
            BTreeMap::new(),
            BTreeMap::from([("a", 1)]),
            BTreeMap::from([("a", 1), ("b", 2)]),
        ],
        nested: vec![
            vec![],
            vec![vec![]],
            vec![vec![BTreeMap::from([("a", vec![]), ("b", vec![1])])]],
        ],
    }
}

/// A map with keys of each type that can be one.
#[derive(Debug, Serialize)]
struct Keys {
    strings: BTreeMap<&'static str, u8>,
    bools: BTreeMap<bool, u8>,
    i8: BTreeMap<i8, u8>,
    i16: BTreeMap<i16, u8>,
    i32: BTreeMap<i32, u8>,
    i64: BTreeMap<i64, u8>,
    i128: BTreeMap<i128, u8>,
    u8: BTreeMap<u8, u8>,
    u16: BTreeMap<u16, u8>,
    u32: BTreeMap<u32, u8>,
    u64: BTreeMap<u64, u8>,
    u128: BTreeMap<u128, u8>,
    chars: BTreeMap<char, u8>,
    variants: BTreeMap<Key, u8>,
    options: BTreeMap<Option<u8>, u8>,
}

fn keys() -> Keys {
    Keys {
        strings: BTreeMap::from([("", 1), ("a\n", 2)]),
        bools: BTreeMap::from([(false, 1), (true, 2)]),
        i8: BTreeMap::from([(i8::MIN, 1), (1, 2)]),
        i16: BTreeMap::from([(i16::MIN, 1), (1, 2)]),
        i32: BTreeMap::from([(i32::MIN, 1), (1, 2)]),
        i64: BTreeMap::from([(i64::MIN, 1), (1, 2)]),
        i128: BTreeMap::from([(i128::MIN, 1), (1, 2)]),
        u8: BTreeMap::from([(0, 1), (u8::MAX, 2)]),
        u16: BTreeMap::from([(0, 1), (u16::MAX, 2)]),
        u32: BTreeMap::from([(0, 1), (u32::MAX, 2)]),
        u64: BTreeMap::from([(0, 1), (u64::MAX, 2)]),
        u128: BTreeMap::from([(0, 1), (u128::MAX, 2)]),
        chars: BTreeMap::from([('a', 1), ('\u{e9}', 2)]),
        variants: BTreeMap::from([(Key::A, 1), (Key::B, 2)]),
        options: BTreeMap::from([(Some(1), 1), (Some(2), 2)]),
    }
}

/// Keys that are floats, which have no order to be the keys of a `BTreeMap` by.
#[derive(Debug)]
struct FloatKeys;

impl Serialize for FloatKeys {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(None)?;
        for key in [1.0f64, 2.5, 0.1, 1e300] {
            map.serialize_entry(&key, &1u8)?;
        }
        for key in [1.0f32, 2.5, 0.1, 1e30] {
            map.serialize_entry(&key, &2u8)?;
        }
        map.end()
    }
}

#[test]
fn serde_scalars() {
    fails_everywhere(&scalars());
}

#[test]
fn serde_compounds() {
    fails_everywhere(&compounds());
}

#[test]
fn serde_keys() {
    fails_everywhere(&keys());
    fails_everywhere(&FloatKeys);
}

/// `to_vec` and its like reserve the first of the room with the writer, so cannot allocate at
/// all here.
#[test]
fn nothing_can_be_allocated() {
    let error = with_limit(100, || to_vec(&1)).unwrap_err();
    assert!(matches!(error, Error::Allocation(_)), "{error:?}");
    let error = with_limit(100, || to_vec_pretty(&[1])).unwrap_err();
    assert!(matches!(error, Error::Allocation(_)), "{error:?}");
    let error = with_limit(100, || jiter::serde::to_string(&"a")).unwrap_err();
    assert!(matches!(error, Error::Allocation(_)), "{error:?}");
}

/// A string longer than the step a `Vec` is made longer by is written a step at a time, each of
/// which can fail.
#[test]
fn long_string() {
    let string = "long ".repeat(10_000);
    let mut failed = 0;
    for limit in [100, 2_000, 10_000, 20_000, 40_000, 200_000] {
        let mut buf = Vec::with_capacity(CAPACITY);
        if let Err(error) = with_limit(limit, || write_to_vec(&mut buf, &string)) {
            assert!(matches!(error, Error::Allocation(_)), "{error:?}");
            assert!(buf.is_empty());
            failed += 1;
        } else {
            assert_eq!(buf.len(), string.len() + 2);
        }
    }
    assert_eq!(failed, 5);
}

#[test]
fn json_value() {
    let json = serde_json::to_vec(&("before", scalars(), compounds(), "after ".repeat(200))).unwrap();
    // without the floats that are not JSON, which were written as `null`
    let value = JsonValue::parse(&json, false).unwrap();
    for prefix in prefixes() {
        for indented in [false, true] {
            let mut buf = Vec::with_capacity(CAPACITY);
            buf.resize(prefix, b' ');
            let result = with_limit(GROWN - 1, || {
                if indented {
                    let mut writer = JsonWriter::pretty(&mut buf, 2);
                    let result = value.write_json(&mut writer);
                    writer.finish();
                    result
                } else {
                    let mut writer = JsonWriter::new(&mut buf);
                    let result = value.write_json(&mut writer);
                    writer.finish();
                    result
                }
            });
            result.unwrap_err();
            assert!(buf[..prefix].iter().all(|&byte| byte == b' '));
        }
    }
    assert_eq!(value.to_json(), json);

    for indented in [false, true] {
        // only the first of the JSON's room is refused, which is 1024 bytes: reporting a panic
        // allocates too, and has to be able to
        REFUSED.set((1024, 1024));
        let panic = std::panic::catch_unwind(|| {
            if indented {
                value.to_json_pretty(2)
            } else {
                value.to_json()
            }
        });
        REFUSED.set(NOTHING);
        let message = panic.unwrap_err();
        let message = message.downcast_ref::<String>().unwrap();
        assert!(
            message.starts_with("cannot allocate the memory for the JSON: "),
            "{message}"
        );
    }
}
