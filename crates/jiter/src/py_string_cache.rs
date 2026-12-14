use std::sync::atomic::{AtomicPtr, Ordering};

use ahash::random_state::RandomState;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyString};

use crate::string_decoder::StringOutput;

#[derive(Debug, Clone, Copy, Default)]
pub enum StringCacheMode {
    #[default]
    All,
    Keys,
    None,
}

impl<'py> FromPyObject<'_, 'py> for StringCacheMode {
    type Error = PyErr;

    fn extract(ob: Borrowed<'_, 'py, PyAny>) -> Result<StringCacheMode, PyErr> {
        if let Ok(bool_mode) = ob.cast::<PyBool>() {
            Ok(bool_mode.is_true().into())
        } else if let Ok(str_mode) = ob.extract::<&str>() {
            match str_mode {
                "all" => Ok(Self::All),
                "keys" => Ok(Self::Keys),
                "none" => Ok(Self::None),
                _ => Err(PyValueError::new_err(
                    "Invalid string cache mode, should be `'all'`, '`keys`', `'none`' or a `bool`",
                )),
            }
        } else {
            Err(PyTypeError::new_err(
                "Invalid string cache mode, should be `'all'`, '`keys`', `'none`' or a `bool`",
            ))
        }
    }
}

impl From<bool> for StringCacheMode {
    fn from(mode: bool) -> Self {
        if mode { Self::All } else { Self::None }
    }
}

/// The string cache a parse works on, taken from the pool on the first cacheable string and
/// returned to it when the parse ends.
#[derive(Default)]
pub(crate) struct StringCacheGuard(Option<Box<PyStringCache>>);

impl Drop for StringCacheGuard {
    fn drop(&mut self) {
        if let Some(cache) = self.0.take() {
            return_string_cache(cache);
        }
    }
}

pub trait StringMaybeCache {
    fn get_key<'py>(
        py: Python<'py>,
        guard: &mut StringCacheGuard,
        string_output: StringOutput<'_, '_>,
    ) -> Bound<'py, PyString>;

    fn get_value<'py>(
        py: Python<'py>,
        guard: &mut StringCacheGuard,
        string_output: StringOutput<'_, '_>,
    ) -> Bound<'py, PyString> {
        Self::get_key(py, guard, string_output)
    }
}

#[inline]
fn guarded_py_string<'py>(py: Python<'py>, guard: &mut StringCacheGuard, s: FlaggedStr<'_>) -> Bound<'py, PyString> {
    if (2..64).contains(&s.as_str().len()) {
        let cache = guard.0.get_or_insert_with(|| take_pooled_cache().unwrap_or_default());
        cache.get_or_insert(py, s)
    } else {
        pystring_fast_new_maybe_ascii(py, s)
    }
}

pub struct StringCacheAll;

impl StringMaybeCache for StringCacheAll {
    fn get_key<'py>(
        py: Python<'py>,
        guard: &mut StringCacheGuard,
        string_output: StringOutput<'_, '_>,
    ) -> Bound<'py, PyString> {
        guarded_py_string(py, guard, FlaggedStr::from(&string_output))
    }
}

pub struct StringCacheKeys;

impl StringMaybeCache for StringCacheKeys {
    fn get_key<'py>(
        py: Python<'py>,
        guard: &mut StringCacheGuard,
        string_output: StringOutput<'_, '_>,
    ) -> Bound<'py, PyString> {
        guarded_py_string(py, guard, FlaggedStr::from(&string_output))
    }

    fn get_value<'py>(
        py: Python<'py>,
        _guard: &mut StringCacheGuard,
        string_output: StringOutput<'_, '_>,
    ) -> Bound<'py, PyString> {
        pystring_fast_new_maybe_ascii(py, FlaggedStr::from(&string_output))
    }
}

pub struct StringNoCache;

impl StringMaybeCache for StringNoCache {
    fn get_key<'py>(
        py: Python<'py>,
        _guard: &mut StringCacheGuard,
        string_output: StringOutput<'_, '_>,
    ) -> Bound<'py, PyString> {
        pystring_fast_new_maybe_ascii(py, FlaggedStr::from(&string_output))
    }
}

/// Each cache is a quarter of a megabyte, so a pool that grew to a large thread count would hold
/// on to that memory for good; when every slot is taken, a returned cache is dropped instead.
const POOL_SLOTS: usize = 8;

/// The string caches no parse is using, parked one per slot as `Box::into_raw`. A parse swaps one
/// out, or builds its own if every slot is empty, and puts it back when it is done, so a cache is
/// only ever reachable from one parse at a time and nothing is held while Python code can run.
///
/// Taking a cache is a single exchange, which is what makes taking one per string affordable for
/// callers of `cached_py_string` that cannot hold onto one. Under the GIL parses never overlap and
/// only the first slot is ever used; on free-threaded builds overlapping parses take different
/// slots and never wait on each other. A slot is only ever written when it is empty, so putting a
/// cache back cannot displace another parse's.
static STRING_CACHE: [AtomicPtr<PyStringCache>; POOL_SLOTS] =
    [const { AtomicPtr::new(std::ptr::null_mut()) }; POOL_SLOTS];

/// Take a cache out of the pool, or `None` if every slot is empty.
fn take_pooled_cache() -> Option<Box<PyStringCache>> {
    for slot in &STRING_CACHE {
        let cache = slot.swap(std::ptr::null_mut(), Ordering::Acquire);
        if !cache.is_null() {
            // SAFETY: a non-null slot holds `Box::into_raw` of a cache no parse is using, and
            // swapping in null is the only way to reach it, so the box is now ours alone.
            return Some(unsafe { Box::from_raw(cache) });
        }
    }
    None
}

/// Put a cache back in the first empty slot, or drop it if the pool is full.
fn return_string_cache(cache: Box<PyStringCache>) {
    let cache = Box::into_raw(cache);
    for slot in &STRING_CACHE {
        if slot
            .compare_exchange(std::ptr::null_mut(), cache, Ordering::Release, Ordering::Relaxed)
            .is_ok()
        {
            return;
        }
    }
    // SAFETY: no slot took the pointer, so it is still ours, and it came from `Box::into_raw`.
    drop(unsafe { Box::from_raw(cache) });
}

/// Hand each pooled cache to `f`, one slot at a time. A cache a parse is using is not in the pool,
/// so it is left alone.
///
/// Each cache goes back into the slot it came from, and only that one slot is empty while `f` runs,
/// so a parse starting meanwhile still finds the other seven rather than building its own.
fn for_each_pooled_cache(mut f: impl FnMut(&mut PyStringCache)) {
    for slot in &STRING_CACHE {
        let cache = slot.swap(std::ptr::null_mut(), Ordering::Acquire);
        if cache.is_null() {
            continue;
        }
        // SAFETY: as in `take_pooled_cache`.
        let mut cache = unsafe { Box::from_raw(cache) };
        f(&mut cache);
        let cache = Box::into_raw(cache);
        if slot
            .compare_exchange(std::ptr::null_mut(), cache, Ordering::Release, Ordering::Relaxed)
            .is_err()
        {
            // a parse put its own cache in this slot while we held ours
            // SAFETY: no slot took the pointer, so it is still ours, and it came from `Box::into_raw`.
            drop(unsafe { Box::from_raw(cache) });
        }
    }
}

/// The number of entries in the string caches no parse is using.
pub fn cache_usage() -> usize {
    let mut usage = 0;
    for_each_pooled_cache(|cache| usage += cache.usage());
    usage
}

/// Clear the string caches no parse is using; a cache in use by a parse is left as it is.
pub fn cache_clear() {
    for_each_pooled_cache(PyStringCache::clear);
}

/// Create a cached Python `str` from a string slice
#[inline]
pub fn cached_py_string<'py>(py: Python<'py>, s: &str) -> Bound<'py, PyString> {
    cached_py_string_maybe_ascii(py, FlaggedStr::new(s))
}

/// Create a cached Python `str` from a string slice.
///
/// # Safety
///
/// Caller must pass ascii-only string.
#[inline]
pub unsafe fn cached_py_string_ascii<'py>(py: Python<'py>, s: &str) -> Bound<'py, PyString> {
    // SAFETY: the caller guarantees that `s` is ASCII only.
    cached_py_string_maybe_ascii(py, unsafe { FlaggedStr::ascii(s) })
}

fn cached_py_string_maybe_ascii<'py>(py: Python<'py>, s: FlaggedStr<'_>) -> Bound<'py, PyString> {
    // from tests, 0 and 1 character strings are faster not cached
    if (2..64).contains(&s.as_str().len()) {
        let mut cache = take_pooled_cache().unwrap_or_default();
        let py_string = cache.get_or_insert(py, s);
        return_string_cache(cache);
        py_string
    } else {
        pystring_fast_new_maybe_ascii(py, s)
    }
}

/// A string with a flag saying whether it is known to be ASCII only, which selects the faster way
/// of building a Python `str`. The flag can only be set through an `unsafe` constructor or from a
/// [`StringOutput`], so the functions that take one are safe.
mod flagged_str {
    use crate::string_decoder::StringOutput;

    #[derive(Clone, Copy)]
    pub struct FlaggedStr<'a> {
        s: &'a str,
        // SAFETY: only true when `s` is known to be ASCII only
        ascii_only: bool,
    }

    impl<'a> FlaggedStr<'a> {
        /// A string that may hold anything.
        pub fn new(s: &'a str) -> Self {
            Self { s, ascii_only: false }
        }

        /// # Safety
        ///
        /// `s` must be ASCII only.
        pub unsafe fn ascii(s: &'a str) -> Self {
            Self { s, ascii_only: true }
        }

        pub fn as_str(self) -> &'a str {
            self.s
        }

        pub fn ascii_only(self) -> bool {
            self.ascii_only
        }
    }

    impl<'a> From<&StringOutput<'a, '_>> for FlaggedStr<'a> {
        fn from(output: &StringOutput<'a, '_>) -> Self {
            Self {
                s: output.as_str(),
                // `StringOutput` guarantees that its flag matches its contents
                ascii_only: output.ascii_only(),
            }
        }
    }
}

use flagged_str::FlaggedStr;

// Capacity should be a power of 2 so the compiler can convert `%` to a right shift below
// Using a smaller number here (e.g. 1024) seems to be faster in many cases than a larger number (like 65536)
const CAPACITY: usize = 16_384;
type Entry = Option<(u64, Py<PyString>)>;

/// This is a Fully associative cache with LRU replacement policy.
/// See https://en.wikipedia.org/wiki/Cache_placement_policies#Fully_associative_cache
#[derive(Debug)]
struct PyStringCache {
    entries: Box<[Entry; CAPACITY]>,
    hash_builder: RandomState,
}

const ARRAY_REPEAT_VALUE: Entry = None;

impl Default for PyStringCache {
    fn default() -> Self {
        Self {
            // Make sure we don't allocate a large array on the stack (e.g. using `Box::new([ARRAY_REPEAT_VALUE; CAPACITY])`)
            // to avoid potential stack overflows.
            // Note: we might want to use `Box::<[Entry; CAPACITY]>::new_zeroed()` if we ever bump the MSRV above 1.92,
            // given that `Entry` can be used as a niche optimization.
            entries: std::iter::repeat_with(|| ARRAY_REPEAT_VALUE)
                .take(CAPACITY)
                .collect::<Vec<_>>()
                .into_boxed_slice()
                .try_into()
                .unwrap(),
            #[cfg(not(codspeed))]
            hash_builder: RandomState::default(),
            #[cfg(codspeed)]
            hash_builder: RandomState::with_seeds(1, 2, 3, 4),
        }
    }
}

impl PyStringCache {
    /// Lookup the cache for an entry with the given string. If it exists, return it.
    /// If it is not set or has a different string, insert it and return it.
    fn get_or_insert<'py>(&mut self, py: Python<'py>, flagged: FlaggedStr<'_>) -> Bound<'py, PyString> {
        let s = flagged.as_str();
        let hash = self.hash_builder.hash_one(s);

        let hash_index = hash as usize % CAPACITY;

        let set_entry = |entry: &mut Entry| {
            let py_str = pystring_fast_new_maybe_ascii(py, flagged);
            if let Some((_, old_py_str)) = entry.replace((hash, py_str.clone().unbind())) {
                // micro-optimization: bind the old entry before dropping it so that PyO3 can
                // fast-path the drop (Bound::drop is faster than Py::drop)
                drop(old_py_str.into_bound(py));
            }
            py_str
        };

        // we try up to 5 contiguous slots to find a match or an empty slot
        for index in hash_index..hash_index.wrapping_add(5) {
            if let Some(entry) = self.entries.get_mut(index) {
                if let Some((entry_hash, py_str_ob)) = entry {
                    // to avoid a string comparison, we first compare the hashes
                    if *entry_hash == hash {
                        // if the hashes match, we compare the strings to be absolutely sure - as a hashmap would do
                        if py_str_ob.bind(py) == s {
                            // the strings matched, return the cached string object
                            return py_str_ob.bind(py).to_owned();
                        }
                    }
                } else {
                    // we got to an empty entry, use it
                    return set_entry(entry);
                }
            } else {
                // we reached the end of entries, break
                break;
            }
        }
        // we tried all 5 slots (or got to the end of entries) without finding a match
        // or an empty slot, make this LRU by replacing the first entry
        let entry = self.entries.get_mut(hash_index).unwrap();
        set_entry(entry)
    }

    /// get the number of entries in the cache that are set
    fn usage(&self) -> usize {
        self.entries.iter().filter(|e| e.is_some()).count()
    }

    /// clear the cache by resetting all entries to `None`
    fn clear(&mut self) {
        self.entries.fill_with(|| None);
    }
}

/// Create a new Python `str` from a string slice, with a fast path for ASCII strings
fn pystring_fast_new_maybe_ascii<'py>(py: Python<'py>, s: FlaggedStr<'_>) -> Bound<'py, PyString> {
    if s.ascii_only() {
        // SAFETY: the flag is only set on a string that is ASCII only
        unsafe { pystring_ascii_new(py, s.as_str()) }
    } else {
        PyString::new(py, s.as_str())
    }
}

/// Faster creation of PyString from an ASCII string, inspired by
/// <https://github.com/ijl/orjson/blob/3.10.0/src/str/create.rs#L41>
///
/// # Safety
///
/// `s` must be ASCII only
pub unsafe fn pystring_ascii_new<'py>(py: Python<'py>, s: &str) -> Bound<'py, PyString> {
    unsafe {
        #[cfg(not(any(PyPy, GraalPy, Py_LIMITED_API)))]
        {
            if s.len() <= 1 {
                return PyString::new(py, s);
            }
            // SAFETY: `PyUnicode_New` returns a new owned reference or null. Converting it to a
            // `Bound` immediately ensures an allocation failure is handled before dereferencing it.
            let py_string = Bound::from_owned_ptr(py, pyo3::ffi::PyUnicode_New(s.len() as isize, 127));
            let ptr = py_string.as_ptr();
            // see https://github.com/pydantic/jiter/pull/72#discussion_r1545485907
            debug_assert_eq!(pyo3::ffi::PyUnicode_KIND(ptr), pyo3::ffi::PyUnicode_1BYTE_KIND);
            let data_ptr = pyo3::ffi::PyUnicode_DATA(ptr).cast();
            // SAFETY: the caller guarantees that `s` is ASCII, so `PyUnicode_New` allocated a
            // writable one-byte buffer containing `s.len()` bytes followed by a null terminator.
            core::ptr::copy_nonoverlapping(s.as_ptr(), data_ptr, s.len());
            core::ptr::write(data_ptr.add(s.len()), 0);
            py_string.cast_into_unchecked()
        }

        #[cfg(any(PyPy, GraalPy, Py_LIMITED_API))]
        {
            PyString::new(py, s)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hit takes an equal string, not just an equal hash: with every slot a string can land in
    /// already holding another string under its hash, a lookup must still return the string asked
    /// for, and go on doing so.
    #[test]
    fn equal_hash_is_not_a_hit() {
        Python::initialize();
        Python::attach(|py| {
            let mut cache = PyStringCache::default();
            for (wanted, ascii_only) in [("group:tkim2bobgfja6gmln7n", true), ("group:\u{e9}", false)] {
                let hash = cache.hash_builder.hash_one(wanted);
                let first = hash as usize % CAPACITY;
                for entry in cache.entries.iter_mut().skip(first).take(5) {
                    *entry = Some((hash, PyString::new(py, "admin").unbind()));
                }
                let flagged = if ascii_only {
                    // SAFETY: `ascii_only` matches `wanted`.
                    unsafe { FlaggedStr::ascii(wanted) }
                } else {
                    FlaggedStr::new(wanted)
                };
                let got = cache.get_or_insert(py, flagged);
                assert_eq!(got.to_str().unwrap(), wanted);
                let again = cache.get_or_insert(py, flagged);
                assert!(got.is(&again), "the string asked for should now be the cached one");
                // SAFETY: "admin" is ASCII only.
                let admin = cache.get_or_insert(py, unsafe { FlaggedStr::ascii("admin") });
                assert_eq!(admin.to_str().unwrap(), "admin");
            }
        });
    }

    /// The pool must hand back every cache it is given, keep only as many as it has slots, and be
    /// empty again once they are all taken out. Nothing here needs the interpreter: a cache that
    /// has held no strings owns no Python objects.
    #[test]
    fn pool_keeps_at_most_its_slots() {
        // more caches than there are slots, all live at once
        let taken: Vec<Box<PyStringCache>> = (0..POOL_SLOTS + 2)
            .map(|_| take_pooled_cache().unwrap_or_default())
            .collect();
        assert!(
            take_pooled_cache().is_none(),
            "the pool should be empty while they are out"
        );

        for cache in taken {
            return_string_cache(cache);
        }
        let held = STRING_CACHE
            .iter()
            .filter(|slot| !slot.load(Ordering::Relaxed).is_null())
            .count();
        assert_eq!(held, POOL_SLOTS, "the pool keeps a slotful and drops the rest");

        // and what it kept still works: each one interns a string and hands the same object back
        let mut again: Vec<Box<PyStringCache>> = (0..POOL_SLOTS).map(|_| take_pooled_cache().unwrap()).collect();
        assert!(take_pooled_cache().is_none(), "taking them all leaves it empty");
        Python::initialize();
        Python::attach(|py| {
            for (i, cache) in again.iter_mut().enumerate() {
                let text = format!("slot number {i}");
                // SAFETY: `text` is ASCII only.
                let flagged = unsafe { FlaggedStr::ascii(&text) };
                let first = cache.get_or_insert(py, flagged);
                assert_eq!(first.to_str().unwrap(), text);
                let second = cache.get_or_insert(py, flagged);
                assert!(first.is(&second), "a second lookup should hit the entry just made");
                assert_eq!(cache.usage(), 1);
            }
        });
        for cache in again {
            return_string_cache(cache);
        }
        assert_eq!(cache_usage(), POOL_SLOTS, "every cache came back holding its string");
        cache_clear();
        assert_eq!(cache_usage(), 0);
    }
}
