use std::mem::transmute;
#[rustfmt::skip]
use std::arch::x86_64::{
    __m128i,
    _mm_loadu_si128 as simd_load_16,
    _mm_cmpeq_epi8 as simd_eq_16,
    _mm_cmplt_epi8 as simd_lt_signed_16,
    _mm_min_epu8 as simd_min_16,
    _mm_or_si128 as simd_or_16,
    _mm_movemask_epi8 as simd_movemask_16,
    _mm_sub_epi8 as simd_sub_16,
    _mm_slli_si128 as simd_shift_bytes_16,
    _mm_and_si128 as simd_and_16,
    _mm_srli_epi16 as simd_shift_right_u16_8,
    _mm_mullo_epi16 as simd_mul_u16_8,
    _mm_add_epi16 as simd_add_u16_8,
    _mm_madd_epi16 as simd_mul_add_u16_8,
    _mm_mul_epu32 as simd_mul_u32_4,
    _mm_srli_epi64 as simd_shift_right_u64_2,
    _mm_add_epi64 as simd_add_u64_2,
};
use crate::errors::{JsonError, json_err};

use crate::number_decoder::IntChunk;
use crate::string_decoder::StringChunk;

use super::structural::{BlockMasks, DigitMasks};

use super::fallback_int::decode_int_chunk;

type SimdVec = __m128i;
const SIMD_STEP: usize = 16;

macro_rules! simd_const {
    ($array:expr) => {
        unsafe { transmute($array) }
    };
}

const ZERO_DIGIT_16: SimdVec = simd_const!([b'0'; 16]);
const NINE_VAL_16: SimdVec = simd_const!([9u8; 16]);
const LOW_BYTE_U16_8: SimdVec = simd_const!([0x00ffu16; 8]);
const TEN_U16_8: SimdVec = simd_const!([10u16; 8]);
const ALT_MUL_U16_8: SimdVec = simd_const!([100u16, 1u16, 100u16, 1u16, 100u16, 1u16, 100u16, 1u16]);
const ALT_MUL_U32_4: SimdVec = simd_const!([10000u32, 0u32, 10000u32, 0u32]);

#[inline]
#[target_feature(enable = "sse2")]
pub(super) fn classify_digit_chunk(data: &[u8; 16]) -> ([u64; 2], u32) {
    let digits = simd_sub_16(load_slice(data), ZERO_DIGIT_16);
    let count = first_non_digit(digits);
    // SAFETY: the SIMD vector and integer array are both 16 bytes; x86_64 is little-endian.
    let digits: [u64; 2] = unsafe { transmute(digits) };
    (digits, count)
}

#[inline]
#[target_feature(enable = "sse2")]
pub(crate) fn find_digit_run_end(data: &[u8], mut index: usize, limit: usize) -> Option<usize> {
    // mutants-equivalent: `<= with >`, `+ with *` the scalar loop gives the same answer
    while index + SIMD_STEP <= limit
        && let Some(byte_chunk) = data.get(index..index + SIMD_STEP)
    {
        let byte_chunk: &[u8; SIMD_STEP] = byte_chunk
            .try_into()
            .expect("a slice of `index..index + SIMD_STEP` is SIMD_STEP bytes long");
        let digits = simd_sub_16(load_slice(byte_chunk), ZERO_DIGIT_16);
        let last_digit = first_non_digit(digits);
        // mutants-timeout: `!= with ==` the parser never finishes
        if last_digit != SIMD_STEP as u32 {
            // mutants-timeout: `+ with *` the parser never finishes
            return Some(index + last_digit as usize);
        }
        // mutants-timeout: `+= with *=` the parser never finishes
        index += SIMD_STEP;
    }
    super::fallback_int::find_digit_run_end(data, index, limit)
}

#[inline]
#[target_feature(enable = "sse2")]
pub(crate) fn decode_int_chunk_big(data: &[u8], index: usize) -> (IntChunk, usize) {
    if let Some(byte_chunk) = data.get(index..index + SIMD_STEP) {
        let byte_chunk: &[u8; SIMD_STEP] = byte_chunk
            .try_into()
            .expect("a slice of `index..index + SIMD_STEP` is SIMD_STEP bytes long");
        let byte_vec = load_slice(byte_chunk);
        let digits = simd_sub_16(byte_vec, ZERO_DIGIT_16);

        let last_digit = first_non_digit(digits);
        if last_digit == 16 {
            let value = unsafe { full_calc(digits, 16) };
            // mutants-timeout: `+ with -` the parser never finishes
            (IntChunk::Ongoing(value), index + SIMD_STEP)
        } else {
            let index = index + last_digit as usize;
            if next_is_float(data, index) {
                (IntChunk::Float, index)
            } else {
                let value = unsafe { full_calc(digits, last_digit) };
                (IntChunk::Done(value), index)
            }
        }
    } else {
        decode_int_chunk(data, index, 0)
    }
}

/// position of the first byte that is not a digit, 16 if all bytes are digits
#[target_feature(enable = "sse2")]
fn first_non_digit(digits: SimdVec) -> u32 {
    let digit_mask = simd_eq_16(simd_min_16(digits, NINE_VAL_16), digits);
    (!mask_to_u32(digit_mask)).trailing_zeros()
}

// TODO: SSSE3 `_mm_maddubs_epi16` would replace the and/shift/mullo/add byte->u16 step
// TODO: SSE4.1 `_mm_packus_epi32` could pair lanes and shorten the u32->u64 reduction
#[target_feature(enable = "sse2")]
unsafe fn full_calc(digits: SimdVec, last_digit: u32) -> u64 {
    unsafe {
        let digits = match last_digit {
            0 => return 0,
            1 => simd_shift_bytes_16::<15>(digits),
            2 => simd_shift_bytes_16::<14>(digits),
            3 => simd_shift_bytes_16::<13>(digits),
            4 => simd_shift_bytes_16::<12>(digits),
            5 => simd_shift_bytes_16::<11>(digits),
            6 => simd_shift_bytes_16::<10>(digits),
            7 => simd_shift_bytes_16::<9>(digits),
            8 => simd_shift_bytes_16::<8>(digits),
            9 => simd_shift_bytes_16::<7>(digits),
            10 => simd_shift_bytes_16::<6>(digits),
            11 => simd_shift_bytes_16::<5>(digits),
            12 => simd_shift_bytes_16::<4>(digits),
            13 => simd_shift_bytes_16::<3>(digits),
            14 => simd_shift_bytes_16::<2>(digits),
            15 => simd_shift_bytes_16::<1>(digits),
            16 => digits,
            _ => unreachable!("last_digit should be at most 16"),
        };
        // 16x8-bit lanes -> 8x16-bit lanes: first digit * 10 + second digit
        let lo = simd_and_16(digits, LOW_BYTE_U16_8);
        let hi = simd_shift_right_u16_8::<8>(digits);
        let x = simd_add_u16_8(simd_mul_u16_8(lo, TEN_U16_8), hi);
        // 8x16-bit lanes -> 4x32-bit lanes: first * 100 + second
        let x = simd_mul_add_u16_8(x, ALT_MUL_U16_8);
        // 4x32-bit lanes -> 2x64-bit lanes: first * 10000 + second
        let x = simd_add_u64_2(simd_mul_u32_4(x, ALT_MUL_U32_4), simd_shift_right_u64_2::<32>(x));

        let t: [u64; 2] = transmute(x);
        t[0].wrapping_mul(100_000_000).wrapping_add(t[1])
    }
}

fn next_is_float(data: &[u8], index: usize) -> bool {
    let next = unsafe { data.get_unchecked(index) };
    matches!(next, b'.' | b'e' | b'E')
}

const QUOTE_16: SimdVec = simd_const!([b'"'; 16]);
const BACKSLASH_16: SimdVec = simd_const!([b'\\'; 16]);
const CONTROL_16: SimdVec = simd_const!([32u8; 16]);
const CONTROL_MAX_16: SimdVec = simd_const!([31u8; 16]);

// TODO: an AVX2 32-byte loop behind `is_x86_feature_detected!` may help long strings
#[inline]
#[target_feature(enable = "sse2")]
pub(crate) fn decode_string_chunk(
    data: &[u8],
    mut index: usize,
    mut ascii_only: bool,
    allow_partial: bool,
) -> Result<(StringChunk, bool, usize), JsonError> {
    let remaining = data.get(index..).unwrap_or_default();
    let (chunks, _) = remaining.as_chunks::<SIMD_STEP>();
    for byte_chunk in chunks {
        let byte_vec = load_slice(byte_chunk);

        // While the string is still ASCII the mask also marks non-ASCII bytes, so that the flag
        // can be cleared. Once it is cleared they no longer matter and only the bytes that stop
        // the scan are marked.
        let special = mask_to_u32(if ascii_only {
            string_ascii_mask(byte_vec)
        } else {
            string_stop_mask(byte_vec)
        });
        if special != 0 {
            // The position comes from the mask, not from a scalar scan of the chunk. That puts
            // the vector to general register move on the path to the returned index, which is
            // cheap here (`pmovmskb`), unlike on aarch64, where the scan is scalar for that reason.
            let mut pos = special.trailing_zeros() as usize;
            if !byte_chunk[pos].is_ascii() {
                // The first special byte is non-ASCII, which does not stop the scan: look for a
                // stop byte in the same chunk, and move on to the next chunk if there is none.
                ascii_only = false;
                let stop = mask_to_u32(string_stop_mask(byte_vec));
                if stop == 0 {
                    index += SIMD_STEP;
                    continue;
                }
                pos = stop.trailing_zeros() as usize;
            }
            index += pos;
            return match byte_chunk[pos] {
                b'"' => Ok((StringChunk::StringEnd, ascii_only, index)),
                b'\\' => Ok((StringChunk::Backslash, ascii_only, index)),
                _ => json_err!(ControlCharacterWhileParsingString, index),
            };
        }
        index += SIMD_STEP;
    }
    // we got near the end of the string, fall back to the slow path
    super::fallback_string::decode_string_chunk(data, index, ascii_only, allow_partial)
}

#[rustfmt::skip]
/// returns a mask where any non-zero byte means we don't have a simple ascii character, either
/// quote, backslash, control character, or non-ascii (above 127). The signed comparison against
/// 32 catches both control characters and bytes above 127, which are negative as i8
#[target_feature(enable = "sse2")]
fn string_ascii_mask(byte_vec: SimdVec) -> SimdVec {
    simd_or_16(
        simd_eq_16(byte_vec, QUOTE_16),
        simd_or_16(
            simd_eq_16(byte_vec, BACKSLASH_16),
            simd_lt_signed_16(byte_vec, CONTROL_16),
        )
    )
}

#[rustfmt::skip]
/// returns a mask where any non-zero byte is a character that stops the string scan: either
/// a quote, backslash, or control character
#[target_feature(enable = "sse2")]
fn string_stop_mask(byte_vec: SimdVec) -> SimdVec {
    simd_or_16(
        simd_eq_16(byte_vec, QUOTE_16),
        simd_or_16(
            simd_eq_16(byte_vec, BACKSLASH_16),
            simd_eq_16(simd_min_16(byte_vec, CONTROL_MAX_16), byte_vec),
        )
    )
}

/// one bit per byte lane, set where the comparison mask lane is 0xFF
#[target_feature(enable = "sse2")]
fn mask_to_u32(mask: SimdVec) -> u32 {
    simd_movemask_16(mask).cast_unsigned()
}

#[target_feature(enable = "sse2")]
fn load_slice(bytes: &[u8; SIMD_STEP]) -> SimdVec {
    unsafe { simd_load_16(bytes.as_ptr().cast()) }
}

const OPEN_BRACE_16: SimdVec = simd_const!([b'{'; 16]);
const CLOSE_BRACE_16: SimdVec = simd_const!([b'}'; 16]);
const OPEN_BRACKET_16: SimdVec = simd_const!([b'['; 16]);
const CLOSE_BRACKET_16: SimdVec = simd_const!([b']'; 16]);
const COLON_16: SimdVec = simd_const!([b':'; 16]);
const COMMA_16: SimdVec = simd_const!([b','; 16]);
const SPACE_16: SimdVec = simd_const!([b' '; 16]);
const TAB_16: SimdVec = simd_const!([b'\t'; 16]);
const LINE_FEED_16: SimdVec = simd_const!([b'\n'; 16]);
const CARRIAGE_RETURN_16: SimdVec = simd_const!([b'\r'; 16]);
const DOT_16: SimdVec = simd_const!([b'.'; 16]);

#[inline]
#[target_feature(enable = "sse2")]
fn load_block(block: &[u8; 64]) -> [SimdVec; 4] {
    let (b0, rest) = block.split_first_chunk::<16>().unwrap();
    let (b1, rest) = rest.split_first_chunk::<16>().unwrap();
    let (b2, b3) = rest.split_first_chunk::<16>().unwrap();
    [
        load_slice(b0),
        load_slice(b1),
        load_slice(b2),
        load_slice(b3.try_into().unwrap()),
    ]
}

/// Four 16-lane 0x00/0xFF masks to one bit-per-byte `u64`, lane 0 of the first vector at bit 0.
#[inline]
#[target_feature(enable = "sse2")]
fn masks_to_u64(masks: [SimdVec; 4]) -> u64 {
    let [m0, m1, m2, m3] = masks.map(|m| u64::from(simd_movemask_16(m).cast_unsigned()));
    m0 | (m1 << 16) | (m2 << 32) | (m3 << 48)
}

#[rustfmt::skip]
#[target_feature(enable = "sse2")]
fn bracket_mask(v: SimdVec) -> SimdVec {
    simd_or_16(
        simd_or_16(simd_eq_16(v, OPEN_BRACE_16), simd_eq_16(v, CLOSE_BRACE_16)),
        simd_or_16(simd_eq_16(v, OPEN_BRACKET_16), simd_eq_16(v, CLOSE_BRACKET_16)),
    )
}

#[target_feature(enable = "sse2")]
fn punctuation_mask(v: SimdVec) -> SimdVec {
    simd_or_16(simd_eq_16(v, COLON_16), simd_eq_16(v, COMMA_16))
}

/// a byte is a digit when subtracting '0' leaves a value of at most nine: `min(d, 9) == d`
#[target_feature(enable = "sse2")]
fn digit_mask(v: SimdVec) -> SimdVec {
    let d = simd_sub_16(v, ZERO_DIGIT_16);
    simd_eq_16(simd_min_16(d, NINE_VAL_16), d)
}

#[rustfmt::skip]
#[target_feature(enable = "sse2")]
fn whitespace_mask(v: SimdVec) -> SimdVec {
    simd_or_16(
        simd_or_16(simd_eq_16(v, SPACE_16), simd_eq_16(v, TAB_16)),
        simd_or_16(simd_eq_16(v, LINE_FEED_16), simd_eq_16(v, CARRIAGE_RETURN_16)),
    )
}

/// bytes below 0x20: unsigned `v <= 0x1f` is `min(v, 0x1f) == v`
#[target_feature(enable = "sse2")]
fn control_mask(v: SimdVec) -> SimdVec {
    simd_eq_16(simd_min_16(v, CONTROL_MAX_16), v)
}

/// Classify a block. With `outside_string`, a block without a quote holds no string at all, so
/// its quote, backslash and control masks come back as zero without being extracted: a backslash
/// or control byte outside a string is part of a number or literal token, which the token checks
/// reject.
#[inline]
#[target_feature(enable = "sse2")]
pub(crate) fn classify_block(block: &[u8; 64], outside_string: bool) -> BlockMasks {
    let v = load_block(block);
    let quotes = v.map(|x| simd_eq_16(x, QUOTE_16));
    let brackets = v.map(|x| bracket_mask(x));
    let structural = masks_to_u64([0, 1, 2, 3].map(|i| simd_or_16(brackets[i], punctuation_mask(v[i]))));
    let brackets = masks_to_u64(brackets);
    let comma = masks_to_u64(v.map(|x| simd_eq_16(x, COMMA_16)));
    let whitespace = masks_to_u64(v.map(|x| whitespace_mask(x)));
    let [q0, q1, q2, q3] = quotes;
    if outside_string && simd_movemask_16(simd_or_16(simd_or_16(q0, q1), simd_or_16(q2, q3))) == 0 {
        return BlockMasks {
            quote: 0,
            backslash: 0,
            structural,
            brackets,
            comma,
            whitespace,
            control: 0,
        };
    }
    BlockMasks {
        quote: masks_to_u64(quotes),
        backslash: masks_to_u64(v.map(|x| simd_eq_16(x, BACKSLASH_16))),
        structural,
        brackets,
        comma,
        whitespace,
        control: masks_to_u64(v.map(|x| control_mask(x))),
    }
}

#[inline]
#[target_feature(enable = "sse2")]
pub(crate) fn digit_masks(block: &[u8; 64]) -> DigitMasks {
    let v = load_block(block);
    DigitMasks {
        digit: masks_to_u64(v.map(|x| digit_mask(x))),
        dot: masks_to_u64(v.map(|x| simd_eq_16(x, DOT_16))),
    }
}

#[inline]
#[target_feature(enable = "sse2")]
pub(crate) fn block_has_string_special(block: &[u8; 64]) -> bool {
    let [v0, v1, v2, v3] = load_block(block).map(|x| {
        simd_or_16(
            simd_or_16(simd_eq_16(x, QUOTE_16), simd_eq_16(x, BACKSLASH_16)),
            control_mask(x),
        )
    });
    simd_movemask_16(simd_or_16(simd_or_16(v0, v1), simd_or_16(v2, v3))) != 0
}
