use std::num::NonZeroUsize;
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

use pyo3::exceptions::PyMemoryError;
use pyo3::ffi::compat::{
    PyBytesWriter, PyBytesWriter_Create, PyBytesWriter_Discard, PyBytesWriter_FinishWithSize, PyBytesWriter_GetData,
    PyBytesWriter_Resize,
};
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use jiter::JsonBuffer;

/// The buffer of a `bytes` object that is being made, for a `JsonWriter` to write to, so that the
/// JSON is not copied into the `bytes` once it is written.
pub struct BytesBuffer<'py> {
    py: Python<'py>,
    writer: NonNull<PyBytesWriter>,
    /// The writer's data, `len` bytes that are initialized. Dangling while `len` is zero.
    data: NonNull<u8>,
    len: usize,
}

impl<'py> BytesBuffer<'py> {
    pub fn new(py: Python<'py>) -> Result<Self, PyErr> {
        // SAFETY: the interpreter is attached, and a size of zero is allowed
        let writer = unsafe { PyBytesWriter_Create(0) };
        let writer = NonNull::new(writer).ok_or_else(|| PyErr::fetch(py))?;
        Ok(Self {
            py,
            writer,
            data: NonNull::dangling(),
            len: 0,
        })
    }

    /// The `bytes` object, holding what was written.
    pub fn finish(self) -> Result<Bound<'py, PyBytes>, PyErr> {
        let (py, writer, len) = (self.py, self.writer, self.len);
        // the writer is given up below, whether or not that works
        std::mem::forget(self);
        // SAFETY: `writer` is not used again, and `len` is no more than its size. A `Vec` and so
        // this buffer is never longer than `isize::MAX`.
        let bytes = unsafe { PyBytesWriter_FinishWithSize(writer.as_ptr(), len.cast_signed()) };
        // SAFETY: `bytes` is null with an error set, or a new reference to a `bytes` object
        unsafe { Bound::from_owned_ptr_or_err(py, bytes).map(|bytes| bytes.cast_into_unchecked()) }
    }
}

impl Deref for BytesBuffer<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: `data` is `len` initialized bytes, or dangling with a `len` of zero
        unsafe { std::slice::from_raw_parts(self.data.as_ptr(), self.len) }
    }
}

impl DerefMut for BytesBuffer<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as for `deref`, and the writer is not shared
        unsafe { std::slice::from_raw_parts_mut(self.data.as_ptr(), self.len) }
    }
}

impl JsonBuffer for BytesBuffer<'_> {
    /// What a `PyBytesWriter` holds without allocating.
    const MIN_LEN: usize = 256;

    /// `PyBytesWriter_Resize` allocates ahead of the size it is given.
    const MAX_STEP: NonZeroUsize = NonZeroUsize::new(8 * 1024).unwrap();

    fn extend_zeroed(&mut self, len: usize) {
        let Ok(size) = isize::try_from(len) else {
            AllocationError::unwind(PyMemoryError::new_err(()));
        };
        // SAFETY: the writer is live, and no reference to its data is held across the call
        let resized = unsafe { PyBytesWriter_Resize(self.writer.as_ptr(), size) };
        if resized < 0 {
            AllocationError::unwind(PyErr::take(self.py).unwrap_or_else(|| PyMemoryError::new_err(())));
        }
        // SAFETY: the data is `len` bytes long, of which those after `self.len` are not
        // initialized until they are zeroed here
        unsafe {
            let data: *mut u8 = PyBytesWriter_GetData(self.writer.as_ptr()).cast();
            data.add(self.len).write_bytes(0, len - self.len);
            self.data = NonNull::new_unchecked(data);
        }
        self.len = len;
    }

    fn truncate(&mut self, len: usize) {
        debug_assert!(len <= self.len);
        self.len = len;
    }
}

/// What a [`BytesBuffer`] unwinds with when it cannot be made longer: the error Python raised,
/// which is `MemoryError`. A `JsonWriter` has nowhere to return an error to, so whoever made the
/// buffer has to catch this.
pub struct AllocationError(pub PyErr);

impl AllocationError {
    fn unwind(error: PyErr) -> ! {
        // not a panic, so the panic hook does not report it
        std::panic::resume_unwind(Box::new(Self(error)))
    }
}

impl Drop for BytesBuffer<'_> {
    fn drop(&mut self) {
        // SAFETY: the writer is live, and not used again
        unsafe { PyBytesWriter_Discard(self.writer.as_ptr()) }
    }
}
