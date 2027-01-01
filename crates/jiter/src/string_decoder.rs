use std::ops::Range;
use std::str::{from_utf8, from_utf8_unchecked};

use crate::errors::{JsonError, JsonErrorType, json_err, json_error};
use crate::simd::decode_string_chunk;

pub type Tape = Vec<u8>;

/// `'t` is the lifetime of the tape (reusable buffer), `'j` is the lifetime of the JSON data itself
/// data must outlive tape, so if you return data with the lifetime of tape,
/// a slice of data the original JSON data is okay too
pub trait AbstractStringDecoder<'t, 'j>
where
    'j: 't,
{
    type Output: std::fmt::Debug;

    fn decode(
        data: &'j [u8],
        index: usize,
        tape: &'t mut Tape,
        allow_partial: bool,
    ) -> Result<(Self::Output, usize), JsonError>;
}

pub struct StringDecoder;

#[derive(Debug)]
pub enum StringOutputType<'t, 'j>
where
    'j: 't,
{
    Tape(&'t str),
    Data(&'j str),
}

/// This submodule is used to create a safety boundary where the `ascii_only`
/// flag can be used to carry soundness information about the string.
mod string_output {
    use std::borrow::Cow;

    use super::StringOutputType;

    #[derive(Debug)]
    pub struct StringOutput<'t, 'j>
    where
        'j: 't,
    {
        pub(crate) data: StringOutputType<'t, 'j>,
        // SAFETY: this is used as an invariant to determine if the string is ascii only
        // so this should not be set except when known
        ascii_only: bool,
    }

    impl From<StringOutput<'_, '_>> for String {
        fn from(val: StringOutput) -> Self {
            match val.data {
                StringOutputType::Tape(s) | StringOutputType::Data(s) => s.to_owned(),
            }
        }
    }

    impl<'j> From<StringOutput<'_, 'j>> for Cow<'j, str> {
        fn from(val: StringOutput<'_, 'j>) -> Self {
            match val.data {
                StringOutputType::Tape(s) => s.to_owned().into(),
                StringOutputType::Data(s) => s.into(),
            }
        }
    }

    impl<'t, 'j> StringOutput<'t, 'j>
    where
        'j: 't,
    {
        /// # Safety
        ///
        /// `ascii_only` must only be set to true if the string is ASCII only
        pub unsafe fn tape(data: &'t str, ascii_only: bool) -> Self {
            StringOutput {
                data: StringOutputType::Tape(data),
                ascii_only,
            }
        }

        /// # Safety
        ///
        /// `ascii_only` must only be set to true if the string is ASCII only
        pub unsafe fn data(data: &'j str, ascii_only: bool) -> Self {
            StringOutput {
                data: StringOutputType::Data(data),
                ascii_only,
            }
        }

        pub fn as_str(&self) -> &'t str {
            match self.data {
                StringOutputType::Tape(s) | StringOutputType::Data(s) => s,
            }
        }

        pub fn ascii_only(&self) -> bool {
            // mutants-equivalent: `with false` the flag only selects a faster way to build a Python string
            self.ascii_only
        }
    }
}

pub use string_output::StringOutput;

impl<'t, 'j> AbstractStringDecoder<'t, 'j> for StringDecoder
where
    'j: 't,
{
    type Output = StringOutput<'t, 'j>;

    fn decode(
        data: &'j [u8],
        index: usize,
        tape: &'t mut Tape,
        allow_partial: bool,
    ) -> Result<(Self::Output, usize), JsonError> {
        Self::decode_as(data, index, tape, allow_partial, None)
    }
}

impl StringDecoder {
    /// Like [`AbstractStringDecoder::decode`], for any output that can be made from a [`StringOutput`].
    ///
    /// # Arguments
    ///
    /// - `from_wtf8`: Makes the output from a string with a lone surrogate, which is not UTF-8 but
    ///   [WTF-8](https://simonsapin.github.io/wtf-8/). With `None` a lone surrogate is an error.
    pub fn decode_as<'t, 'j: 't, T: From<StringOutput<'t, 'j>>>(
        data: &'j [u8],
        index: usize,
        tape: &'t mut Tape,
        allow_partial: bool,
        from_wtf8: Option<fn(&'t [u8]) -> T>,
    ) -> Result<(T, usize), JsonError> {
        let start = index + 1;

        match decode_string_chunk(data, start, true, allow_partial)? {
            (StringChunk::StringEnd, ascii_only, index) => {
                let s = to_str(&data[start..index], ascii_only, start, index == data.len())?;
                // SAFETY: `ascii_only` tracks whether the decoded string contains only ASCII.
                Ok((
                    unsafe { StringOutput::data(s, ascii_only) }.into(),
                    (index + 1).min(data.len()),
                ))
            }
            (StringChunk::Backslash, ascii_only, index) => {
                decode_to_tape(data, index, tape, start, ascii_only, allow_partial, from_wtf8)
            }
        }
    }
}

/// Cap on the tape capacity reserved when a string turns out to contain escapes. The rest of the
/// input bounds the decoded length, so reserving it makes a short string a single allocation; the
/// cap stops a short string near the start of a large document reserving the whole document.
const MAX_TAPE_RESERVE: usize = 8192;

fn decode_to_tape<'t, 'j: 't, T: From<StringOutput<'t, 'j>>>(
    data: &'j [u8],
    mut index: usize,
    tape: &'t mut Tape,
    start: usize,
    mut ascii_only: bool,
    allow_partial: bool,
    from_wtf8: Option<fn(&'t [u8]) -> T>,
) -> Result<(T, usize), JsonError> {
    tape.clear();
    // mutants-equivalent: `- with +`, `- with /` only a capacity
    tape.reserve((data.len() - start).min(MAX_TAPE_RESERVE));
    let mut chunk_start = start;
    // `start..end` is the string without its closing quote or an escape the input ends inside
    let (ascii_only, end, index) = loop {
        // on_backslash
        tape.extend_from_slice(&data[chunk_start..index]);
        let backslash = index;
        // mutants-timeout: `+= with -=` the parser never finishes
        index += 1;
        if let Some(next_inner) = data.get(index) {
            match next_inner {
                b'"' | b'\\' | b'/' => tape.push(*next_inner),
                b'b' => tape.push(b'\x08'),
                b'f' => tape.push(b'\x0C'),
                b'n' => tape.push(b'\n'),
                b'r' => tape.push(b'\r'),
                b't' => tape.push(b'\t'),
                b'u' => match parse_escape(data, index, from_wtf8.is_some()) {
                    Ok((escape, new_index)) => {
                        ascii_only = false;
                        index = new_index;
                        match escape {
                            DecodedEscape::Scalar(c) => tape.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
                            DecodedEscape::LoneSurrogate(n) => push_lone_surrogate(tape, n),
                        }
                    }
                    Err(e) if allow_partial && e.error_type == JsonErrorType::EofWhileParsingString => {
                        break (ascii_only, backslash, e.index);
                    }
                    Err(e) => return Err(e),
                },
                _ => return json_err!(InvalidEscape, index),
            }
            // mutants-timeout: `+= with -=` the parser never finishes
            index += 1;
        } else {
            if allow_partial {
                break (ascii_only, backslash, index);
            }
            return json_err!(EofWhileParsingString, index);
        }

        // An escape is often followed directly by another, as in `\r\n` or a surrogate pair.
        // Checking for that here saves a call to the scan that would stop on its first byte.
        if data.get(index) == Some(&b'\\') {
            chunk_start = index;
            continue;
        }
        match decode_string_chunk(data, index, ascii_only, allow_partial)? {
            (StringChunk::StringEnd, ascii_only, new_index) => {
                tape.extend_from_slice(&data[index..new_index]);
                break (ascii_only, new_index, (new_index + 1).min(data.len()));
            }
            (StringChunk::Backslash, ascii_only_new, index_new) => {
                ascii_only = ascii_only_new;
                chunk_start = index;
                index = index_new;
            }
        }
    };
    let truncated = end == data.len();
    match to_str(tape, ascii_only, start, truncated) {
        // SAFETY: `ascii_only` tracks whether the decoded string contains only ASCII.
        Ok(s) => Ok((unsafe { StringOutput::tape(s, ascii_only) }.into(), index)),
        Err(e) => Ok((non_utf8_tape(tape, data, start..end, from_wtf8, e)?, index)),
    }
}

/// Check the original bytes before accepting a lone surrogate. Only an escape can introduce one.
#[cold]
#[inline(never)]
fn non_utf8_tape<'t, T>(
    tape: &'t [u8],
    data: &[u8],
    range: Range<usize>,
    from_wtf8: Option<fn(&'t [u8]) -> T>,
    error: JsonError,
) -> Result<T, JsonError> {
    // Escapes shorten the tape, so an error must be positioned in the input.
    let input = to_str(&data[range.clone()], false, range.start, range.end == data.len())?;
    // Drop the same incomplete trailing bytes as in the input.
    let incomplete = range.len() - input.len();
    let from_wtf8 = from_wtf8.ok_or(error)?;
    Ok(from_wtf8(&tape[..tape.len() - incomplete]))
}

/// WTF-8 encodes a lone surrogate in the three-byte form of UTF-8.
#[cold]
#[inline(never)]
fn push_lone_surrogate(tape: &mut Tape, n: u16) {
    debug_assert!((0xD800..=0xDFFF).contains(&n));
    tape.push(0xE0 + (n >> 12) as u8);
    tape.push(0x80 + (n >> 6 & 0x3F) as u8);
    tape.push(0x80 + (n & 0x3F) as u8);
}

pub(crate) enum StringChunk {
    StringEnd,
    Backslash,
}

/// Check that the bytes of a decoded string are UTF-8 and return them as a `str`.
///
/// # Arguments
///
/// - `bytes`: The decoded string, without its quotes.
/// - `ascii_only`: Whether `bytes` is known to be ASCII, in which case it is not checked.
/// - `start`: The index in the JSON data the string's contents start at, used to position an error.
/// - `truncated`: Whether the string was cut short by the end of the input instead of being closed
///   by a quote. This is narrower than partial strings being allowed: only a truncated string can
///   end inside a character, so only then is an incomplete UTF-8 sequence at its end dropped
///   rather than reported. Callers that got to the end of the string through
///   [`StringChunk::StringEnd`] pass `index == data.len()`, since the scan only reports `StringEnd`
///   there when partial strings are allowed and no closing quote was found. When the
///   input ends inside an escape this is `false`: the bytes stop at the backslash, so an incomplete
///   sequence before it is already invalid.
///
/// # Returns
///
/// The string, or an `InvalidUnicodeCodePoint` error at the first byte that is not valid UTF-8.
fn to_str(bytes: &[u8], ascii_only: bool, start: usize, truncated: bool) -> Result<&str, JsonError> {
    if ascii_only {
        // safety: in this case we've already confirmed that all characters are ascii, we can safely
        // transmute from bytes to str
        Ok(unsafe { from_utf8_unchecked(bytes) })
    } else {
        match from_utf8(bytes) {
            Ok(s) => Ok(s),
            Err(e) if truncated && e.error_len().is_none() => {
                // In a truncated string, we handle incomplete (not invalid) UTF-8 sequences
                // by truncating to the last valid UTF-8 boundary
                // (`error_len()` is `None` for incomplete sequences)
                let valid_up_to = e.valid_up_to();
                // SAFETY: `valid_up_to()` returns the byte index up to which the input is valid UTF-8
                Ok(unsafe { from_utf8_unchecked(&bytes[..valid_up_to]) })
            }
            Err(e) => Err(json_error!(InvalidUnicodeCodePoint, start + e.valid_up_to())),
        }
    }
}

enum DecodedEscape {
    Scalar(char),
    LoneSurrogate(u16),
}

/// Decode a `\uXXXX` escape and return the index of its last digit. Only a pair consumes a second escape.
///
/// Adapted from <https://github.com/serde-rs/json/blob/v1.0.107/src/read.rs#L872-L945>
#[inline(always)]
fn parse_escape(data: &[u8], index: usize, allow_lone: bool) -> Result<(DecodedEscape, usize), JsonError> {
    // mutants-timeout: `with Ok((` the parser never finishes
    let (n, index) = parse_u4(data, index)?;
    if let Some(c) = char::from_u32(u32::from(n)) {
        return Ok((DecodedEscape::Scalar(c), index));
    }
    // The only u16 values that are not Unicode scalars are surrogates.
    let error = if n >= 0xDC00 {
        json_error!(LoneLeadingSurrogateInHexEscape, index)
    } else {
        match data.get(index + 1..index + 3) {
            Some(b"\\u") => {
                let (low, end) = parse_u4(data, index + 2)?;
                if (0xDC00..=0xDFFF).contains(&low) {
                    // mutants-equivalent: `| with ^` the two halves share no bits
                    let code = (((u32::from(n) - 0xD800) << 10) | (u32::from(low) - 0xDC00)) + 0x1_0000;
                    return match char::from_u32(code) {
                        Some(c) => Ok((DecodedEscape::Scalar(c), end)),
                        None => json_err!(InvalidEscape, end),
                    };
                }
                json_error!(LoneLeadingSurrogateInHexEscape, end)
            }
            // A pair could still be completed. Leave both halves out of a partial string.
            None if matches!(data.get(index + 1), Some(b'\\') | None) => {
                return json_err!(EofWhileParsingString, data.len());
            }
            Some([b'\\', _]) => json_error!(UnexpectedEndOfHexEscape, index + 2),
            _ => json_error!(UnexpectedEndOfHexEscape, index + 1),
        }
    };
    if allow_lone {
        Ok((DecodedEscape::LoneSurrogate(n), index))
    } else {
        Err(error)
    }
}

fn parse_u4(data: &[u8], mut index: usize) -> Result<(u16, usize), JsonError> {
    // mutants-timeout: `with Ok((` the parser never finishes
    let mut n = 0;
    let u4 = data
        .get(index + 1..index + 5)
        .ok_or_else(|| json_error!(EofWhileParsingString, data.len()))?;

    for c in u4 {
        index += 1;
        let hex = match c {
            b'0'..=b'9' => (c & 0x0f) as u16,
            b'a'..=b'f' => (c - b'a' + 10) as u16,
            b'A'..=b'F' => (c - b'A' + 10) as u16,
            _ => return json_err!(InvalidEscape, index),
        };
        n = (n << 4) + hex;
    }
    Ok((n, index))
}

/// A string decoder that returns the range of the string.
///
/// *WARNING:* For performance reasons, this decoder does not check that the string would be valid UTF-8.
pub struct StringDecoderRange;

impl<'t, 'j> AbstractStringDecoder<'t, 'j> for StringDecoderRange
where
    'j: 't,
{
    type Output = Range<usize>;

    fn decode(
        data: &'j [u8],
        mut index: usize,
        _tape: &'t mut Tape,
        allow_partial: bool,
    ) -> Result<(Self::Output, usize), JsonError> {
        index += 1;
        let start = index;

        loop {
            // The scan is not needed to see a backslash or a quote in the first byte, which is
            // what follows an escape that is followed by another or that ends the string. The
            // ASCII flag is not used for a range, so it is passed as `false`, which lets the
            // scan ignore non-ASCII bytes.
            let chunk = match data.get(index) {
                // mutants-equivalent: `delete match arm` the scan stops at the same byte
                Some(b'\\') => (StringChunk::Backslash, false, index),
                // mutants-equivalent: `delete match arm` the scan stops at the same byte
                Some(b'"') => (StringChunk::StringEnd, false, index),
                _ => decode_string_chunk(data, index, false, allow_partial)?,
            };
            index = match chunk {
                (StringChunk::StringEnd, _, index) => {
                    let r = start..index;
                    return Ok((r, (index + 1).min(data.len())));
                }
                (StringChunk::Backslash, _, index) => index,
            };
            // mutants-timeout: `+= with -=` the parser never finishes
            index += 1;
            if let Some(next_inner) = data.get(index) {
                match next_inner {
                    // these escapes are easy to validate
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => (),
                    b'u' => match parse_escape(data, index, false) {
                        Ok((_, new_index)) => index = new_index,
                        // input ends inside the `\u` escape, keep the span before the backslash
                        Err(e) if allow_partial && e.error_type == JsonErrorType::EofWhileParsingString => {
                            return Ok((start..index - 1, e.index));
                        }
                        Err(e) => return Err(e),
                    },
                    _ => return json_err!(InvalidEscape, index),
                }
                // mutants-timeout: `+= with -=` the parser never finishes
                index += 1;
            } else if allow_partial {
                // input ends right after the backslash, keep the span before it
                return Ok((start..index - 1, index));
            } else {
                return json_err!(EofWhileParsingString, index);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// String bodies built from the pieces the decoder treats differently, long enough to cross
    /// the 16-byte SIMD chunks: ASCII runs, multi-byte characters, escapes, raw bytes that may
    /// not be UTF-8, and quotes.
    fn string_soup() -> impl Strategy<Value = Vec<u8>> {
        let piece = prop_oneof![
            8 => r"[ -!#-\[\]-~]{0,20}".prop_map(String::into_bytes),
            3 => prop::sample::select(vec!["é", "€", "😀", "\u{7f}"]).prop_map(|s| s.as_bytes().to_vec()),
            3 => prop::sample::select(vec![
                "\\n", "\\\"", "\\\\", "\\/", "\\u0041", "\\u00e9", "\\u20ac", "\\ud83d\\ude00", "\\ud83d", "\\ude00",
                "\\u0000", "\\u12", "\\x", "\\",
            ])
            .prop_map(|s| s.as_bytes().to_vec()),
            2 => prop::collection::vec(0x80u8.., 1..4),
            1 => prop::collection::vec(any::<u8>(), 1..3),
            2 => Just(b"\"".to_vec()),
        ];
        prop::collection::vec(piece, 0..12).prop_map(|pieces| {
            let mut data = vec![b'"'];
            data.extend(pieces.into_iter().flatten());
            data
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 8 } else { 8192 }))]

        /// What the `unsafe` users of [`StringOutput`] rely on: the output is UTF-8, it is ASCII
        /// whenever it says so, and a closed string is the one serde_json reads.
        #[test]
        fn output_upholds_its_invariants(data in string_soup(), allow_partial in any::<bool>()) {
            check_output(&data, allow_partial)?;
        }
    }

    fn check_output(data: &[u8], allow_partial: bool) -> Result<(), TestCaseError> {
        let mut tape = Tape::default();
        if let Ok((output, end)) = StringDecoder::decode(data, 0, &mut tape, allow_partial) {
            let s = output.as_str();
            prop_assert!(from_utf8(s.as_bytes()).is_ok());
            prop_assert!(!output.ascii_only() || s.is_ascii());
            prop_assert!(end <= data.len());
            if end < data.len() || !allow_partial {
                let expected: String = serde_json::from_slice(&data[..end]).unwrap();
                prop_assert_eq!(s, expected);
            } else if let Ok(expected) = serde_json::from_slice::<String>(&data[..end]) {
                prop_assert_eq!(s, expected);
            }
        }
        if let Ok((output, end)) = decode_wtf8(data, allow_partial)
            && (end < data.len() || !allow_partial)
        {
            prop_assert!(from_utf8(&data[..end]).is_ok());
            prop_assert_eq!(output, serde_json_wtf8(&data[..end]));
        }
        Ok(())
    }

    impl From<StringOutput<'_, '_>> for Vec<u8> {
        fn from(output: StringOutput<'_, '_>) -> Self {
            let s = output.as_str().as_bytes();
            assert!(from_utf8(s).is_ok(), "a lone surrogate in a `str`: {s:x?}");
            s.into()
        }
    }

    fn decode_wtf8(data: &[u8], allow_partial: bool) -> Result<(Vec<u8>, usize), JsonError> {
        StringDecoder::decode_as(data, 0, &mut Tape::default(), allow_partial, Some(<[u8]>::to_vec))
    }

    /// serde_json reads a lone surrogate as WTF-8 when deserializing bytes.
    fn serde_json_wtf8(data: &[u8]) -> Vec<u8> {
        serde_json::from_slice::<serde_bytes::ByteBuf>(data).unwrap().into_vec()
    }

    #[test]
    fn lone_surrogates_are_decoded_to_wtf8() {
        for surrogate in (0xD800..=0xDFFF).step_by(if cfg!(miri) { 97 } else { 1 }) {
            for next in ["", "é", "\\n", "\\u0000", "\\u0041", "\\ud83d\\ude00"] {
                let data = format!("\"\\u{surrogate:x}{next}\"");
                let expected = (serde_json_wtf8(data.as_bytes()), data.len());
                assert_eq!(decode_wtf8(data.as_bytes(), false), Ok(expected), "{data}");
            }
        }
        // only an escape can be a surrogate, the input itself has to be UTF-8 up to a character it ends inside
        let e = decode_wtf8(b"\"\\ud83d\xed\xa0\xbd\"", true).unwrap_err();
        assert_eq!(e, json_error!(InvalidUnicodeCodePoint, 7));
        let (output, _) = decode_wtf8(b"\"\\ud83dadmin\xf0\x9f", true).unwrap();
        assert_eq!(output, b"\xed\xa0\xbdadmin");
    }

    /// Every kind of piece the decoder treats differently, at every offset within and just past
    /// the 16-byte SIMD chunks, closed, cut short, and followed by more of the string.
    #[test]
    fn output_upholds_its_invariants_at_chunk_boundaries() {
        let pieces: [&[u8]; 20] = [
            b"",
            "é".as_bytes(),
            "€".as_bytes(),
            "😀".as_bytes(),
            b"\x7f",
            b"\\n",
            b"\\\"",
            b"\\u0041",
            b"\\u00e9",
            b"\\ud83d\\ude00",
            b"\\ud83d",
            b"\\ude00",
            b"\\u12",
            b"\\x",
            b"\\",
            b"\xc3",
            b"\xf0\x9f",
            b"\xff",
            b"\x01",
            b"\"",
        ];
        // under Miri, the offsets around the first chunk boundary and the second
        let pads: Vec<usize> = if cfg!(miri) {
            (0..=17).chain(30..=33).collect()
        } else {
            (0..=33).collect()
        };
        for pad in pads {
            for piece in pieces {
                for tail in [&b""[..], b"\"", b"tail\"", b"a longer tail of plain text\""] {
                    let mut data = vec![b'"'];
                    data.extend(std::iter::repeat_n(b'a', pad));
                    data.extend(piece);
                    data.extend(tail);
                    for allow_partial in [false, true] {
                        check_output(&data, allow_partial).unwrap_or_else(|e| {
                            panic!("{:?} partial={allow_partial}: {e}", data.escape_ascii().to_string())
                        });
                    }
                }
            }
        }
    }

    /// A backslash cannot complete a UTF-8 sequence, so one left incomplete before an escape is
    /// invalid whatever input might follow, even when the input ends inside that escape.
    #[test]
    fn incomplete_utf8_before_a_partial_escape_is_invalid() {
        let mut tape = Tape::default();
        for data in [
            &b"\"admin\xf0\x9f\\"[..],
            b"\"admin\xf0\x9f\\u00",
            b"\"\\nadmin\xf0\x9f\\",
        ] {
            let e = StringDecoder::decode(data, 0, &mut tape, true).unwrap_err();
            assert_eq!(e.error_type, JsonErrorType::InvalidUnicodeCodePoint, "{data:?}");
        }
        for (data, expected) in [(&b"\"admin\\"[..], "admin"), (b"\"adm\xc3\xa9n\\u00", "adm\u{e9}n")] {
            let (output, end) = StringDecoder::decode(data, 0, &mut tape, true).unwrap();
            assert_eq!(output.as_str(), expected);
            assert_eq!(end, data.len());
        }
    }

    /// Only a string cut short by the end of the input may lose an incomplete UTF-8 sequence; one
    /// that is closed has to be valid as it stands.
    #[test]
    fn closed_string_keeps_its_utf8_check() {
        let mut tape = Tape::default();
        for data in [&b"\"admin\xf0\x9f\""[..], b"\"\\nadmin\xf0\x9f\""] {
            let e = StringDecoder::decode(data, 0, &mut tape, true).unwrap_err();
            assert_eq!(e.error_type, JsonErrorType::InvalidUnicodeCodePoint);
        }
        for (data, expected) in [(&b"\"admin\xf0\x9f"[..], "admin"), (b"\"\\nadmin\xf0\x9f", "\nadmin")] {
            let (output, _) = StringDecoder::decode(data, 0, &mut tape, true).unwrap();
            assert_eq!(output.as_str(), expected);
        }
    }
}
