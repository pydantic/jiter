use std::collections::TryReserveError;
use std::num::NonZeroUsize;

/// A push-style JSON writer, appending JSON to a `Vec<u8>`.
///
/// Values are written in document order: [`write_key`](Self::write_key) before each value of an
/// object, [`start_array`](Self::start_array) and [`end_array`](Self::end_array) around the
/// elements of an array. The writer puts the commas in. It does not check that the calls describe
/// a well formed document, an unbalanced sequence of calls gives malformed JSON.
///
/// [`finish`](Self::finish) has to be called once the value is written, until then the contents
/// of the `Vec` are unspecified.
///
/// Each method that writes returns an error if the buffer cannot be made longer, which for a
/// `Vec` is when the memory cannot be allocated. The document is incomplete after that, and the
/// writer should only be finished or dropped.
///
/// [`new`](JsonWriter::new) gives a writer of compact JSON, [`pretty`](JsonWriter::pretty) one
/// of indented JSON, and [`with_format`](JsonWriter::with_format) one of a [`CustomFormat`].
///
/// A writer writes a few bytes ahead of the JSON. A `Vec` with spare capacity for the JSON and
/// [`ROOM`](JsonBuffer::ROOM) bytes more is not reallocated, one with capacity for the JSON
/// alone is.
///
/// ```
/// use jiter::JsonWriter;
///
/// let mut json = Vec::new();
/// let mut writer = JsonWriter::new(&mut json);
/// writer.start_object().unwrap();
/// writer.write_key("name").unwrap();
/// writer.write_str("jiter").unwrap();
/// writer.write_key("versions").unwrap();
/// writer.start_array().unwrap();
/// writer.write_u64(1).unwrap();
/// writer.write_f64(2.5).unwrap();
/// writer.end_array().unwrap();
/// writer.end_object().unwrap();
/// writer.finish();
/// assert_eq!(json, br#"{"name":"jiter","versions":[1,2.5]}"#);
/// ```
#[derive(Debug)]
pub struct JsonWriter<'a, F = CompactFormat, B = Vec<u8>> {
    /// Every byte of `buf` is initialized, the JSON written so far is `buf[..pos]`.
    buf: &'a mut B,
    pos: usize,
    /// The length `buf` had when the writer was created.
    start: usize,
    format: F,
}

impl<'a, B: JsonBuffer> JsonWriter<'a, CompactFormat, B> {
    /// Create a writer which appends a compact JSON value to `buf`.
    pub fn new(buf: &'a mut B) -> Self {
        Self::with_format(buf, CompactFormat)
    }
}

impl<'a, B: JsonBuffer> JsonWriter<'a, PrettyFormat, B> {
    /// Create a writer which appends an indented JSON value to `buf`.
    ///
    /// Each array element and object member is on a line of its own and there is a space after
    /// the `:` of a key, as `serde_json::to_vec_pretty` has it. Empty arrays and objects are
    /// `[]` and `{}`.
    ///
    /// # Arguments
    ///
    /// - `buf`: where the JSON is appended
    /// - `indent`: the number of spaces each level of nesting is indented by
    ///
    /// ```
    /// use jiter::JsonWriter;
    ///
    /// let mut json = Vec::new();
    /// let mut writer = JsonWriter::pretty(&mut json, 2);
    /// writer.start_object().unwrap();
    /// writer.write_key("name").unwrap();
    /// writer.write_str("jiter").unwrap();
    /// writer.write_key("versions").unwrap();
    /// writer.start_array().unwrap();
    /// writer.write_u64(1).unwrap();
    /// writer.write_f64(2.5).unwrap();
    /// writer.end_array().unwrap();
    /// writer.end_object().unwrap();
    /// writer.finish();
    /// let expected = r#"{
    ///   "name": "jiter",
    ///   "versions": [
    ///     1,
    ///     2.5
    ///   ]
    /// }"#;
    /// assert_eq!(json, expected.as_bytes());
    /// ```
    pub fn pretty(buf: &'a mut B, indent: usize) -> Self {
        Self::with_format(buf, PrettyFormat::new(indent))
    }
}

impl<'a, F: JsonFormat, B: JsonBuffer> JsonWriter<'a, F, B> {
    /// Leave the buffer holding what it held before, followed by the JSON written.
    pub fn finish(self) {
        let len = self.format.finish_len(self.buf, self.start, self.pos);
        self.buf.truncate(len);
    }

    #[inline(always)]
    pub fn write_null(&mut self) -> Result<(), B::Error> {
        self.put_value(*b"null,\0\0\0", 5)
    }

    #[inline(always)]
    pub fn write_bool(&mut self, value: bool) -> Result<(), B::Error> {
        const LITERALS: [[u8; 8]; 2] = [*b"false,\0\0", *b"true,\0\0\0"];
        let index = usize::from(value);
        self.put_value(LITERALS[index], 6 - index)
    }

    #[inline(always)]
    pub fn start_array(&mut self) -> Result<(), B::Error> {
        self.start(b'[')
    }

    #[inline(always)]
    pub fn end_array(&mut self) -> Result<(), B::Error> {
        self.end(b']')
    }

    #[inline(always)]
    pub fn start_object(&mut self) -> Result<(), B::Error> {
        self.start(b'{')
    }

    #[inline(always)]
    pub fn end_object(&mut self) -> Result<(), B::Error> {
        self.end(b'}')
    }

    /// Like [`end_array`](Self::end_array), for a caller that knows whether the array has any
    /// elements and so can save the writer from finding that out.
    ///
    /// # Arguments
    ///
    /// - `empty`: whether nothing was written since [`start_array`](Self::start_array), the
    ///   output is malformed if this is wrong
    #[inline(always)]
    pub fn end_array_of(&mut self, empty: bool) -> Result<(), B::Error> {
        self.end_of(b']', empty)
    }

    /// Like [`end_object`](Self::end_object), for a caller that knows whether the object has any
    /// members and so can save the writer from finding that out.
    ///
    /// # Arguments
    ///
    /// - `empty`: whether nothing was written since [`start_object`](Self::start_object), the
    ///   output is malformed if this is wrong
    #[inline(always)]
    pub fn end_object_of(&mut self, empty: bool) -> Result<(), B::Error> {
        self.end_of(b'}', empty)
    }

    /// Write a string value.
    #[inline(always)]
    pub fn write_str(&mut self, value: &str) -> Result<(), B::Error> {
        self.string(value.as_bytes(), b',')?;
        self.after_value()
    }

    /// Write the key of the next value of an object.
    #[inline(always)]
    pub fn write_key(&mut self, key: &str) -> Result<(), B::Error> {
        self.string(key.as_bytes(), b':')?;
        self.after_key()
    }

    /// Write `json` as it is, it has to be a complete JSON value. A [`pretty`](JsonWriter::pretty)
    /// writer does not change the whitespace in it.
    pub fn write_raw(&mut self, json: &str) -> Result<(), B::Error> {
        let len = json.len();
        let dst = self.spare(len + 1)?;
        dst[..len].copy_from_slice(json.as_bytes());
        dst[len] = b',';
        self.pos += len + 1;
        self.after_value()
    }

    /// Write `json` as it is, like [`write_raw`](Self::write_raw), from bytes that are ASCII and
    /// so need no check that they are UTF-8 as a whole.
    ///
    /// # Panics
    ///
    /// If a byte of `json` is not ASCII.
    pub fn write_raw_ascii(&mut self, json: &[u8]) -> Result<(), B::Error> {
        // every byte together, which for a short value is quicker than looking for the first
        let (chunks, rest) = json.as_chunks::<8>();
        let chunks = chunks.iter().fold(0, |all, chunk| all | u64::from_le_bytes(*chunk));
        let all = match json.last_chunk::<8>() {
            // the last eight bytes, which take in those after the chunks
            Some(last) => chunks | u64::from_le_bytes(*last),
            None => rest.iter().fold(chunks, |all, &byte| all | u64::from(byte)),
        };
        assert!(
            all & (ONES * 0x80) == 0,
            "`write_raw_ascii` was given a byte that is not ASCII"
        );
        let len = json.len();
        let dst = self.spare(len + 1)?;
        dst[..len].copy_from_slice(json);
        dst[len] = b',';
        self.pos += len + 1;
        self.after_value()
    }

    #[inline(always)]
    pub fn write_u64(&mut self, value: u64) -> Result<(), B::Error> {
        self.integer(false, value, *b",\0\0\0", 1, true)
    }

    #[inline(always)]
    pub fn write_i64(&mut self, value: i64) -> Result<(), B::Error> {
        self.integer(value < 0, value.unsigned_abs(), *b",\0\0\0", 1, true)
    }

    pub fn write_u128(&mut self, value: u128) -> Result<(), B::Error> {
        if let Ok(value) = u64::try_from(value) {
            self.write_u64(value)
        } else {
            self.write_raw_ascii(WideDigits::new(value).as_bytes())
        }
    }

    pub fn write_i128(&mut self, value: i128) -> Result<(), B::Error> {
        if let Ok(value) = i64::try_from(value) {
            self.write_i64(value)
        } else {
            self.write_raw_ascii(WideDigits::new(value).as_bytes())
        }
    }

    /// Write a float, as the shortest decimal which parses back to the same `f64`. `NaN` and the
    /// infinities are written as `null`.
    #[inline(always)]
    #[allow(clippy::float_cmp)]
    pub fn write_f64(&mut self, value: f64) -> Result<(), B::Error> {
        // every integer of this size is an `f64`, so the shortest decimal for one is its digits
        // mutants-equivalent: `<< with >>` zmij writes an integral float the same way
        const MAX_INTEGRAL: u64 = 1 << 53;
        let integer = value as i64;
        // one test rather than three, whether a float is integral is not always predictable
        let integral = (integer as f64 == value)
            // mutants-equivalent: `< with ==`, `< with <=` zmij writes an integral float the same way
            & (integer.unsigned_abs() < MAX_INTEGRAL)
            & (value.to_bits() != (-0.0f64).to_bits());
        if integral {
            return self.integral_float(integer);
        } else if let Some(scaled) = short_decimal(value) {
            // mutants-equivalent: `< with <=` `short_decimal` takes neither zero
            self.decimal(value < 0.0, scaled)?;
        } else {
            self.float(value, value.is_finite(), b',')?;
        }
        self.after_value()
    }

    /// Write a float, as the shortest decimal which parses back to the same `f32`. `NaN` and the
    /// infinities are written as `null`.
    #[inline(always)]
    #[allow(clippy::float_cmp)]
    pub fn write_f32(&mut self, value: f32) -> Result<(), B::Error> {
        // as for `write_f64`, with the size up to which every integer is an `f32`
        // mutants-equivalent: `<< with >>` as for `write_f64`
        const MAX_INTEGRAL: u64 = 1 << 24;
        let integer = value as i64;
        let integral = (integer as f32 == value)
            // mutants-equivalent: `< with ==`, `< with <=` as for `write_f64`
            & (integer.unsigned_abs() < MAX_INTEGRAL)
            & (value.to_bits() != (-0.0f32).to_bits());
        if integral {
            return self.integral_float(integer);
        }
        self.float(value, value.is_finite(), b',')?;
        self.after_value()
    }

    /// Write an integer as the key of the next value of an object.
    pub fn write_key_u64(&mut self, key: u64) -> Result<(), B::Error> {
        self.put(*b"\"", 1)?;
        self.integer(false, key, *b"\":\0\0", 2, false)?;
        self.after_key()
    }

    /// Write an integer as the key of the next value of an object.
    pub fn write_key_i64(&mut self, key: i64) -> Result<(), B::Error> {
        self.put(*b"\"", 1)?;
        self.integer(key < 0, key.unsigned_abs(), *b"\":\0\0", 2, false)?;
        self.after_key()
    }

    /// Write a float as the key of the next value of an object, as the shortest decimal which
    /// parses back to the same `f64`. `NaN` and the infinities are written as `"null"`.
    pub fn write_key_f64(&mut self, key: f64) -> Result<(), B::Error> {
        if key.is_finite() {
            self.write_key_float(key)
        } else {
            self.write_key("null")
        }
    }

    /// Write an integer of 128 bits as the key of the next value of an object.
    #[cfg(feature = "serde")]
    pub(crate) fn write_key_wide(&mut self, key: impl std::fmt::Display) -> Result<(), B::Error> {
        let digits = WideDigits::new(key);
        self.write_key(digits.as_str())
    }

    /// A writer which carries on from where this one is, for the values of one array or object.
    ///
    /// A writer that is a local variable can have its position kept in a register, while one
    /// behind a reference has it read from and written to memory for every value. Code that
    /// writes the items of an array or object in a loop is quicker with a nested writer made
    /// before the loop.
    ///
    /// The nested writer has to end every array and object it starts, and must not be finished.
    /// Its [`position`](Self::position) has to be given back with [`resume`](Self::resume) before
    /// this writer is used again, otherwise what the nested writer wrote is overwritten.
    ///
    /// ```
    /// use jiter::JsonWriter;
    ///
    /// let mut json = Vec::new();
    /// let mut writer = JsonWriter::new(&mut json);
    /// writer.start_array().unwrap();
    /// let mut nested = writer.nested();
    /// for value in 0..3 {
    ///     nested.write_u64(value).unwrap();
    /// }
    /// let position = nested.position();
    /// writer.resume(position);
    /// writer.end_array().unwrap();
    /// writer.finish();
    /// assert_eq!(json, b"[0,1,2]");
    /// ```
    #[inline(always)]
    pub fn nested(&mut self) -> JsonWriter<'_, F, B> {
        JsonWriter {
            buf: self.buf,
            pos: self.pos,
            start: self.start,
            format: self.format,
        }
    }

    /// Like [`nested`](Self::nested), with a reference to where the position has to be put back,
    /// for a nested writer that is kept in a struct which outlives the call that made it.
    #[inline(always)]
    pub fn split(&mut self) -> (JsonWriter<'_, F, B>, &mut usize) {
        let nested = JsonWriter {
            buf: self.buf,
            pos: self.pos,
            start: self.start,
            format: self.format,
        };
        (nested, &mut self.pos)
    }

    /// The position to give [`resume`](Self::resume), or to store through the reference that
    /// [`split`](Self::split) returned.
    #[inline(always)]
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Carry on from where a [`nested`](Self::nested) writer got to.
    #[inline(always)]
    pub fn resume(&mut self, position: usize) {
        self.pos = position;
    }

    /// Write a float as the key of the next value of an object, `key` has to be finite.
    pub(crate) fn write_key_float<T: zmij::Float>(&mut self, key: T) -> Result<(), B::Error> {
        self.put(*b"\"", 1)?;
        self.float(key, true, b'"')?;
        self.put(*b":", 1)?;
        self.after_key()
    }

    /// Create a writer which appends a JSON value to `buf` in the layout `format` describes,
    /// which for a [`CustomFormat`] is the only way to make one.
    ///
    /// # Arguments
    ///
    /// - `buf`: where the JSON is appended
    /// - `format`: how the JSON is laid out
    pub fn with_format(buf: &'a mut B, format: F) -> Self {
        let pos = buf.len();
        // a buffer that cannot be made longer here is asked again by the first write that
        // needs the room, which has somewhere to return the error
        let _ = buf.make_room();
        Self {
            buf,
            pos,
            start: pos,
            format,
        }
    }

    /// What follows the comma of a value.
    #[inline(always)]
    fn after_value(&mut self) -> Result<(), B::Error> {
        F::after_value(self, |format| format)
    }

    /// What follows the colon of a key.
    #[inline(always)]
    fn after_key(&mut self) -> Result<(), B::Error> {
        F::after_key(self, |format| format)
    }

    /// Write a line break and indentation, `len` bytes in all.
    #[inline(always)]
    fn newline(&mut self, len: usize) -> Result<(), B::Error> {
        let pos = self.pos;
        // one write of the longest line that has one, of which `len` bytes are kept
        if let Some(dst) = chunk(self.buf, pos).filter(|_| len <= NEWLINE.len()) {
            *dst = NEWLINE;
        } else {
            newline_slow(self.buf, pos, len)?;
        }
        // mutants-timeout: `+ with *` the position is wrong, tests fail and one hangs
        self.pos = pos + len;
        Ok(())
    }

    /// Write `bytes` and move on by `advance`, which is at most `N`: the rest of `bytes` is
    /// overwritten by whatever is written next.
    ///
    /// `N` is 1, 2, 8 or 16 at every call, so the write is a store of that size and not a call to
    /// `memcpy`.
    ///
    /// What is done when there is no room is chosen for the code that the compiler makes of the
    /// writes that have it. The serializer's writers are local variables, and for those the
    /// buffer's pointer and length stay in registers from one write to the next only if the call
    /// that makes the buffer longer is followed by the test for room and nothing else.
    #[inline(always)]
    fn put<const N: usize>(&mut self, bytes: [u8; N], advance: usize) -> Result<(), B::Error> {
        debug_assert!(advance <= N);
        let pos = self.pos;
        if F::PRETTY {
            // the line break after each value is written with a call that a test for an error
            // follows, so the same here costs nothing more, and is less code where it is inlined
            if let Some(dst) = chunk(self.buf, pos) {
                *dst = bytes;
            } else {
                put_slow(self.buf, pos, &bytes)?;
            }
            // mutants-timeout: `+ with *` the position stays at zero, tests fail and one hangs
            self.pos = pos + advance;
        } else if const { std::mem::needs_drop::<B::Error>() } {
            // an error with a destructor would be kept in memory by the loop below
            loop {
                if let Some(dst) = chunk(self.buf, pos) {
                    *dst = bytes;
                    // mutants-timeout: `+ with *` the position stays at zero, tests fail and one hangs
                    self.pos = pos + advance;
                    break;
                }
                grow(self.buf, pos + N)?;
            }
        } else {
            // an error is returned on the next turn of the loop, when there is still no room
            let mut failed = None;
            loop {
                if let Some(dst) = chunk(self.buf, pos) {
                    *dst = bytes;
                    // mutants-timeout: `+ with *` the position stays at zero, tests fail and one hangs
                    self.pos = pos + advance;
                    break;
                }
                if let Some(error) = failed {
                    return Err(error);
                }
                // mutants-timeout: `+ with -` the buffer is not made long enough, and the loop retries
                failed = grow(self.buf, pos + N).err();
            }
        }
        Ok(())
    }

    /// As [`put`](Self::put), for the last bytes of what is written.
    ///
    /// # Arguments
    ///
    /// - `bytes`: what to write
    /// - `advance`: how many of `bytes` are kept
    /// - `is_value`: whether they end a value, which has [`after_value`](Self::after_value)
    ///   written after it
    #[inline(always)]
    fn put_last<const N: usize>(&mut self, bytes: [u8; N], advance: usize, is_value: bool) -> Result<(), B::Error> {
        if is_value {
            self.put_value(bytes, advance)
        } else {
            self.put(bytes, advance)
        }
    }

    /// As [`put`](Self::put), with what follows the comma of a value written after `bytes`.
    #[inline(always)]
    fn put_value<const N: usize>(&mut self, bytes: [u8; N], advance: usize) -> Result<(), B::Error> {
        F::put_value(self, |format| format, bytes, advance)
    }

    /// As [`put`](Self::put), with a line break and indentation of `len` bytes in all written
    /// after `bytes`. There is one test for the room of both.
    #[inline(always)]
    fn put_line<const N: usize>(&mut self, bytes: [u8; N], advance: usize, len: usize) -> Result<(), B::Error> {
        const { assert!(N <= PUT_MAX) };
        let pos = self.pos;
        // mutants-equivalent: `<= with >` the slow path writes the same
        let kept = advance <= PUT_MAX;
        match chunk::<B, LINE_ROOM>(self.buf, pos) {
            // mutants-equivalent: `with false` the slow path writes the same
            Some(dst) if kept && len <= NEWLINE.len() => {
                dst[..N].copy_from_slice(&bytes);
                dst[advance..advance + NEWLINE.len()].copy_from_slice(&NEWLINE);
            }
            _ => put_line_slow(self.buf, pos, &bytes, advance, len)?,
        }
        // mutants-timeout: `+ with *` the position is wrong, tests fail and one hangs
        self.pos = pos + advance + len;
        Ok(())
    }

    /// The next `len` bytes to be written, which the caller has to fill and then move `pos` past.
    #[inline(always)]
    fn spare(&mut self, len: usize) -> Result<&mut [u8], B::Error> {
        let end = self.pos + len;
        // mutants-equivalent: `> with >=` grows a byte before it has to
        // mutants-timeout: `> with <` tests fail and one hangs
        if end > self.buf.len() {
            grow(self.buf, end)?;
        }
        Ok(&mut self.buf[self.pos..end])
    }

    #[inline(always)]
    fn start(&mut self, open: u8) -> Result<(), B::Error> {
        F::start(self, |format| format, open)
    }

    #[inline(always)]
    fn end(&mut self, close: u8) -> Result<(), B::Error> {
        F::end(self, |format| format, close)
    }

    #[inline(always)]
    fn end_of(&mut self, close: u8, empty: bool) -> Result<(), B::Error> {
        F::end_of(self, |format| format, close, empty)
    }

    /// Whether the array or object being ended has nothing in it, for a format that writes a
    /// comma and then `trailing` bytes of whitespace after each value.
    #[inline(always)]
    fn comma_end_is_empty(&self, trailing: usize) -> bool {
        // the byte before is the comma after the last item, or the opening bracket if there
        // were no items
        let last = self.buf.get(self.pos.wrapping_sub(1 + trailing));
        last != Some(&b',')
    }

    #[inline(always)]
    fn string(&mut self, src: &[u8], end: u8) -> Result<(), B::Error> {
        // read only where the format can escape characters that are not ASCII
        let escape = if F::ASCII {
            Escape {
                ascii: self.format.ensure_ascii(),
                delete: self.format.escape_delete(),
            }
        } else {
            Escape::JSON
        };
        let len = src.len();
        let after = self.pos + len + 3;
        // mutants-equivalent: `> with >=` grows a byte before it has to
        if after > self.buf.len() {
            // mutants-equivalent: `> with ==`, `> with <`, `> with >=` either writes the same string
            if len > B::MAX_STEP.get() {
                self.pos = string_long::<B, F>(self.buf, self.pos, src, end, escape)?;
                return Ok(());
            }
            grow(self.buf, after)?;
        }
        let dst = &mut self.buf[self.pos..after];
        dst[0] = b'"';
        let (body, after) = dst[1..].split_at_mut(len);
        if let Some(unescaped) = copy_unescaped::<F>(body, src, escape) {
            self.pos = if F::ASCII && escape.ascii {
                string_ascii(self.buf, self.pos, src, end, escape.delete)?
            } else {
                string_escaped(self.buf, self.pos, src, unescaped, end)?
            };
        } else {
            after[0] = b'"';
            after[1] = end;
            // mutants-timeout: `+= with *=` the position is wrong, tests fail and one hangs
            self.pos += len + 3;
        }
        Ok(())
    }

    /// Write an integer and the first `suffix_len` bytes of `suffix` after it.
    #[inline(always)]
    fn integer(
        &mut self,
        negative: bool,
        value: u64,
        suffix: [u8; 4],
        suffix_len: usize,
        is_value: bool,
    ) -> Result<(), B::Error> {
        const GROUP: u64 = 100_000_000;
        if negative {
            self.put(*b"-", 1)?;
        }
        if value < 10_000 {
            let n = value as u32;
            let digits = four_digits(n);
            let len = 1 + usize::from(n >= 10) + usize::from(n >= 100) + usize::from(n >= 1_000);
            let shift = (4 - len) * 8;
            let ascii = (digits >> shift) + (ASCII_ZEROS as u32 >> shift);
            // mutants-equivalent: `| with ^` the digits and the suffix share no bits
            let bytes = u64::from(ascii) | (u64::from(u32::from_le_bytes(suffix)) << (len * 8));
            return self.put_last(bytes.to_le_bytes(), len + suffix_len, is_value);
        }
        let suffix = u128::from(u32::from_le_bytes(suffix));
        let last = if value < GROUP {
            let (digits, len) = up_to_eight_digits(value as u32);
            // mutants-equivalent: `| with ^` the digits and the suffix share no bits
            let bytes = u128::from(digits) | (suffix << (len * 8));
            return self.put_last(bytes.to_le_bytes(), len + suffix_len, is_value);
        } else if value < GROUP * GROUP {
            let (digits, len) = up_to_eight_digits((value / GROUP) as u32);
            self.put(digits.to_le_bytes(), len)?;
            value % GROUP
        } else {
            let (digits, len) = up_to_eight_digits((value / (GROUP * GROUP)) as u32);
            self.put(digits.to_le_bytes(), len)?;
            let digits = eight_digits((value / GROUP % GROUP) as u32) + ASCII_ZEROS;
            self.put(digits.to_le_bytes(), 8)?;
            value % GROUP
        };
        let digits = eight_digits(last as u32) + ASCII_ZEROS;
        // mutants-equivalent: `| with ^` the digits and the suffix share no bits
        let bytes = u128::from(digits) | (suffix << 64);
        self.put_last(bytes.to_le_bytes(), 8 + suffix_len, is_value)
    }

    /// Write a float which [`short_decimal`] found to be `scaled / 10^8`, and a comma.
    #[inline(always)]
    fn decimal(&mut self, negative: bool, scaled: u64) -> Result<(), B::Error> {
        let integer = (scaled / DECIMAL_SCALE) as u32;
        let fraction = eight_digits((scaled % DECIMAL_SCALE) as u32);
        // the zeros at the end of the fraction are in the high bytes, one digit is kept
        let fraction_len = 8 - (fraction | 1).leading_zeros() as usize / 8;
        let sign = usize::from(negative);
        let dst = self.spare(DECIMAL_MAX)?;
        dst[0] = b'-';
        // the digits before the point and the point, most floats have few of those digits
        let (word, integer_len) = if integer < 10_000 {
            let digits = four_digits(integer);
            let shift = (digits | (1 << 24)).trailing_zeros() & !7;
            let ascii = (digits >> shift) + (ASCII_ZEROS as u32 >> shift);
            (u64::from(ascii), 4 - shift as usize / 8)
        } else {
            // at most seven digits, `short_decimal` takes nothing as large as 10^7
            up_to_eight_digits(integer)
        };
        // mutants-equivalent: `| with ^` the bytes above the digits are zero
        let word = word | (u64::from(b'.') << (integer_len * 8));
        dst[sign..sign + 8].copy_from_slice(&word.to_le_bytes());
        let point = sign + integer_len;
        dst[point + 1..point + 9].copy_from_slice(&(fraction + ASCII_ZEROS).to_le_bytes());
        let end = point + 1 + fraction_len;
        dst[end] = b',';
        self.pos += end + 1;
        Ok(())
    }

    /// Write a float which has no fractional part.
    #[inline(always)]
    fn integral_float(&mut self, value: i64) -> Result<(), B::Error> {
        self.integer(value < 0, value.unsigned_abs(), *b".0,\0", 3, true)
    }

    #[inline(always)]
    fn float<T: zmij::Float>(&mut self, value: T, finite: bool, end: u8) -> Result<(), B::Error> {
        if finite {
            let mut buffer = zmij::Buffer::new();
            let text = buffer.format_finite(value).as_bytes();
            let dst = self.spare(text.len() + 1)?;
            copy_short(dst, text);
            dst[text.len()] = end;
            self.pos += text.len() + 1;
            Ok(())
        } else {
            self.put(*b"null,\0\0\0", 5)
        }
    }
}

/// The length to leave a buffer at, for a format that writes a comma and then `trailing` bytes of
/// whitespace after each value, of which the last has to go.
///
/// # Arguments
///
/// - `buf`: the buffer
/// - `start`: where the JSON starts in it
/// - `pos`: where the JSON written so far ends
/// - `trailing`: the whitespace after each comma
#[inline(always)]
fn comma_finish_len(buf: &[u8], start: usize, pos: usize, trailing: usize) -> usize {
    let after = 1 + trailing;
    let written = pos >= start + after;
    if written && buf[pos - after] == b',' {
        pos - after
    } else {
        pos
    }
}

/// The decimal digits of an integer of 128 bits, with its sign, which are kept on the stack so
/// that writing one allocates nothing but the buffer.
struct WideDigits {
    bytes: [u8; Self::MAX],
    len: usize,
}

impl WideDigits {
    /// The length of `i128::MIN`, the longest there is.
    const MAX: usize = 40;

    fn new(value: impl std::fmt::Display) -> Self {
        use std::fmt::Write;

        let mut digits = Self {
            bytes: [0; Self::MAX],
            len: 0,
        };
        write!(digits, "{value}").expect("an integer of 128 bits has at most 40 characters");
        digits
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    #[cfg(feature = "serde")]
    fn as_str(&self) -> &str {
        std::str::from_utf8(self.as_bytes()).expect("the digits of an integer are ASCII")
    }
}

impl std::fmt::Write for WideDigits {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let end = self.len + s.len();
        let dst = self.bytes.get_mut(self.len..end).ok_or(std::fmt::Error)?;
        dst.copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// How a [`JsonWriter`] lays out the JSON it writes: [`CompactFormat`], [`PrettyFormat`],
/// [`CustomFormat`], or one of the first two inside an [`AsciiFormat`].
///
/// The format writes everything that is not a value: what follows each value and key, and the
/// brackets of arrays and objects with what comes after and before them.
pub trait JsonFormat: Copy + sealed::Sealed {
    /// Whether a line break follows each value, for which the writer is compiled differently.
    #[doc(hidden)]
    const PRETTY: bool;

    /// Whether [`ensure_ascii`](Self::ensure_ascii) can be true. Where it cannot, the code that
    /// escapes characters that are not ASCII is left out of the writer, which is a constant
    /// condition and not a method returning false for the compiler to see through.
    #[doc(hidden)]
    const ASCII: bool = false;

    /// Whether characters that are not ASCII are written as escapes.
    #[doc(hidden)]
    #[inline(always)]
    fn ensure_ascii(&self) -> bool {
        // mutants-equivalent: `ensure_ascii -> bool with true` only read where `ASCII` is true, which
        // a format that has this default is not
        false
    }

    /// Whether the delete character is written as an escape too, when [`ensure_ascii`] is.
    ///
    /// [`ensure_ascii`]: Self::ensure_ascii
    #[doc(hidden)]
    #[inline(always)]
    fn escape_delete(&self) -> bool {
        // mutants-equivalent: `escape_delete -> bool with true` only read where `ensure_ascii` is true
        false
    }

    // The methods below write with a writer whose format is `W`, which is this format or holds
    // it: `layout` finds this format in the writer's, for its state. A format inside another
    // writes with the same writer, so the writer's position stays where the compiler put it.

    /// Write the last bytes of a value, which are `bytes[..advance]` and end in a comma, and what
    /// follows the comma.
    #[doc(hidden)]
    fn put_value<W: JsonFormat, B: JsonBuffer, const N: usize>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        bytes: [u8; N],
        advance: usize,
    ) -> Result<(), B::Error>;

    /// Write what follows the comma that ends a value.
    #[doc(hidden)]
    fn after_value<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error>;

    /// Write what follows the colon that ends a key.
    #[doc(hidden)]
    fn after_key<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error>;

    /// Write the opening bracket `open`, and what follows it.
    #[doc(hidden)]
    fn start<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        open: u8,
    ) -> Result<(), B::Error>;

    /// Write the closing bracket `close` of an array or object which may have nothing in it.
    #[doc(hidden)]
    fn end<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
    ) -> Result<(), B::Error>;

    /// Write the closing bracket `close` of an array or object which has nothing in it if `empty`.
    #[doc(hidden)]
    fn end_of<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
        empty: bool,
    ) -> Result<(), B::Error>;

    /// The length to leave the buffer at, without what follows the last value.
    ///
    /// # Arguments
    ///
    /// - `buf`: the buffer
    /// - `start`: where the JSON starts in it
    /// - `pos`: where the JSON written so far ends
    #[doc(hidden)]
    fn finish_len(&self, buf: &[u8], start: usize, pos: usize) -> usize;
}

/// JSON with no whitespace, the format of [`JsonWriter::new`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CompactFormat;

impl JsonFormat for CompactFormat {
    const PRETTY: bool = false;

    #[inline(always)]
    fn put_value<W: JsonFormat, B: JsonBuffer, const N: usize>(
        writer: &mut JsonWriter<'_, W, B>,
        _layout: impl Fn(&mut W) -> &mut Self + Copy,
        bytes: [u8; N],
        advance: usize,
    ) -> Result<(), B::Error> {
        writer.put(bytes, advance)
    }

    #[inline(always)]
    fn after_value<W: JsonFormat, B: JsonBuffer>(
        _writer: &mut JsonWriter<'_, W, B>,
        _layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error> {
        Ok(())
    }

    #[inline(always)]
    fn after_key<W: JsonFormat, B: JsonBuffer>(
        _writer: &mut JsonWriter<'_, W, B>,
        _layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error> {
        Ok(())
    }

    #[inline(always)]
    fn start<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        _layout: impl Fn(&mut W) -> &mut Self + Copy,
        open: u8,
    ) -> Result<(), B::Error> {
        writer.put([open], 1)
    }

    #[inline(always)]
    fn end<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
    ) -> Result<(), B::Error> {
        let empty = writer.comma_end_is_empty(0);
        Self::end_of(writer, layout, close, empty)
    }

    #[inline(always)]
    fn end_of<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        _layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
        empty: bool,
    ) -> Result<(), B::Error> {
        // the closing bracket replaces the comma after the last item
        writer.pos -= usize::from(!empty);
        writer.put([close, b','], 2)
    }

    #[inline(always)]
    fn finish_len(&self, buf: &[u8], start: usize, pos: usize) -> usize {
        comma_finish_len(buf, start, pos, 0)
    }
}

/// JSON with each array element and object member on a line of its own, indented with spaces,
/// the format of [`JsonWriter::pretty`].
#[derive(Debug, Clone, Copy)]
pub struct PrettyFormat {
    /// The number of spaces each level is indented by.
    width: usize,
    /// The number of spaces the current level is indented by.
    indent: usize,
}

impl PrettyFormat {
    /// The format of [`JsonWriter::pretty`], to wrap in an [`AsciiFormat`].
    ///
    /// # Arguments
    ///
    /// - `indent`: the number of spaces each level of nesting is indented by
    #[must_use]
    pub const fn new(indent: usize) -> Self {
        Self {
            // no more than a `Vec` can hold, so the first line that is indented fails to
            // allocate and the sum of its indentation does not overflow
            width: if indent < isize::MAX as usize {
                indent
            } else {
                isize::MAX as usize
            },
            indent: 0,
        }
    }

    /// The length of the line break and the indentation of the current level.
    #[inline(always)]
    fn line_len(self) -> usize {
        1 + self.indent
    }
}

impl JsonFormat for PrettyFormat {
    const PRETTY: bool = true;

    #[inline(always)]
    fn put_value<W: JsonFormat, B: JsonBuffer, const N: usize>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        bytes: [u8; N],
        advance: usize,
    ) -> Result<(), B::Error> {
        let len = layout(&mut writer.format).line_len();
        writer.put_line(bytes, advance, len)
    }

    #[inline(always)]
    fn after_value<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error> {
        let len = layout(&mut writer.format).line_len();
        writer.newline(len)
    }

    #[inline(always)]
    fn after_key<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        _layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error> {
        writer.put(*b" ", 1)
    }

    #[inline(always)]
    fn start<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        open: u8,
    ) -> Result<(), B::Error> {
        let format = layout(&mut writer.format);
        format.indent += format.width;
        let len = format.line_len();
        writer.put_line([open], 1, len)
    }

    #[inline(always)]
    fn end<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
    ) -> Result<(), B::Error> {
        let line = layout(&mut writer.format).line_len();
        let empty = writer.comma_end_is_empty(line);
        Self::end_of(writer, layout, close, empty)
    }

    #[inline(always)]
    fn end_of<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
        empty: bool,
    ) -> Result<(), B::Error> {
        let format = layout(&mut writer.format);
        // the closing bracket replaces the comma after the last item and the line after it
        let pos = writer.pos - (usize::from(!empty) + format.line_len());
        format.indent -= format.width;
        let len = format.line_len();
        // the line break before the bracket, which nothing empty has
        let lead = if empty { 0 } else { len };
        // one test for the room of both line breaks and the bracket between them
        match chunk::<B, END_ROOM>(writer.buf, pos) {
            // mutants-equivalent: `with false` the slow path writes the same
            Some(dst) if len <= NEWLINE.len() => {
                *dst.first_chunk_mut().unwrap() = NEWLINE;
                dst[lead..lead + 2].copy_from_slice(&[close, b',']);
                dst[lead + 2..lead + 2 + NEWLINE.len()].copy_from_slice(&NEWLINE);
            }
            _ => end_slow(writer.buf, pos, lead, len, close)?,
        }
        // mutants-timeout: `+ with *` the position is wrong, tests fail and one hangs
        writer.pos = pos + lead + 2 + len;
        Ok(())
    }

    #[inline(always)]
    fn finish_len(&self, buf: &[u8], start: usize, pos: usize) -> usize {
        comma_finish_len(buf, start, pos, self.line_len())
    }
}

/// Wraps [`CompactFormat`] or [`PrettyFormat`] to write every character of a string or key that is
/// not ASCII as a `\uXXXX` escape, or a pair of them for a character outside the basic
/// multilingual plane. Everything else is written as the wrapped format writes it.
///
/// Strings that are already ASCII are written almost as fast as without the wrapper.
///
/// ```
/// use jiter::{AsciiFormat, JsonWriter, PrettyFormat};
///
/// let mut json = Vec::new();
/// let mut writer = JsonWriter::with_format(&mut json, AsciiFormat::new(PrettyFormat::new(2)));
/// writer.start_array().unwrap();
/// writer.write_str("Zoë").unwrap();
/// writer.end_array().unwrap();
/// writer.finish();
/// assert_eq!(json, b"[\n  \"Zo\\u00eb\"\n]");
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct AsciiFormat<F> {
    format: F,
    escape_del: bool,
}

impl<F: JsonFormat> AsciiFormat<F> {
    /// The layout of `format`, with characters that are not ASCII escaped.
    #[must_use]
    pub const fn new(format: F) -> Self {
        Self {
            format,
            escape_del: false,
        }
    }

    /// Set whether the delete character, U+007F, is written as `\u007f`, as Python's
    /// `json.dumps` does.
    #[must_use]
    pub const fn escape_delete(mut self, escape_delete: bool) -> Self {
        self.escape_del = escape_delete;
        self
    }
}

impl<F: JsonFormat> JsonFormat for AsciiFormat<F> {
    const PRETTY: bool = F::PRETTY;

    const ASCII: bool = true;

    #[inline(always)]
    fn ensure_ascii(&self) -> bool {
        true
    }

    #[inline(always)]
    fn escape_delete(&self) -> bool {
        self.escape_del
    }

    #[inline(always)]
    fn put_value<W: JsonFormat, B: JsonBuffer, const N: usize>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        bytes: [u8; N],
        advance: usize,
    ) -> Result<(), B::Error> {
        F::put_value(writer, move |format| &mut layout(format).format, bytes, advance)
    }

    #[inline(always)]
    fn after_value<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error> {
        F::after_value(writer, move |format| &mut layout(format).format)
    }

    #[inline(always)]
    fn after_key<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error> {
        F::after_key(writer, move |format| &mut layout(format).format)
    }

    #[inline(always)]
    fn start<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        open: u8,
    ) -> Result<(), B::Error> {
        F::start(writer, move |format| &mut layout(format).format, open)
    }

    #[inline(always)]
    fn end<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
    ) -> Result<(), B::Error> {
        F::end(writer, move |format| &mut layout(format).format, close)
    }

    #[inline(always)]
    fn end_of<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
        empty: bool,
    ) -> Result<(), B::Error> {
        F::end_of(writer, move |format| &mut layout(format).format, close, empty)
    }

    #[inline(always)]
    fn finish_len(&self, buf: &[u8], start: usize, pos: usize) -> usize {
        self.format.finish_len(buf, start, pos)
    }
}

/// Changes how JSON is written: the separators, the indentation and the escaping.
///
/// [`new`](Self::new) writes compact JSON, and each method changes one thing. Make a writer with
/// [`JsonWriter::with_format`]. It is slower than a writer of [`CompactFormat`] or [`PrettyFormat`],
/// so use those when they give the output you want, wrapped in an [`AsciiFormat`] if only the
/// escaping differs.
///
/// ```
/// use jiter::{CustomFormat, JsonWriter};
///
/// // what `json.dumps` writes by default
/// let format = CustomFormat::new().separators(", ", ": ").ensure_ascii(true).escape_delete(true);
/// let mut json = Vec::new();
/// let mut writer = JsonWriter::with_format(&mut json, format);
/// writer.start_object().unwrap();
/// writer.write_key("name").unwrap();
/// writer.write_str("Zoë").unwrap();
/// writer.write_key("ids").unwrap();
/// writer.start_array().unwrap();
/// writer.write_u64(1).unwrap();
/// writer.write_u64(2).unwrap();
/// writer.end_array().unwrap();
/// writer.end_object().unwrap();
/// writer.finish();
/// assert_eq!(json, br#"{"name": "Zo\u00eb", "ids": [1, 2]}"#);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct CustomFormat<'s> {
    item: &'s str,
    key: &'s str,
    /// The separators again, for one write of each, if they are short enough for that.
    item_short: Option<[u8; 8]>,
    key_short: Option<[u8; 8]>,
    indent: Option<&'s str>,
    ascii: bool,
    escape_del: bool,
    /// How many arrays and objects are open.
    depth: usize,
}

impl Default for CustomFormat<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'s> CustomFormat<'s> {
    /// Compact JSON: `,` between items, `:` after a key, no line breaks, and characters outside
    /// ASCII written as they are.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            item: ",",
            key: ":",
            item_short: short_separator(","),
            key_short: short_separator(":"),
            indent: None,
            ascii: false,
            escape_del: false,
            depth: 0,
        }
    }

    /// Set what is written between the items of an array or object, and between a key and its
    /// value.
    ///
    /// The writer does not check that these leave the output valid JSON.
    /// [`end_array`](JsonWriter::end_array) and [`end_object`](JsonWriter::end_object) find out
    /// whether there were any items from the byte before, so with an `item` separator that ends
    /// in `[` or `{` use [`end_array_of`](JsonWriter::end_array_of) and
    /// [`end_object_of`](JsonWriter::end_object_of).
    ///
    /// # Arguments
    ///
    /// - `item`: what goes between two items, `,` by default
    /// - `key`: what goes between a key and its value, `:` by default
    #[must_use]
    pub const fn separators(mut self, item: &'s str, key: &'s str) -> Self {
        self.item = item;
        self.key = key;
        self.item_short = short_separator(item);
        self.key_short = short_separator(key);
        self
    }

    /// Put each item on a line of its own, after `indent` repeated once for each array and object
    /// it is inside. The `item` separator comes before the line break. Empty arrays and objects
    /// are `[]` and `{}`.
    ///
    /// # Arguments
    ///
    /// - `indent`: what one level of nesting is indented by, which can be empty
    #[must_use]
    pub const fn indent(mut self, indent: &'s str) -> Self {
        self.indent = Some(indent);
        self
    }

    /// Set whether every character of a string or key that is not ASCII is written as a `\uXXXX`
    /// escape, or a pair of them for a character outside the basic multilingual plane.
    #[must_use]
    pub const fn ensure_ascii(mut self, ensure_ascii: bool) -> Self {
        self.ascii = ensure_ascii;
        self
    }

    /// Set whether the delete character, U+007F, is written as `\u007f` when
    /// [`ensure_ascii`](Self::ensure_ascii) is on, as Python's `json.dumps` does.
    #[must_use]
    pub const fn escape_delete(mut self, escape_delete: bool) -> Self {
        self.escape_del = escape_delete;
        self
    }

    /// The length of the line break and indentation at the current depth.
    #[inline]
    fn line_len(&self) -> usize {
        match self.indent {
            Some(indent) => indent.len().saturating_mul(self.depth).saturating_add(1),
            None => 0,
        }
    }

    /// The number of bytes that follow each value.
    #[inline]
    fn tail(&self) -> usize {
        self.item.len().saturating_add(self.line_len())
    }
}

/// The bytes of `separator` with zeros after them, if it is no longer than one write of eight
/// bytes.
const fn short_separator(separator: &str) -> Option<[u8; 8]> {
    // mutants-equivalent: `short_separator -> Option<[u8; 8]> with None` a separator that is not
    // short is written the same
    let bytes = separator.as_bytes();
    // mutants-equivalent: `> with >=` a separator that is not short is written the same
    if bytes.len() > 8 {
        return None;
    }
    let mut short = [0; 8];
    let mut index = 0;
    while index < bytes.len() {
        short[index] = bytes[index];
        // mutants-timeout: `+= with *=` the index stays at zero
        index += 1;
    }
    Some(short)
}

impl JsonFormat for CustomFormat<'_> {
    const PRETTY: bool = false;

    const ASCII: bool = true;

    #[inline(always)]
    fn ensure_ascii(&self) -> bool {
        self.ascii
    }

    #[inline(always)]
    fn escape_delete(&self) -> bool {
        self.escape_del
    }

    #[inline(always)]
    fn put_value<W: JsonFormat, B: JsonBuffer, const N: usize>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        bytes: [u8; N],
        advance: usize,
    ) -> Result<(), B::Error> {
        writer.put(bytes, advance)?;
        Self::after_value(writer, layout)
    }

    #[inline(always)]
    fn after_value<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error> {
        let format = *layout(&mut writer.format);
        // in place of the comma
        writer.pos -= 1;
        // mutants-equivalent: `&& with ||` `custom_tail` writes the same bytes
        if let Some(item) = format.item_short
            && format.indent.is_none()
        {
            writer.put(item, format.item.len())
        } else {
            writer.pos = custom_tail(writer.buf, writer.pos, &format, true)?;
            Ok(())
        }
    }

    #[inline(always)]
    fn after_key<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
    ) -> Result<(), B::Error> {
        let format = *layout(&mut writer.format);
        // in place of the colon
        writer.pos -= 1;
        if let Some(key) = format.key_short {
            writer.put(key, format.key.len())
        } else {
            writer.pos = custom_key_separator(writer.buf, writer.pos, &format)?;
            Ok(())
        }
    }

    #[inline(always)]
    fn start<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        open: u8,
    ) -> Result<(), B::Error> {
        let format = layout(&mut writer.format);
        format.depth += 1;
        let format = *format;
        writer.put([open], 1)?;
        if format.indent.is_some() {
            writer.pos = custom_tail(writer.buf, writer.pos, &format, false)?;
        }
        Ok(())
    }

    #[inline(always)]
    fn end<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
    ) -> Result<(), B::Error> {
        // the byte before the line break is the opening bracket if there were no items, and
        // the brackets are two apart in ASCII
        let line = layout(&mut writer.format).line_len();
        let last = writer.buf.get(writer.pos.wrapping_sub(1 + line));
        let empty = last == Some(&(close - 2));
        Self::end_of(writer, layout, close, empty)
    }

    #[inline(always)]
    fn end_of<W: JsonFormat, B: JsonBuffer>(
        writer: &mut JsonWriter<'_, W, B>,
        layout: impl Fn(&mut W) -> &mut Self + Copy,
        close: u8,
        empty: bool,
    ) -> Result<(), B::Error> {
        let format = layout(&mut writer.format);
        // the closing bracket replaces the separator and line after the last item
        let separator = if empty { 0 } else { format.item.len() };
        writer.pos -= separator + format.line_len();
        format.depth -= 1;
        let format = *format;
        if !empty && format.indent.is_some() {
            writer.pos = custom_tail(writer.buf, writer.pos, &format, false)?;
        }
        writer.put([close, b','], 2)?;
        Self::after_value(writer, layout)
    }

    #[inline(always)]
    fn finish_len(&self, _buf: &[u8], start: usize, pos: usize) -> usize {
        // every value is written with the separator and a line break after it
        let after = self.tail();
        // mutants-equivalent: `> with >=` where nothing is written, `after` is zero or more
        if pos > start && pos - start >= after {
            pos - after
        } else {
            pos
        }
    }
}

/// Where a [`JsonWriter`] writes: bytes which are all initialized, and which can be made longer.
///
/// `Vec<u8>` is one. Another lets the JSON be written where it is wanted, without a copy, or
/// refuses to grow beyond a limit.
pub trait JsonBuffer: std::ops::DerefMut<Target = [u8]> {
    /// Why the buffer could not be made longer, which the method of a [`JsonWriter`] that needed
    /// the room returns.
    type Error;

    /// The least length the buffer is made when it first has to be longer.
    const MIN_LEN: usize = 1024;

    /// The room a new writer is given, which is more than a number takes.
    const ROOM: usize = 64;

    /// The most the buffer is made longer by at a time, beyond what a write needs. Up to this
    /// the length doubles.
    ///
    /// New bytes are zeroed and then written, and a step that fits in the cache is written while
    /// it is still there. With a limit [`extend_zeroed`](Self::extend_zeroed) is called for each
    /// step, so it has to allocate ahead of the length it is given, as `Vec::resize` does.
    const MAX_STEP: NonZeroUsize = NonZeroUsize::MAX;

    /// Make the buffer `len` bytes long with zeros in the bytes that are new. `len` is more than
    /// its length. The buffer is left as it was if this fails.
    fn extend_zeroed(&mut self, len: usize) -> Result<(), Self::Error>;

    /// Make the buffer `len` bytes long, which is no more than its length.
    fn truncate(&mut self, len: usize);

    /// The length the buffer can be given without allocating, if it is known. The buffer is not
    /// made longer than this while what is written fits.
    fn capacity(&self) -> usize {
        // mutants-equivalent: `with 0`, `with 1` only when the buffer allocates
        self.len()
    }

    /// Make the buffer longer by [`ROOM`](Self::ROOM) zeros or more. Every writer calls this
    /// when it is created, so that one which writes a single number or a short string never has
    /// to make the buffer longer again. A writer made with a buffer that fails here is still
    /// usable, and fails when a write needs room that the buffer still cannot give.
    fn make_room(&mut self) -> Result<(), Self::Error> {
        // mutants-equivalent: `make_room with Ok(())`, `+ with *` the buffer grows when it is written to
        self.extend_zeroed((self.len() + Self::ROOM).max(Self::MIN_LEN))
    }
}

impl JsonBuffer for Vec<u8> {
    type Error = TryReserveError;

    // mutants-equivalent: `* with +` only how fast the vec grows
    const MAX_STEP: NonZeroUsize = NonZeroUsize::new(8 * 1024).unwrap();

    fn extend_zeroed(&mut self, len: usize) -> Result<(), TryReserveError> {
        // mutants-timeout: `extend_zeroed with Ok(())` `put` never finds room
        self.try_reserve(len - self.len())?;
        self.resize(len, 0);
        Ok(())
    }

    fn truncate(&mut self, len: usize) {
        Vec::truncate(self, len);
    }

    fn capacity(&self) -> usize {
        Vec::capacity(self)
    }

    #[inline]
    fn make_room(&mut self) -> Result<(), TryReserveError> {
        // mutants-equivalent: `make_room with Ok(())`, `- with +`, `< with ==`, `< with >`, `< with <=` the vec grows when it is written to
        if self.capacity() - self.len() < Self::ROOM {
            self.try_reserve(Self::MIN_LEN)?;
        }
        // a length the compiler knows, which is a few stores where `resize` is a call
        self.extend_from_slice(&[0; Self::ROOM]);
        Ok(())
    }
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::CompactFormat {}
    impl Sealed for super::PrettyFormat {}
    impl Sealed for super::CustomFormat<'_> {}
    impl<F: super::JsonFormat> Sealed for super::AsciiFormat<F> {}
}

/// Whether `value` is a decimal with at most eight digits after the point, between 10^-5 and
/// 10^7 in size. Most floats in JSON are, and finding out is a lot less work than finding the
/// shortest decimal for a float in general.
///
/// Returns `|value| * 10^8`. That has at most 15 digits, and no two decimals of 15 digits are
/// close enough to be the same `f64`, so it is the shortest decimal for `value`.
#[inline(always)]
#[allow(
    clippy::float_cmp,
    clippy::cast_sign_loss,
    clippy::manual_range_contains,
    clippy::needless_bitwise_bool
)]
fn short_decimal(value: f64) -> Option<u64> {
    // mutants-equivalent: `with None` the general algorithm writes the same digits
    let size = value.abs();
    // mutants-equivalent: `* with +`, `* with /` another number either fails the tests below or is
    // the same decimal
    let product = size * DECIMAL_SCALE as f64;
    // mutants-equivalent: `+ with *`, `+ with -` as for `product`
    let scaled = (product + 0.5) as u64;
    // a float with more digits is almost never this close to a whole number, and most floats that
    // are not short decimals are turned away here, for less than the division costs
    // mutants-equivalent: `- with +`, `- with /`, `> with ==`, `> with <`, `> with >=`, `* with +`,
    // `* with /` the division makes the same test, and the general algorithm writes the same digits
    if (product - scaled as f64).abs() > product * ROUNDING {
        return None;
    }
    // the division is exact arithmetic rounded once, as parsing the decimal is
    // mutants-equivalent: `/ with %`, `/ with *` gives a whole number, which `size` is not
    let exact = scaled as f64 / DECIMAL_SCALE as f64 == size;
    // one test rather than three, whether a float is a short decimal is not always predictable
    // mutants-equivalent: `< with ==`, `< with <=` 10^7 is written as an integral float
    (exact & (size >= 1e-5) & (size < 1e7)).then_some(scaled)
}

/// A line break and the indentation after it, as much of that as one write holds.
const NEWLINE: [u8; 32] = *b"\n                               ";

/// Write a line break and indentation to `buf` at `pos`, `len` bytes in all, where there is not
/// the room for [`NEWLINE`] or they are longer than it.
#[cold]
#[inline(never)]
fn newline_slow<B: JsonBuffer>(buf: &mut B, pos: usize, len: usize) -> Result<(), B::Error> {
    let end = pos + len;
    if end > buf.len() {
        grow(buf, end)?;
    }
    line(buf, pos, len);
    Ok(())
}

/// The most bytes that [`JsonWriter::put_line`] is given.
const PUT_MAX: usize = 16;

/// The room that [`JsonWriter::put_line`] writes in without making the buffer longer.
// mutants-equivalent: `+ with *` with less room than that the slow path writes the same
const LINE_ROOM: usize = PUT_MAX + NEWLINE.len();

/// The room that [`JsonWriter::end_of`] writes indented JSON in without making the buffer longer:
/// two line breaks and the bracket and comma between them.
// mutants-equivalent: `+ with *` with less room than that the slow path writes the same
const END_ROOM: usize = 2 * NEWLINE.len() + 2;

/// Write a line break and indentation to `buf` at `pos`, `len` bytes in all, which there is the
/// room for.
#[inline]
fn line<B: JsonBuffer>(buf: &mut B, pos: usize, len: usize) {
    buf[pos] = b'\n';
    buf[pos + 1..pos + len].fill(b' ');
}

/// Write `bytes` to `buf` at `pos` and a line break and indentation of `len` bytes in all after
/// the first `advance` of them, where [`JsonWriter::put_line`] does not have the room it wants
/// or the line is longer than [`NEWLINE`].
#[cold]
#[inline(never)]
fn put_line_slow<B: JsonBuffer>(
    buf: &mut B,
    pos: usize,
    bytes: &[u8],
    advance: usize,
    len: usize,
) -> Result<(), B::Error> {
    let after = pos + advance;
    // mutants-timeout: `+ with * in put_line_slow` the buffer is made far too long
    let end = (pos + bytes.len()).max(after + len);
    if end > buf.len() {
        grow(buf, end)?;
    }
    buf[pos..pos + bytes.len()].copy_from_slice(bytes);
    line(buf, after, len);
    Ok(())
}

/// Write the closing bracket `close` of indented JSON to `buf`, after a line break of `lead`
/// bytes at `pos` if that is not zero, and a comma and a line break of `len` bytes after it,
/// where [`JsonWriter::end_of`] does not have the room it wants or a line is longer than
/// [`NEWLINE`].
#[cold]
#[inline(never)]
fn end_slow<B: JsonBuffer>(buf: &mut B, pos: usize, lead: usize, len: usize, close: u8) -> Result<(), B::Error> {
    let bracket = pos + lead;
    let end = bracket + 2 + len;
    if end > buf.len() {
        grow(buf, end)?;
    }
    if lead > 0 {
        line(buf, pos, lead);
    }
    buf[bracket] = close;
    buf[bracket + 1] = b',';
    line(buf, bracket + 2, len);
    Ok(())
}

/// Write `bytes` to `buf` at `pos`, where there is not the room for them.
#[cold]
#[inline(never)]
fn put_slow<B: JsonBuffer>(buf: &mut B, pos: usize, bytes: &[u8]) -> Result<(), B::Error> {
    let end = pos + bytes.len();
    grow(buf, end)?;
    buf[pos..end].copy_from_slice(bytes);
    Ok(())
}

/// The `N` bytes of `buf` at `pos`, if it is that long.
#[inline(always)]
fn chunk<B: JsonBuffer, const N: usize>(buf: &mut B, pos: usize) -> Option<&mut [u8; N]> {
    // mutants-timeout: `with None` `put` never finds room
    // found without the sum `pos + N`, which a range would check for overflow
    buf.get_mut(pos..).and_then(|spare| spare.first_chunk_mut())
}

/// Write what a [`CustomFormat`] has after a value or an opening bracket to `buf` at `pos`: the
/// item separator if `separator`, then the line break and indentation if it has them.
///
/// Returns the position after them.
#[inline(never)]
fn custom_tail<B: JsonBuffer>(
    buf: &mut B,
    pos: usize,
    format: &CustomFormat<'_>,
    separator: bool,
) -> Result<usize, B::Error> {
    let item = if separator { format.item.as_bytes() } else { &[] };
    let line = pos.saturating_add(item.len());
    let end = line.saturating_add(format.line_len());
    // mutants-equivalent: `> with >=` grows a byte before it has to
    if end > buf.len() {
        grow(buf, end)?;
    }
    buf[pos..line].copy_from_slice(item);
    if let Some(indent) = format.indent {
        buf[line] = b'\n';
        if !indent.is_empty() {
            for level in buf[line + 1..end].chunks_exact_mut(indent.len()) {
                level.copy_from_slice(indent.as_bytes());
            }
        }
    }
    Ok(end)
}

/// Write what a [`CustomFormat`] has between a key and its value to `buf` at `pos`.
///
/// Returns the position after it.
#[inline(never)]
fn custom_key_separator<B: JsonBuffer>(buf: &mut B, pos: usize, format: &CustomFormat<'_>) -> Result<usize, B::Error> {
    let key = format.key.as_bytes();
    let end = pos + key.len();
    // mutants-equivalent: `> with >=` grows a byte before it has to
    if end > buf.len() {
        grow(buf, end)?;
    }
    buf[pos..end].copy_from_slice(key);
    Ok(end)
}

/// The delete character, the one ASCII character that Python's `json` escapes and JSON does not
/// need escaped.
const DEL: u8 = 0x7f;

/// Not zero if a byte of `word` is the delete character.
#[inline(always)]
fn delete_mask(word: u64) -> u64 {
    // mutants-equivalent: `delete_mask -> u64 with 1` every string is then written by the slow
    // path, which writes it the same
    let delete = word ^ (ONES * DEL as u64);
    // a byte that is zero, which the delete character is in `delete`, borrows
    // mutants-equivalent: `& with |` more strings are written by the slow path
    let borrowed = delete.wrapping_sub(ONES) & !delete;
    // mutants-equivalent: `& with |`, `& with ^` more strings are written by the slow path
    borrowed & HIGH_BITS
}

/// Which characters of a string are escaped beyond those JSON requires.
#[derive(Clone, Copy)]
struct Escape {
    /// Every character that is not ASCII.
    ascii: bool,
    /// The delete character, when `ascii` is set.
    delete: bool,
}

impl Escape {
    /// The characters that JSON requires escaped and no more.
    const JSON: Self = Self {
        ascii: false,
        delete: false,
    };

    /// Like [`escape_mask`], with the bytes that these settings add: not zero if a byte of `word`
    /// cannot be copied as it is.
    ///
    /// `F` is the writer's format, and the settings are not read unless its [`JsonFormat::ASCII`]
    /// is true.
    #[inline(always)]
    fn mask<F: JsonFormat>(self, word: u64) -> u64 {
        // mutants-equivalent: `mask -> u64 with 1` every string is written by the slow path
        self.mask_pair::<F>(word, word)
    }

    /// [`mask`](Self::mask) for two words at once: not zero if a byte of either cannot be copied
    /// as it is.
    #[inline(always)]
    fn mask_pair<F: JsonFormat>(self, first: u64, second: u64) -> u64 {
        // mutants-equivalent: `mask_pair -> u64 with 1` every string is written by the slow path
        let mut mask = escape_mask(first) | escape_mask(second);
        // mutants-equivalent: `&& with ||` the slow path writes a string as it is unless `ascii`
        if F::ASCII && self.ascii {
            // one test of the high bits for the two words
            // mutants-equivalent: `& with |`, `& with ^` more strings are written by the slow path
            mask |= (first | second) & HIGH_BITS;
            if self.delete {
                mask |= delete_mask(first) | delete_mask(second);
            }
        }
        mask
    }
}

/// Write the string `src` to `buf` at `pos` with every character that is not ASCII as a `\u`
/// escape, and the delete character too if `escape_del`.
///
/// Returns the position after the string, its closing quote and `end`.
#[inline(never)]
fn string_ascii<B: JsonBuffer>(
    buf: &mut B,
    pos: usize,
    src: &[u8],
    end: u8,
    escape_del: bool,
) -> Result<usize, B::Error> {
    // the most that one character is written as, a pair of `\u` escapes
    const CHAR_MAX: usize = 12;
    // the room for a character, and the closing quote and `end`, which follow the last one
    // mutants-equivalent: `+ with *` ten bytes more, within the room a writer keeps beyond the JSON
    const CHAR_ROOM: usize = CHAR_MAX + 2;
    // the caller made the buffer long enough for the string as it is and three bytes more
    buf[pos] = b'"';
    let mut pos = pos + 1;
    let mut index = 0;
    while index < src.len() {
        // mutants-equivalent: `< with <=`, `+ with *` grows sooner than it has to
        if buf.len() < pos + CHAR_ROOM {
            grow(buf, pos + CHAR_ROOM)?;
        }
        let byte = src[index];
        // mutants-equivalent: `< with <=` a character never starts with 0x80
        if byte < 0x80 {
            if byte == DEL && escape_del {
                pos = unicode_escape(buf, pos, u32::from(DEL));
            } else {
                let escape = &ESCAPES[byte as usize];
                buf[pos..pos + 8].copy_from_slice(escape);
                pos += escape[7] as usize;
            }
            // mutants-timeout: `+= with *=` the index stays at zero
            index += 1;
            continue;
        }
        // `src` is the bytes of a `str`, so a leading byte has its continuation bytes after it
        let continuation = |offset: usize| u32::from(src[index + offset] & 0x3f);
        // the bits that each byte gives are in places of their own
        // mutants-equivalent: `| with ^` the parts share no bits
        let (code, len) = if byte < 0xe0 {
            // mutants-equivalent: `| with ^` the parts share no bits
            (u32::from(byte & 0x1f) << 6 | continuation(1), 2)
        } else if byte < 0xf0 {
            // mutants-equivalent: `| with ^` the parts share no bits
            (u32::from(byte & 0x0f) << 12 | continuation(1) << 6 | continuation(2), 3)
        } else {
            (
                // mutants-equivalent: `| with ^` the parts share no bits
                u32::from(byte & 0x07) << 18 | continuation(1) << 12 | continuation(2) << 6 | continuation(3),
                4,
            )
        };
        if code < 0x1_0000 {
            pos = unicode_escape(buf, pos, code);
        } else {
            // a surrogate pair, as UTF-16 has the character
            let offset = code - 0x1_0000;
            pos = unicode_escape(buf, pos, 0xd800 + (offset >> 10));
            pos = unicode_escape(buf, pos, 0xdc00 + (offset & 0x3ff));
        }
        // mutants-timeout: `+= with *=` the index stays at zero
        index += len;
    }
    buf[pos] = b'"';
    buf[pos + 1] = end;
    Ok(pos + 2)
}

/// Write `\u` and the four hex digits of `unit`, which is less than 2^16, to `buf` at `pos`, where
/// there is room for them.
///
/// Returns the position after them.
#[inline(always)]
fn unicode_escape<B: JsonBuffer>(buf: &mut B, pos: usize, unit: u32) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digit = |shift: u32| HEX[(unit >> shift & 0xf) as usize];
    buf[pos..pos + 6].copy_from_slice(&[b'\\', b'u', digit(12), digit(8), digit(4), digit(0)]);
    pos + 6
}

/// Make `buf` at least `len` long.
#[cold]
#[inline(never)]
fn grow<B: JsonBuffer>(buf: &mut B, len: usize) -> Result<(), B::Error> {
    // mutants-timeout: `grow with Ok(())` `put` never finds room
    let current = buf.len();
    // mutants-equivalent: `+ with -` only how fast the buffer grows
    // mutants-timeout: `+ with *` the buffer is made thousands of times too long
    let ahead = len.max(current + current.min(B::MAX_STEP.get())).max(B::MIN_LEN);
    let capacity = buf.capacity();
    // an allocation that holds what is written is not left for the sake of the bytes ahead
    let len = if len <= capacity { ahead.min(capacity) } else { ahead };
    buf.extend_zeroed(len)
}

/// Copy `src` to `dst`, which is the same length, as far as the first chunk of it that has a byte
/// to escape.
///
/// Returns `None` if all of `src` was copied, otherwise the length of a prefix that needs no
/// escaping and has been copied.
#[inline(always)]
fn copy_unescaped<F: JsonFormat>(dst: &mut [u8], src: &[u8], escape: Escape) -> Option<usize> {
    // mutants-equivalent: `with Some(0)` `string_escaped` then writes the whole string
    let len = src.len();
    if len >= 16 {
        let mut offset = 0;
        let (src_chunks, _) = src.as_chunks::<16>();
        let (dst_chunks, _) = dst.as_chunks_mut::<16>();
        for (d, s) in dst_chunks.iter_mut().zip(src_chunks) {
            let (low, high) = (s.first_chunk().unwrap(), s.last_chunk().unwrap());
            if escape.mask_pair::<F>(word(low), word(high)) != 0 {
                return Some(offset);
            }
            *d = *s;
            // mutants-equivalent: `+= with *=` `string_escaped` then starts from the first byte
            offset += 16;
        }
        // the last 16 bytes, which overlap the chunks above unless `len` is a multiple of 16
        let s: &[u8; 16] = src.last_chunk().unwrap();
        let (low, high) = (s.first_chunk().unwrap(), s.last_chunk().unwrap());
        if escape.mask_pair::<F>(word(low), word(high)) != 0 {
            return Some(offset);
        }
        *dst.last_chunk_mut().unwrap() = *s;
        None
    } else if len >= 8 {
        let (first, last): (&[u8; 8], &[u8; 8]) = (src.first_chunk().unwrap(), src.last_chunk().unwrap());
        if escape.mask_pair::<F>(word(first), word(last)) != 0 {
            return Some(0);
        }
        *dst.first_chunk_mut().unwrap() = *first;
        *dst.last_chunk_mut().unwrap() = *last;
        None
    } else if len >= 4 {
        let (first, last): (&[u8; 4], &[u8; 4]) = (src.first_chunk().unwrap(), src.last_chunk().unwrap());
        // mutants-equivalent: `| with ^` the halves share no bits
        // mutants-equivalent: `| with &`, `<< with >>` zero bytes, which send the string to `string_escaped`
        let both = u64::from(u32::from_le_bytes(*first)) | (u64::from(u32::from_le_bytes(*last)) << 32);
        if escape.mask::<F>(both) != 0 {
            return Some(0);
        }
        *dst.first_chunk_mut().unwrap() = *first;
        *dst.last_chunk_mut().unwrap() = *last;
        None
    } else if len > 0 {
        // one to three bytes, all of them among the first, the middle and the last
        let (first, middle, last) = (src[0], src[len / 2], src[len - 1]);
        // the unused bytes of the word are filled with a character that needs no escape
        let all = u64::from_le_bytes([first, middle, last, b' ', b' ', b' ', b' ', b' ']);
        if escape.mask::<F>(all) != 0 {
            return Some(0);
        }
        dst[0] = first;
        dst[len / 2] = middle;
        dst[len - 1] = last;
        None
    } else {
        None
    }
}

/// Write the string `src` to `buf` at `pos`, a step of the buffer at a time, so that the buffer
/// is not made longer by the whole of a long string and then written from its start.
///
/// Returns the position after the string, its closing quote and `end`.
#[cold]
#[inline(never)]
fn string_long<B: JsonBuffer, F: JsonFormat>(
    buf: &mut B,
    pos: usize,
    src: &[u8],
    end: u8,
    escape: Escape,
) -> Result<usize, B::Error> {
    let mut copied = 0;
    for piece in src.chunks(B::MAX_STEP.get()) {
        let start = pos + 1 + copied;
        // with the closing quote and `end`, which follow the last piece
        // mutants-timeout: `+ with *` the buffer is made thousands of times too long
        let after = start + piece.len() + 2;
        // mutants-equivalent: `> with >=` grows a byte before it has to
        if after > buf.len() {
            grow(buf, after)?;
        }
        if let Some(unescaped) = copy_unescaped::<F>(&mut buf[start..start + piece.len()], piece, escape) {
            if F::ASCII && escape.ascii {
                return string_ascii(buf, pos, src, end, escape.delete);
            }
            buf[pos] = b'"';
            return string_escaped(buf, pos, src, copied + unescaped, end);
        }
        copied += piece.len();
    }
    let close = pos + 1 + copied;
    buf[pos] = b'"';
    buf[close] = b'"';
    buf[close + 1] = end;
    Ok(close + 2)
}

/// Finish writing the string `src` to `buf`, of which the opening quote, at `pos`, and the first
/// `start` bytes have been written.
///
/// Returns the position after the string, its closing quote and `end`.
#[inline(never)]
fn string_escaped<B: JsonBuffer>(
    buf: &mut B,
    pos: usize,
    src: &[u8],
    start: usize,
    end: u8,
) -> Result<usize, B::Error> {
    // the most that eight bytes can be written as, each of them as a `\u` escape, with the
    // eight bytes each write covers
    // mutants-equivalent: `+ with *` more room than a chunk needs
    const CHUNK_MAX: usize = 7 * 6 + 8;
    let mut pos = pos + 1 + start;
    let (chunks, rest) = src[start..].as_chunks::<8>();
    for chunk in chunks {
        // mutants-equivalent: `< with <=` grows sooner than it has to
        // mutants-timeout: `< with >` the buffer is made longer for every chunk
        if buf.len() < pos + CHUNK_MAX {
            grow(buf, pos + CHUNK_MAX)?;
        }
        let dst = &mut buf[pos..pos + CHUNK_MAX];
        if escape_mask(word(chunk)) == 0 {
            *dst.first_chunk_mut().unwrap() = *chunk;
            // mutants-timeout: `+= with *=` the position is wrong, a test fails and two hang
            pos += 8;
        } else {
            // without a branch per byte, which could not be predicted
            let mut written = 0;
            for &byte in chunk {
                let escape = &ESCAPES[byte as usize];
                dst[written..written + 8].copy_from_slice(escape);
                written += escape[7] as usize;
            }
            pos += written;
        }
    }
    // mutants-equivalent: `< with <=`, `+ with *` grows sooner than it has to
    if buf.len() < pos + CHUNK_MAX {
        // mutants-equivalent: `+ with -`, `+ with *` `grow` at least doubles the buffer
        grow(buf, pos + CHUNK_MAX)?;
    }
    let dst = &mut buf[pos..pos + CHUNK_MAX];
    let mut written = 0;
    for &byte in rest {
        let escape = &ESCAPES[byte as usize];
        dst[written..written + 8].copy_from_slice(escape);
        written += escape[7] as usize;
    }
    dst[written] = b'"';
    dst[written + 1] = end;
    Ok(pos + written + 2)
}

/// The digits of `n`, which is less than 10^8, without leading zeros.
///
/// Returns the ASCII digits in the low bytes of a word, with zero bytes above them, and the
/// number of digits.
#[inline(always)]
fn up_to_eight_digits(n: u32) -> (u64, usize) {
    let digits = eight_digits(n);
    // the last digit is kept when `n` is zero
    let leading_zeros = (digits | (1 << 56)).trailing_zeros() / 8;
    let shift = leading_zeros * 8;
    ((digits >> shift) + (ASCII_ZEROS >> shift), 8 - leading_zeros as usize)
}

/// The eight decimal digits of `n`, which is less than 10^8, as bytes holding 0 to 9 with the
/// most significant digit in the lowest byte.
#[inline(always)]
fn eight_digits(n: u32) -> u64 {
    // two numbers of four digits in the two halves, the upper four digits in the lower half
    // mutants-equivalent: `| with ^` the halves share no bits
    let fours = u64::from(n / 10_000) | (u64::from(n % 10_000) << 32);
    // four numbers of two digits, in 16 bits each
    let hundreds = ((fours * 5243) >> 19) & 0x0000_007f_0000_007f;
    // mutants-equivalent: `| with ^` the two sides share no bits
    let twos = hundreds | ((fours - hundreds * 100) << 16);
    let tens = ((twos * 103) >> 10) & 0x000f_000f_000f_000f;
    // mutants-equivalent: `| with ^` the two sides share no bits
    tens | ((twos - tens * 10) << 8)
}

const ASCII_ZEROS: u64 = ONES * b'0' as u64;

const DECIMAL_SCALE: u64 = 100_000_000;

/// How far `value * 10^8` can be from a whole number when `value` is a short decimal, as a
/// fraction of it: the rounding of the decimal to a float and of the product, with room to spare.
// mutants-equivalent: `* with +`, `* with /` only how many floats `short_decimal` turns away early
const ROUNDING: f64 = 4.0 * f64::EPSILON;

/// The most that [`JsonWriter::decimal`] writes: a sign, seven digits, a point, eight digits and
/// a comma.
const DECIMAL_MAX: usize = 18;

#[inline(always)]
fn word(bytes: &[u8; 8]) -> u64 {
    // mutants-equivalent: `with 0`, `with 1` a zero byte is escaped, so `string_escaped` writes the string
    u64::from_le_bytes(*bytes)
}

/// The digits of `n`, which is less than 10^4, as bytes holding 0 to 9 with the most significant
/// digit in the lowest byte.
#[inline(always)]
fn four_digits(n: u32) -> u32 {
    let hundreds = (n * 5243) >> 19;
    // mutants-equivalent: `| with ^` the two sides share no bits
    let twos = hundreds | ((n - hundreds * 100) << 16);
    let tens = ((twos * 103) >> 10) & 0x000f_000f;
    // mutants-equivalent: `| with ^` the two sides share no bits
    tens | ((twos - tens * 10) << 8)
}

/// Copy `src`, which is at most 32 bytes, to the start of `dst`.
#[inline(always)]
fn copy_short(dst: &mut [u8], src: &[u8]) {
    let len = src.len();
    let dst = &mut dst[..len];
    if len >= 16 {
        let (first, last): (&[u8; 16], &[u8; 16]) = (src.first_chunk().unwrap(), src.last_chunk().unwrap());
        *dst.first_chunk_mut().unwrap() = *first;
        *dst.last_chunk_mut().unwrap() = *last;
    } else if len >= 8 {
        let (first, last): (&[u8; 8], &[u8; 8]) = (src.first_chunk().unwrap(), src.last_chunk().unwrap());
        *dst.first_chunk_mut().unwrap() = *first;
        *dst.last_chunk_mut().unwrap() = *last;
    } else if len >= 4 {
        let (first, last): (&[u8; 4], &[u8; 4]) = (src.first_chunk().unwrap(), src.last_chunk().unwrap());
        *dst.first_chunk_mut().unwrap() = *first;
        *dst.last_chunk_mut().unwrap() = *last;
    // mutants-equivalent: `> with >=` the text of a float is never empty
    } else if len > 0 {
        // mutants-equivalent: `/ with %` both are 1 for three bytes, the shortest text of a float
        let (first, middle, last) = (src[0], src[len / 2], src[len - 1]);
        dst[0] = first;
        // mutants-equivalent: `/ with %` as above
        dst[len / 2] = middle;
        dst[len - 1] = last;
    }
}

/// The high bit of each byte of `word` which has to be escaped in a JSON string: a control
/// character, `"` or `\`. A byte above one which has to be escaped may be marked too, so only the
/// lowest set bit says where an escape is.
#[inline(always)]
fn escape_mask(word: u64) -> u64 {
    // mutants-equivalent: `with 1` every string then goes to `string_escaped`
    let control = word.wrapping_sub(ONES * 0x20);
    let quote = (word ^ (ONES * b'"' as u64)).wrapping_sub(ONES);
    let backslash = (word ^ (ONES * b'\\' as u64)).wrapping_sub(ONES);
    // mutants-equivalent: `& with |`, `& with ^`, `| with ^` still not zero where a byte has to be escaped
    (control | quote | backslash) & !word & HIGH_BITS
}

/// What each byte is written as in a JSON string, with the length of that in the last byte: the
/// byte itself, or its escape sequence.
static ESCAPES: [[u8; 8]; 256] = {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut table = [[0u8; 8]; 256];
    let mut byte = 0;
    while byte < 256 {
        table[byte] = if byte < 0x20 {
            [b'\\', b'u', b'0', b'0', HEX[byte >> 4], HEX[byte & 0xf], 0, 6]
        } else {
            [byte as u8, 0, 0, 0, 0, 0, 0, 1]
        };
        byte += 1;
    }
    let short = [
        (0x08, b'b'),
        (0x09, b't'),
        (0x0a, b'n'),
        (0x0c, b'f'),
        (0x0d, b'r'),
        (b'"', b'"'),
        (b'\\', b'\\'),
    ];
    let mut i = 0;
    while i < short.len() {
        table[short[i].0 as usize] = [b'\\', short[i].1, 0, 0, 0, 0, 0, 2];
        i += 1;
    }
    table
};

const ONES: u64 = 0x0101_0101_0101_0101;

const HIGH_BITS: u64 = 0x8080_8080_8080_8080;
