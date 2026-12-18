use std::mem::transmute;
#[rustfmt::skip]
use std::arch::aarch64::{
    uint8x16_t,
    uint16x8_t,
    uint32x4_t,
    uint64x2_t,
    uint8x8_t,
    uint16x4_t,
    uint32x2_t,
    uint64x1_t,
    // 16 byte methods
    vld1q_u8 as simd_load_16,
    vandq_u8 as simd_and_16,
    vpaddq_u8 as simd_pairwise_add_16,
    vmaxvq_u8 as simd_max_lane_16,
    vreinterpretq_u64_u8 as simd_cast_u64_2,
    vgetq_lane_u64 as simd_get_lane_u64_2,
    vqtbl1q_u8 as simd_table_lookup_16,
    vshrq_n_u8 as simd_shift_right_16,
    vtstq_u8 as simd_test_bits_16,
    vdupq_n_u8 as simd_splat_16,
    vcgtq_u8 as simd_gt_16,
    vcltq_u8 as simd_lt_16,
    vorrq_u8 as simd_or_16,
    vceqq_u8 as simd_eq_16,
    // mask narrowing: 16x8-bit mask -> u64 of 16 nibbles
    vreinterpretq_u16_u8 as simd_cast_u16_8,
    vshrn_n_u16 as simd_shift_narrow_u16_8,
    vreinterpret_u64_u8 as simd_cast_u64_1,
    vget_lane_u64 as simd_get_lane_u64,
    vextq_u8 as combine_vecs_16,
    vsubq_u8 as simd_sub_16,
    vmulq_u8 as simd_mul_16,
    vpaddlq_u8 as simd_add_16,
    vmulq_u16 as simd_mul_u16_8,
    vpaddlq_u16 as simd_add_u16_8,
    vmulq_u32 as simd_mul_u32_4,
    vpaddlq_u32 as simd_add_u32_4,
    // 8 byte methods
    vget_low_u8 as simd_get_low,
    vext_u8 as combine_vecs_8,
    vsub_u8 as simd_sub_8,
    vmul_u8 as simd_mul_8,
    vpaddl_u8 as simd_add_8,
    vmul_u16 as simd_mul_u16_4,
    vpaddl_u16 as simd_add_u16_4,
    vmul_u32 as simd_mul_u32_2,
    vpaddl_u32 as simd_add_u32_2,
};
use crate::errors::{JsonError, json_err};

use crate::number_decoder::IntChunk;
use crate::string_decoder::StringChunk;

use super::structural::{BlockMasks, DigitMasks};

use super::fallback_int::decode_int_chunk;
use super::fallback_string::{CHAR_TYPE, CharType, JSON_ASCII};

type SimdVecu8_16 = uint8x16_t;
type SimdVecu16_8 = uint16x8_t;
type SimdVecu32_4 = uint32x4_t;
type SimdVecu64_2 = uint64x2_t;

type SimdVecu8_8 = uint8x8_t;
type SimdVecu16_4 = uint16x4_t;
type SimdVecu32_2 = uint32x2_t;
type SimdVecu64_1 = uint64x1_t;
const SIMD_STEP: usize = 16;

macro_rules! simd_const {
    ($array:expr) => {
        // SAFETY: callers transmute arrays to SIMD vectors of the same size and element type.
        unsafe { transmute($array) }
    };
}

const ZERO_DIGIT_U8_8: SimdVecu8_8 = simd_const!([b'0'; 8]);
const ZERO_VAL_U8_8: SimdVecu8_8 = simd_const!([0u8; 8]);
const ALT_MUL_U8_8: SimdVecu8_8 = simd_const!([10u8, 1u8, 10u8, 1u8, 10u8, 1u8, 10u8, 1u8]);
const ALT_MUL_U16_4: SimdVecu16_4 = simd_const!([100u16, 1u16, 100u16, 1u16]);
const ALT_MUL_U32_2: SimdVecu32_2 = simd_const!([10000u32, 1u32]);
const ZERO_DIGIT_16: SimdVecu8_16 = simd_const!([b'0'; 16]);
const NINE_DIGIT_16: SimdVecu8_16 = simd_const!([b'9'; 16]);

const ZERO_VAL_U8_16: SimdVecu8_16 = simd_const!([0u8; 16]);
const ALT_MUL_U8_16: SimdVecu8_16 = simd_const!([
    10u8, 1u8, 10u8, 1u8, 10u8, 1u8, 10u8, 1u8, 10u8, 1u8, 10u8, 1u8, 10u8, 1u8, 10u8, 1u8
]);
const ALT_MUL_U16_8: SimdVecu16_8 = simd_const!([100u16, 1u16, 100u16, 1u16, 100u16, 1u16, 100u16, 1u16]);
const ALT_MUL_U32_4: SimdVecu32_4 = simd_const!([10000u32, 1u32, 10000u32, 1u32]);

#[cfg(target_endian = "little")]
#[inline]
#[target_feature(enable = "neon")]
pub(super) fn classify_digit_chunk(data: &[u8; 16]) -> ([u64; 2], u32) {
    let digits = simd_sub_16(load_slice(data), ZERO_DIGIT_16);
    let mask = simd_gt_16(digits, simd_sub_16(NINE_DIGIT_16, ZERO_DIGIT_16));
    // mutants-timeout: `/ with *` the parser never finishes
    let count = mask_to_u64(mask).trailing_zeros() / 4;
    // SAFETY: the SIMD vector and integer array are both 16 bytes. The caller selects this
    // implementation only on little-endian targets.
    let digits: [u64; 2] = unsafe { transmute(digits) };
    (digits, count)
}

#[target_feature(enable = "neon")]
pub(crate) fn find_digit_run_end(data: &[u8], mut index: usize, limit: usize) -> Option<usize> {
    // mutants-equivalent: `<= with >`, `+ with *` the scalar loop gives the same answer
    while index + SIMD_STEP <= limit
        && let Some(byte_chunk) = data.get(index..index + SIMD_STEP)
    {
        let byte_chunk: &[u8; SIMD_STEP] = byte_chunk.try_into().unwrap();
        let digit_mask = get_digit_mask(load_slice(byte_chunk));
        // mutants-timeout: `delete !` the parser never finishes
        if !is_zero(digit_mask) {
            // mutants-timeout: `+ with *` the parser never finishes
            return Some(index + find_end(digit_mask) as usize);
        }
        // mutants-timeout: `+= with *=` the parser never finishes
        index += SIMD_STEP;
    }
    super::fallback_int::find_digit_run_end(data, index, limit)
}

#[target_feature(enable = "neon")]
pub(crate) fn decode_int_chunk_big(data: &[u8], index: usize) -> (IntChunk, usize) {
    if let Some(byte_chunk) = data.get(index..index + SIMD_STEP) {
        let byte_chunk: &[u8; SIMD_STEP] = byte_chunk.try_into().unwrap();
        let byte_vec = load_slice(byte_chunk);

        let digit_mask = get_digit_mask(byte_vec);
        if is_zero(digit_mask) {
            // all lanes are digits, parse the full vector
            let value = full_calc(byte_vec, 16);
            // mutants-timeout: `+ with -` the parser never finishes
            (IntChunk::Ongoing(value), index + SIMD_STEP)
        } else {
            // some lanes are not digits, transmute to a pair of u64 and find the first non-digit
            let last_digit = find_end(digit_mask);
            let index = index + last_digit as usize;
            if next_is_float(data, index) {
                (IntChunk::Float, index)
            } else if last_digit <= 8 {
                // none-digit in the first 8 bytes
                let value = first_half_calc(byte_vec, last_digit);
                (IntChunk::Done(value), index)
            } else {
                // none-digit in the last 8 bytes
                // SAFETY: `last_digit` is in 9..=15 and all preceding lanes are digits.
                let value = full_calc(byte_vec, last_digit);
                (IntChunk::Done(value), index)
            }
        }
    } else {
        // we got near the end of the string, fall back to the slow path
        decode_int_chunk(data, index, 0)
    }
}

#[rustfmt::skip]
#[target_feature(enable = "neon")]
fn get_digit_mask(byte_vec: SimdVecu8_16) -> SimdVecu8_16 {
    simd_or_16(
        simd_lt_16(byte_vec, ZERO_DIGIT_16),
        simd_gt_16(byte_vec, NINE_DIGIT_16),
    )
}

#[target_feature(enable = "neon")]
fn first_half_calc(byte_vec: SimdVecu8_16, last_digit: u32) -> u64 {
    let small_byte_vec = simd_get_low(byte_vec);
    // subtract ascii '0' from every byte to get the digit values
    let digits: SimdVecu8_8 = simd_sub_8(small_byte_vec, ZERO_DIGIT_U8_8);
    let digits = match last_digit {
        0 => return 0,
        1 => {
            // SAFETY: transmute the 8x8-bit lanes into an array;
            let t: [u8; 8] = unsafe { transmute(digits) };
            return t[0] as u64;
        }
        2 => combine_vecs_8::<2>(ZERO_VAL_U8_8, digits),
        3 => combine_vecs_8::<3>(ZERO_VAL_U8_8, digits),
        4 => combine_vecs_8::<4>(ZERO_VAL_U8_8, digits),
        5 => combine_vecs_8::<5>(ZERO_VAL_U8_8, digits),
        6 => combine_vecs_8::<6>(ZERO_VAL_U8_8, digits),
        7 => combine_vecs_8::<7>(ZERO_VAL_U8_8, digits),
        8 => digits,
        _ => unreachable!("last_digit should be less than 8"),
    };
    // multiple every other digit by 10
    let x: SimdVecu8_8 = simd_mul_8(digits, ALT_MUL_U8_8);
    // add the value together and combine the 8x8-bit lanes into 4x16-bit lanes
    let x: SimdVecu16_4 = simd_add_8(x);
    // multiple every other digit by 100
    let x: SimdVecu16_4 = simd_mul_u16_4(x, ALT_MUL_U16_4);
    // add the value together and combine the 4x16-bit lanes into 2x32-bit lanes
    let x: SimdVecu32_2 = simd_add_u16_4(x);
    // multiple the first value 10000
    let x: SimdVecu32_2 = simd_mul_u32_2(x, ALT_MUL_U32_2);
    // add the value together and combine the 2x32-bit lanes into 1x64-bit lane
    let x: SimdVecu64_1 = simd_add_u32_2(x);
    // SAFETY: transmute the 64-bit lane into a u64
    unsafe { transmute(x) }
}

/// # Safety
///
/// `last_digit` must be in `9..=16`, and all preceding lanes must contain ASCII digits.
#[target_feature(enable = "neon")]
fn full_calc(byte_vec: SimdVecu8_16, last_digit: u32) -> u64 {
    // subtract ascii '0' from every byte to get the digit values
    let digits: SimdVecu8_16 = simd_sub_16(byte_vec, ZERO_DIGIT_16);
    let digits = match last_digit {
        9 => combine_vecs_16::<9>(ZERO_VAL_U8_16, digits),
        10 => combine_vecs_16::<10>(ZERO_VAL_U8_16, digits),
        11 => combine_vecs_16::<11>(ZERO_VAL_U8_16, digits),
        12 => combine_vecs_16::<12>(ZERO_VAL_U8_16, digits),
        13 => combine_vecs_16::<13>(ZERO_VAL_U8_16, digits),
        14 => combine_vecs_16::<14>(ZERO_VAL_U8_16, digits),
        15 => combine_vecs_16::<15>(ZERO_VAL_U8_16, digits),
        16 => digits,
        _ => unreachable!("last_digit should be between 9 and 16"),
    };
    // multiple every other digit by 10
    let x: SimdVecu8_16 = simd_mul_16(digits, ALT_MUL_U8_16);
    // add the value together and combine the 16x8-bit lanes into 8x16-bit lanes
    let x: SimdVecu16_8 = simd_add_16(x);
    // multiple every other digit by 100
    let x: SimdVecu16_8 = simd_mul_u16_8(x, ALT_MUL_U16_8);
    // add the value together and combine the 8x16-bit lanes into 4x32-bit lanes
    let x: SimdVecu32_4 = simd_add_u16_8(x);
    // multiple every other digit by 10000
    let x: SimdVecu32_4 = simd_mul_u32_4(x, ALT_MUL_U32_4);
    // add the value together and combine the 4x32-bit lanes into 2x64-bit lane
    let x: SimdVecu64_2 = simd_add_u32_4(x);

    // SAFETY: transmute the 2x64-bit lane into an array;
    let t: [u64; 2] = unsafe { transmute(x) };
    // since the data started out as digits, it's safe to assume the result fits in a u64
    t[0].wrapping_mul(100_000_000).wrapping_add(t[1])
}

fn next_is_float(data: &[u8], index: usize) -> bool {
    // SAFETY: callers derive `index` from the first non-digit lane in a loaded 16-byte chunk.
    let next = unsafe { data.get_unchecked(index) };
    matches!(next, b'.' | b'e' | b'E')
}

const QUOTE_16: SimdVecu8_16 = simd_const!([b'"'; 16]);
const BACKSLASH_16: SimdVecu8_16 = simd_const!([b'\\'; 16]);
// values below 32 are control characters
const CONTROL_16: SimdVecu8_16 = simd_const!([32u8; 16]);
const ASCII_MAX_16: SimdVecu8_16 = simd_const!([127u8; 16]);

#[inline(always)]
pub(crate) fn decode_string_chunk(
    data: &[u8],
    mut index: usize,
    mut ascii_only: bool,
    allow_partial: bool,
) -> Result<(StringChunk, bool, usize), JsonError> {
    #[cfg(target_arch = "aarch64")]
    while let Some(byte_chunk) = data.get(index..index + SIMD_STEP) {
        let byte_chunk: &[u8; SIMD_STEP] = byte_chunk.try_into().unwrap();
        let byte_vec = load_slice(byte_chunk);

        // SAFETY: all supported aarch64 targets support neon intrinsics.
        if unsafe { mask_to_u64(string_ascii_mask(byte_vec)) } != 0 {
            // this chunk contains a special character, classify the first one with a scalar scan.
            // this looks like it defeats the point of SIMD, but the byte-by-byte scan branches
            // are predictable and crucially keep the returned index off the (slow) vector->general
            // register transfer path, unlike computing the position from the mask
            for (pos, next) in byte_chunk.iter().enumerate() {
                if !JSON_ASCII[*next as usize] {
                    match &CHAR_TYPE[*next as usize] {
                        CharType::Quote => return Ok((StringChunk::StringEnd, ascii_only, index + pos)),
                        CharType::Backslash => return Ok((StringChunk::Backslash, ascii_only, index + pos)),
                        CharType::ControlChar => return json_err!(ControlCharacterWhileParsingString, index + pos),
                        CharType::Other => {
                            // non-ascii character: use the mask to jump over the rest of the
                            // chunk instead of scanning it byte-by-byte
                            ascii_only = false;
                            // SAFETY: all supported aarch64 targets support neon intrinsics.
                            let stop_mask = unsafe { mask_to_u64(string_stop_mask(byte_vec)) };
                            if stop_mask != 0 {
                                let stop_pos = (stop_mask.trailing_zeros() / 4) as usize;
                                index += stop_pos;
                                return match byte_chunk[stop_pos] {
                                    b'"' => Ok((StringChunk::StringEnd, false, index)),
                                    b'\\' => Ok((StringChunk::Backslash, false, index)),
                                    _ => json_err!(ControlCharacterWhileParsingString, index),
                                };
                            }
                            // no stop character in this chunk, continue to the next chunk
                            break;
                        }
                    }
                }
            }
        }
        index += SIMD_STEP;
    }
    // we got near the end of the string, fall back to the slow path
    super::fallback_string::decode_string_chunk(data, index, ascii_only, allow_partial)
}

#[rustfmt::skip]
#[target_feature(enable = "neon")]
/// returns a mask where any non-zero byte means we don't have a simple ascii character, either
/// quote, backslash, control character, or non-ascii (above 127)
fn string_ascii_mask(byte_vec: SimdVecu8_16) -> SimdVecu8_16 {
    simd_or_16(
        simd_eq_16(byte_vec, QUOTE_16),
        simd_or_16(
            simd_eq_16(byte_vec, BACKSLASH_16),
            simd_or_16(
                simd_gt_16(byte_vec, ASCII_MAX_16),
                simd_lt_16(byte_vec, CONTROL_16),
            )
        )
    )
}

#[rustfmt::skip]
#[target_feature(enable = "neon")]
/// returns a mask where any non-zero byte is a character that stops the string scan: either
/// a quote, backslash, or control character
fn string_stop_mask(byte_vec: SimdVecu8_16) -> SimdVecu8_16 {
    simd_or_16(
        simd_eq_16(byte_vec, QUOTE_16),
        simd_or_16(
            simd_eq_16(byte_vec, BACKSLASH_16),
            simd_lt_16(byte_vec, CONTROL_16),
        )
    )
}

fn find_end(digit_mask: SimdVecu8_16) -> u32 {
    // SAFETY: the SIMD vector and integer array are both 16 bytes.
    let t: [u64; 2] = unsafe { transmute(digit_mask) };
    if t[0] != 0 {
        // non-digit in the first 8 bytes
        t[0].trailing_zeros() / 8
    } else {
        // mutants-timeout: `/ with *` the parser never finishes
        t[1].trailing_zeros() / 8 + 8
    }
}

/// return true if all bytes are zero
fn is_zero(vec: SimdVecu8_16) -> bool {
    // SAFETY: the SIMD vector and integer array are both 16 bytes.
    let t: [u64; 2] = unsafe { transmute(vec) };
    t[0] == 0 && t[1] == 0
}

/// narrow a 16x8-bit comparison mask (each lane 0x00 or 0xFF) to a u64 where each byte becomes
/// a 0x0 or 0xF nibble - this only needs a single vector->general register transfer, unlike
/// transmuting to `[u64; 2]`
#[target_feature(enable = "neon")]
fn mask_to_u64(mask: SimdVecu8_16) -> u64 {
    // mutants-timeout: `with 0` the parser never finishes
    let nibble_mask = simd_shift_narrow_u16_8::<4>(simd_cast_u16_8(mask));
    simd_get_lane_u64::<0>(simd_cast_u64_1(nibble_mask))
}

fn load_slice(bytes: &[u8; SIMD_STEP]) -> SimdVecu8_16 {
    // SAFETY: the array reference is valid for reading 16 contiguous bytes.
    unsafe { simd_load_16(bytes.as_ptr()) }
}

/// Bits of a byte's class, from `class_of`.
const CLASS_COMMA: u8 = 1;
const CLASS_COLON: u8 = 2;
const CLASS_BRACKET: u8 = 4;
const CLASS_SPACE: u8 = 8;
/// tab, line feed and carriage return
const CLASS_CONTROL_WHITESPACE: u8 = 16;
/// The classes a byte's low nibble allows: a byte is in a class when both of its nibbles allow it.
#[rustfmt::skip]
const LOW_NIBBLE_CLASSES: SimdVecu8_16 = simd_const!([
    CLASS_SPACE, 0, 0, 0, 0, 0, 0, 0,
    0, CLASS_CONTROL_WHITESPACE, CLASS_CONTROL_WHITESPACE | CLASS_COLON, CLASS_BRACKET,
    CLASS_COMMA, CLASS_CONTROL_WHITESPACE | CLASS_BRACKET, 0, 0,
]);
/// The classes a byte's high nibble allows.
#[rustfmt::skip]
const HIGH_NIBBLE_CLASSES: SimdVecu8_16 = simd_const!([
    CLASS_CONTROL_WHITESPACE, 0, CLASS_SPACE | CLASS_COMMA, CLASS_COLON,
    0, CLASS_BRACKET, 0, CLASS_BRACKET,
    0, 0, 0, 0, 0, 0, 0, 0,
]);
const LOW_NIBBLE_16: SimdVecu8_16 = simd_const!([0x0fu8; 16]);
const DOT_16: SimdVecu8_16 = simd_const!([b'.'; 16]);
const TEN_16: SimdVecu8_16 = simd_const!([10u8; 16]);
/// one bit per lane, repeated for each half, for `masks_to_u64`
const LANE_BITS_16: SimdVecu8_16 = simd_const!([1u8, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128]);

/// `LANE_BITS_16` hidden from the optimiser, once per block: knowing the lane bits are
/// disjoint, it would replace the pairwise adds of `masks_to_u64` with pairwise ors, which have
/// no instruction and cost three shuffles each.
#[inline(always)]
fn lane_bits() -> SimdVecu8_16 {
    std::hint::black_box(LANE_BITS_16)
}

#[inline(always)]
fn load_block(block: &[u8; 64]) -> [SimdVecu8_16; 4] {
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

/// Four 16-lane 0x00/0xFF masks to one bit-per-byte `u64`, lane 0 of the first vector at bit 0
/// (simdjson's arm64 `to_bitmask`: keep one bit per lane, then add lanes pairwise three times).
#[target_feature(enable = "neon")]
fn masks_to_u64(masks: [SimdVecu8_16; 4], lane_bits: SimdVecu8_16) -> u64 {
    let [m0, m1, m2, m3] = masks;
    let sum0 = simd_pairwise_add_16(simd_and_16(m0, lane_bits), simd_and_16(m1, lane_bits));
    let sum1 = simd_pairwise_add_16(simd_and_16(m2, lane_bits), simd_and_16(m3, lane_bits));
    let sum = simd_pairwise_add_16(sum0, sum1);
    let sum = simd_pairwise_add_16(sum, sum);
    simd_get_lane_u64_2::<0>(simd_cast_u64_2(sum))
}

/// The class bits of each byte: `,` `:` `[` `]` `{` `}` and the four whitespace bytes, with a
/// table lookup on each nibble (simdjson's arm64 `classify`).
#[target_feature(enable = "neon")]
fn class_of(v: SimdVecu8_16) -> SimdVecu8_16 {
    simd_and_16(
        simd_table_lookup_16(LOW_NIBBLE_CLASSES, simd_and_16(v, LOW_NIBBLE_16)),
        simd_table_lookup_16(HIGH_NIBBLE_CLASSES, simd_shift_right_16::<4>(v)),
    )
}

/// Classify a block. With `outside_string`, a block without a quote holds no string at all, so
/// its quote, backslash and control masks come back as zero without being extracted: a backslash
/// or control byte outside a string is part of a number or literal token, which the token checks
/// reject.
#[inline]
#[target_feature(enable = "neon")]
pub(crate) fn classify_block(block: &[u8; 64], outside_string: bool) -> BlockMasks {
    let v = load_block(block);
    let lane_bits = lane_bits();
    let quotes = v.map(|x| simd_eq_16(x, QUOTE_16));
    let classes = v.map(|x| class_of(x));
    let in_class = |bits: u8| {
        let bits = simd_splat_16(bits);
        masks_to_u64(classes.map(|c| simd_test_bits_16(c, bits)), lane_bits)
    };
    let structural = in_class(CLASS_COMMA | CLASS_COLON | CLASS_BRACKET);
    let brackets = in_class(CLASS_BRACKET);
    let comma = in_class(CLASS_COMMA);
    let whitespace = in_class(CLASS_SPACE | CLASS_CONTROL_WHITESPACE);
    let [q0, q1, q2, q3] = quotes;
    if outside_string && simd_max_lane_16(simd_or_16(simd_or_16(q0, q1), simd_or_16(q2, q3))) == 0 {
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
        quote: masks_to_u64(quotes, lane_bits),
        backslash: masks_to_u64(v.map(|x| simd_eq_16(x, BACKSLASH_16)), lane_bits),
        structural,
        brackets,
        comma,
        whitespace,
        control: masks_to_u64(v.map(|x| simd_lt_16(x, CONTROL_16)), lane_bits),
    }
}

#[inline]
#[target_feature(enable = "neon")]
pub(crate) fn digit_masks(block: &[u8; 64]) -> DigitMasks {
    let v = load_block(block);
    let lane_bits = lane_bits();
    DigitMasks {
        // a byte is a digit when subtracting '0' leaves a value below ten
        digit: masks_to_u64(v.map(|x| simd_lt_16(simd_sub_16(x, ZERO_DIGIT_16), TEN_16)), lane_bits),
        dot: masks_to_u64(v.map(|x| simd_eq_16(x, DOT_16)), lane_bits),
    }
}

#[inline]
#[target_feature(enable = "neon")]
pub(crate) fn block_has_string_special(block: &[u8; 64]) -> bool {
    let [v0, v1, v2, v3] = load_block(block).map(|x| {
        simd_or_16(
            simd_or_16(simd_eq_16(x, QUOTE_16), simd_eq_16(x, BACKSLASH_16)),
            simd_lt_16(x, CONTROL_16),
        )
    });
    simd_max_lane_16(simd_or_16(simd_or_16(v0, v1), simd_or_16(v2, v3))) != 0
}
