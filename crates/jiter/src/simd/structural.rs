//! Skipping arrays and objects with 64-byte structural bitmaps.
//!
//! [`skip_rest_of_containers`] finds the end of the arrays and objects open at a position, without
//! visiting each value in turn. `take_value_skip` walks a container value by value first, and
//! hands it to the scan once the walk has gone 64 bytes into it, so that small containers do not
//! pay for a block. Every 64-byte block is classified into bit-per-byte masks (quotes,
//! backslashes, brackets, commas and the other structural characters, whitespace, control
//! characters); escaped quotes are removed with the backslash-parity trick, the in-string mask
//! is a prefix xor of the real quotes, and the container ends where the bracket depth returns
//! to zero. Blocks that lie inside a string need only a check for a quote, backslash or
//! control character. The grammar is checked per block from what each token follows, numbers
//! and literals from digit and dot masks or, when those do not settle it, with the decoders
//! the per-value skip uses, and escapes with its escape check. The scan accepts nothing the
//! per-value skip rejects. It is stricter at the recursion limit: it counts every container,
//! where the per-value skip does not count an empty one, so a document with an empty container
//! one level past the limit is left to the per-value skip.
//!
//! The scan only says *whether* the rest is valid. On anything else, the recursion limit
//! included, it returns `None` and the walk goes on value by value from where it handed over,
//! reporting the error where and as it always has: error parity is exact by construction and
//! error handling stays off the hot path. Strings' UTF-8 is not checked, as it never was
//! on this path.

use crate::number_decoder::{AbstractNumberDecoder, NumberRange};
use crate::parse::{FALSE_REST, NULL_REST, TRUE_REST, consume_ident};
use crate::string_decoder::skip_escape;

/// Bit-per-byte masks of one 64-byte block: bit `i` describes byte `i`.
pub(crate) struct BlockMasks {
    /// `"`
    pub(crate) quote: u64,
    /// `\`
    pub(crate) backslash: u64,
    /// `{` `}` `[` `]` `:` `,`
    pub(crate) structural: u64,
    /// `{` `}` `[` `]`
    pub(crate) brackets: u64,
    /// `,`
    pub(crate) comma: u64,
    /// space, tab, line feed, carriage return
    pub(crate) whitespace: u64,
    /// bytes below 0x20
    pub(crate) control: u64,
}

/// The masks a number token is checked against, computed only for blocks holding one.
#[derive(Clone, Copy)]
pub(crate) struct DigitMasks {
    /// `0` to `9`
    pub(crate) digit: u64,
    /// `.`
    pub(crate) dot: u64,
}

/// The index just past the containers that are open at `pos`, which is just after a value in
/// the innermost of them, or `None` if the rest is not valid JSON, nests deeper than
/// `recursion_limit`, or is unterminated.
///
/// # Arguments
///
/// - `data`: the whole input
/// - `pos`: the index just past a value, inside `depth` open containers
/// - `depth`: how many containers are open, at least one
/// - `objects`: which of them are objects, the outermost at bit 0 of the first word
/// - `recursion_limit`: how many containers may be open at once
/// - `allow_inf_nan`: whether `NaN`, `Infinity` and `-Infinity` are values
pub(crate) fn skip_rest_of_containers(
    data: &[u8],
    pos: usize,
    depth: usize,
    objects: [u64; 4],
    recursion_limit: u8,
    allow_inf_nan: bool,
) -> Option<usize> {
    // mutants-equivalent: `with None` only speed, the walk goes on when the scan declines
    debug_assert!(depth >= 1, "no container is open");
    let level = depth - 1;
    let scanner = Scanner {
        last: Last::Value,
        in_object: u8::from(objects[level / 64] & (1 << (level % 64)) != 0),
        depth,
        objects,
        ..Scanner::new(data, pos, recursion_limit, allow_inf_nan)
    };
    // SAFETY: SSE2 / NEON are baseline features of the targets that compile this module.
    unsafe { scan(scanner, pos) }
}

/// Run `scanner` from the block at `pos`. Carries the architecture's baseline vector feature so
/// the block classifiers inline into the loop; the compiler will not inline them into a function
/// without it.
#[cfg_attr(target_arch = "x86_64", target_feature(enable = "sse2"))]
#[cfg_attr(target_arch = "aarch64", target_feature(enable = "neon"))]
fn scan(mut scanner: Scanner, mut pos: usize) -> Option<usize> {
    let data = scanner.data;
    let mut tail = [b' '; 64];
    loop {
        let (block, real) = block_at(data, pos, &mut tail);
        let inside_string = scanner.inside_string();
        let step = if inside_string && !super::block_has_string_special(block) {
            // string content only: nothing in it can end the string, and only a character
            // escaped by a backslash at the end of the previous block can need checking
            scanner.skip_string_block(pos)?;
            Step::Continue(pos + 64)
        } else {
            let m = super::classify_block(block, !inside_string);
            // A block that starts outside a string and holds no quote has no string bookkeeping
            // to do (the block before it did not end with a backslash: outside a string that is
            // a rejected token). On x86_64 such blocks take a copy of `step` with that
            // bookkeeping folded away; on aarch64 the second copy costs more than it saves.
            if cfg!(target_arch = "x86_64") && !inside_string && m.quote == 0 {
                scanner.step::<true>(block, &m, pos)?
            } else {
                scanner.step::<false>(block, &m, pos)?
            }
        };
        pos = match step {
            Step::Done(end) => return Some(end),
            Step::Continue(next) => next,
        };
        if real < 64 && pos >= data.len() {
            // the input ended inside the container
            return None;
        }
    }
}

/// The block at `pos`: a view into `data`, or, past its end, `tail` holding what is left and
/// padded with spaces, which no mask reacts to. Also returns how many of the bytes were real.
#[inline(always)]
fn block_at<'a>(data: &'a [u8], pos: usize, tail: &'a mut [u8; 64]) -> (&'a [u8; 64], usize) {
    if let Some(block) = data.get(pos..pos + 64) {
        (block.try_into().unwrap(), 64)
    } else {
        let rest = &data[pos.min(data.len())..];
        *tail = [b' '; 64];
        tail[..rest.len()].copy_from_slice(rest);
        (tail, rest.len())
    }
}

const EVEN_BITS: u64 = 0x5555_5555_5555_5555;

/// The positions escaped by an odd-length run of backslashes (the character after the run),
/// with `ends_odd` carrying a run that continues across the block edge: the carry-based
/// technique of simdjson's first stage (Langdale & Lemire, "Parsing Gigabytes of JSON per
/// Second", §3.1.1).
#[inline(always)]
fn find_escaped(backslash: u64, ends_odd: &mut u64) -> u64 {
    let start_edges = backslash & !(backslash << 1);
    let even_start_mask = EVEN_BITS ^ *ends_odd;
    let even_starts = start_edges & even_start_mask;
    let odd_starts = start_edges & !even_start_mask;
    let even_carries = backslash.wrapping_add(even_starts);
    let (mut odd_carries, overflow) = backslash.overflowing_add(odd_starts);
    odd_carries |= *ends_odd;
    *ends_odd = u64::from(overflow);
    let even_carry_ends = even_carries & !backslash;
    let odd_carry_ends = odd_carries & !backslash;
    (even_carry_ends & !EVEN_BITS) | (odd_carry_ends & EVEN_BITS)
}

/// Bit `i` of the result is the xor of bits `0..=i` of `x`.
#[inline(always)]
fn prefix_xor(mut x: u64) -> u64 {
    x ^= x << 1;
    x ^= x << 2;
    x ^= x << 4;
    x ^= x << 8;
    x ^= x << 16;
    x ^= x << 32;
    x
}

/// Bits `from..to` set, for `from` and `to` up to 64.
#[inline(always)]
fn bits_from_to(from: usize, to: usize) -> u64 {
    let below = |n: usize| if n >= 64 { u64::MAX } else { (1u64 << n) - 1 };
    below(to) & !below(from)
}

/// The length of the literal a token starting with this byte would be, or 0.
static LITERAL_LEN: [u8; 256] = {
    let mut table = [0u8; 256];
    table[b't' as usize] = 4;
    table[b'n' as usize] = 4;
    table[b'f' as usize] = 5;
    table
};

/// A byte the `scalar` mask includes: anything but whitespace, a structural character or a
/// quote, so one that continues a number or literal token rather than ending it.
fn is_scalar_byte(byte: u8) -> bool {
    !matches!(
        byte,
        b' ' | b'\t' | b'\n' | b'\r' | b'{' | b'}' | b'[' | b']' | b':' | b',' | b'"'
    )
}

enum Step {
    /// go on with the block starting at this index
    Continue(usize),
    /// the container ended: the index just past it
    Done(usize),
}

/// What the last token of the previous block was, for the first token of the next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    /// no token yet, or the previous block had none
    Nothing,
    OpenObject,
    OpenArray,
    Colon,
    CommaInObject,
    CommaInArray,
    Key,
    /// a scalar, a value string or a closing bracket
    Value,
}

/// What `walk_brackets` found in a block.
#[derive(Default)]
struct Brackets {
    /// bit `i` is set if byte `i` lies in an object (the parent's for an opener)
    in_object_bits: u64,
    open_object: u64,
    open_array: u64,
    close_object: u64,
    close_array: u64,
    /// the index just past the closer of the container being skipped, if it is in this block
    done: Option<usize>,
}

/// The tokens of a block, up to the container's end, by class.
struct Tokens {
    all: u64,
    open_object: u64,
    open_array: u64,
    close: u64,
    close_object: u64,
    colon: u64,
    comma_in_object: u64,
    comma_in_array: u64,
    /// opening quotes
    string: u64,
    /// the first byte of each number or literal
    scalar: u64,
    /// bit `i` is set if byte `i` lies in an object
    in_object: u64,
}

/// The state carried from one block to the next while skipping one container.
struct Scanner<'j> {
    data: &'j [u8],
    allow_inf_nan: bool,
    /// the recursion limit: how deep containers may nest
    limit: usize,
    // carried from one block to the next
    /// 1 if the previous block ended with an odd-length run of backslashes
    ends_odd_backslashes: u64,
    /// all ones if the previous block ended inside a string
    in_string: u64,
    /// escapes up to this index are checked; a `\u` surrogate pair is checked as one escape
    escapes_checked_to: usize,
    // the grammar
    last: Last,
    /// 1 inside an object, 0 inside an array
    in_object: u8,
    depth: usize,
    /// one bit per open container, from depth 1 at bit 0, set when it is an object
    objects: [u64; 4],
}

impl<'j> Scanner<'j> {
    fn new(data: &'j [u8], start: usize, recursion_limit: u8, allow_inf_nan: bool) -> Self {
        Self {
            data,
            allow_inf_nan,
            limit: usize::from(recursion_limit),
            ends_odd_backslashes: 0,
            in_string: 0,
            escapes_checked_to: start,
            last: Last::Nothing,
            in_object: 0,
            depth: 0,
            objects: [0; 4],
        }
    }

    fn inside_string(&self) -> bool {
        self.in_string == u64::MAX
    }

    /// Account for the block at `pos` holding string content only: no quote, backslash or
    /// control character. Its first byte may still be escaped by a backslash run ending the
    /// previous block, in which case it must be a legal escape.
    fn skip_string_block(&mut self, pos: usize) -> Option<()> {
        // mutants-equivalent: `> with >=` no checked escape ends on an escaped first byte
        if std::mem::take(&mut self.ends_odd_backslashes) != 0 && pos > self.escapes_checked_to {
            self.escapes_checked_to = skip_escape(self.data, pos).ok()?;
        }
        Some(())
    }

    /// Check the block at `pos`, whose masks are `m`, against the grammar. With `NO_STRINGS`
    /// the block starts outside a string and holds no quote, so its quote, backslash and control
    /// masks are zero and the string bookkeeping folds away.
    #[inline(always)]
    fn step<const NO_STRINGS: bool>(&mut self, block: &[u8; 64], m: &BlockMasks, pos: usize) -> Option<Step> {
        let escaped = if NO_STRINGS {
            debug_assert_eq!(self.ends_odd_backslashes, 0);
            debug_assert_eq!(self.in_string, 0);
            0
        } else if m.backslash == 0 {
            // only a run carried from the previous block can escape anything here, at bit 0
            std::mem::take(&mut self.ends_odd_backslashes)
        } else {
            find_escaped(m.backslash, &mut self.ends_odd_backslashes)
        };
        let quotes = if NO_STRINGS { 0 } else { m.quote & !escaped };
        // bit `i` is set if byte `i` is inside a string, its opening quote included and its
        // closing quote not
        let in_string = if NO_STRINGS {
            0
        } else {
            prefix_xor(quotes) ^ self.in_string
        };
        // all ones if bit 63 is set: the block ends inside a string
        self.in_string = 0u64.wrapping_sub(in_string >> 63);

        let outside = !in_string;
        // mutants-equivalent: `| with ^` the three masks are disjoint
        let scalar = outside & !(m.structural | m.whitespace | m.quote);
        // no block starts inside a number or literal: one that runs into the next block is
        // checked whole by the decoders, and the next block starts just past it
        let token_starts = scalar & !(scalar << 1);

        // 1. Brackets: depth, matching closers, the container's end, which bytes lie in an
        //    object, and which bracket is which.
        let Brackets {
            in_object_bits,
            open_object,
            open_array,
            close_object,
            close_array,
            done,
        } = self.walk_brackets(block, pos, m.brackets & outside)?;
        // the checks over the whole block stop where the container does
        let region = match done {
            Some(end) if end - pos < 64 => (1u64 << (end - pos)) - 1,
            _ => u64::MAX,
        };

        // 2. The grammar, from what each token follows.
        let colon = m.structural & !m.brackets & !m.comma & outside & region;
        let comma = m.comma & outside & region;
        let string = quotes & in_string & region;
        let scalar_start = token_starts & region;
        // mutants-equivalent: `| with ^` the three masks are disjoint
        let tokens = (m.structural & outside & region) | string | scalar_start;
        self.check_grammar(&Tokens {
            all: tokens,
            open_object,
            open_array,
            // mutants-equivalent: `| with ^` a closer is one or the other
            close: close_object | close_array,
            close_object,
            colon,
            comma_in_object: comma & in_object_bits,
            comma_in_array: comma & !in_object_bits,
            string,
            scalar: scalar_start,
            in_object: in_object_bits,
        })?;

        // 3. Numbers and literals.
        let mut pending = scalar_start;
        let mut next = pos + 64;
        if (scalar & region) >> 63 != 0 {
            // the last token runs into the next block
            let start = 63 - scalar_start.leading_zeros() as usize;
            pending &= !(1u64 << start);
            next = self.check_scalar(block[start], pos + start)?;
            // what is carried is as it is after any number or literal
            self.ends_odd_backslashes = 0;
        }
        let mut digits = None;
        while pending != 0 {
            let i = pending.trailing_zeros() as usize;
            pending &= pending - 1;
            self.check_token(block, pos, i, scalar, &mut digits)?;
        }

        // 4. Strings: no control characters, and every escaped character starting a legal escape.
        if !NO_STRINGS && m.control & in_string & region != 0 {
            return None;
        }
        let mut to_check = if NO_STRINGS { 0 } else { escaped & in_string & region };
        while to_check != 0 {
            let at = pos + to_check.trailing_zeros() as usize;
            to_check &= to_check - 1;
            if at > self.escapes_checked_to {
                self.escapes_checked_to = skip_escape(self.data, at).ok()?;
            }
        }
        Some(match done {
            Some(end) => Step::Done(end),
            None => Step::Continue(next),
        })
    }

    /// Walk the brackets of a block (`brackets`, already outside strings and within the cut),
    /// tracking depth and container kinds. A bracket belongs to the container in effect before
    /// it: the parent's for an opener, its own for a closer. `None` on a mismatched closer or
    /// past the recursion limit.
    #[inline(always)]
    fn walk_brackets(&mut self, block: &[u8; 64], pos: usize, mut brackets: u64) -> Option<Brackets> {
        let mut out = Brackets::default();
        let mut segment_from = 0usize;
        let mut in_object = self.in_object != 0;
        while brackets != 0 {
            let i = brackets.trailing_zeros() as usize;
            let bit = brackets & brackets.wrapping_neg();
            brackets &= brackets - 1;
            if in_object {
                out.in_object_bits |= bits_from_to(segment_from, i + 1);
            }
            segment_from = i + 1;
            let byte = block[i];
            if byte == b'{' || byte == b'[' {
                if self.depth >= self.limit {
                    return None;
                }
                in_object = byte == b'{';
                if in_object {
                    out.open_object |= bit;
                } else {
                    out.open_array |= bit;
                }
                let word = &mut self.objects[self.depth / 64];
                let level_bit = 1u64 << (self.depth % 64);
                *word = if in_object {
                    *word | level_bit
                } else {
                    *word & !level_bit
                };
                self.depth += 1;
            } else {
                if in_object != (byte == b'}') {
                    return None;
                }
                if in_object {
                    out.close_object |= bit;
                } else {
                    out.close_array |= bit;
                }
                self.depth -= 1;
                if self.depth == 0 {
                    out.done = Some(pos + i + 1);
                    break;
                }
                let level = self.depth - 1;
                in_object = self.objects[level / 64] & (1u64 << (level % 64)) != 0;
            }
        }
        if in_object && out.done.is_none() {
            out.in_object_bits |= bits_from_to(segment_from, 64);
        }
        self.in_object = u8::from(in_object);
        Some(out)
    }

    /// Check what every token of a block follows. `after(x)` is the set of tokens directly
    /// following a token in `x`: subtracting the positions just past `x` from the tokens
    /// borrows up to the next token and clears it. The last token of the previous block
    /// stands in at bit 0.
    #[inline(always)]
    fn check_grammar(&mut self, t: &Tokens) -> Option<()> {
        let after = |x: u64, was_last: bool| t.all & !t.all.wrapping_sub((x << 1) | u64::from(was_last));
        let last = self.last;
        let after_open_object = after(t.open_object, last == Last::OpenObject);
        let after_comma_in_object = after(t.comma_in_object, last == Last::CommaInObject);
        let key = t.string & (after_open_object | after_comma_in_object);
        let value = (t.string & !key) | t.scalar | t.close;
        let invalid =
            // after `{`: a key or `}`
            (after_open_object & !(t.string | t.close_object))
            // after `[`: a value or `]`
            | (after(t.open_array, last == Last::OpenArray) & (t.colon | t.comma_in_array | t.close_object))
            // after `:`: a value
            | (after(t.colon, last == Last::Colon) & (t.colon | t.comma_in_object | t.close))
            // after `,` in an object: a key
            | (after_comma_in_object & !t.string)
            // after `,` in an array: a value
            | (after(t.comma_in_array, last == Last::CommaInArray) & (t.colon | t.comma_in_array | t.close))
            // after a key: `:`
            | (after(key, last == Last::Key) & !t.colon)
            // after a value: `,` or the end of its container
            | (after(value, last == Last::Value) & !(t.comma_in_object | t.comma_in_array | t.close))
            // colons belong in objects
            | (t.colon & !t.in_object);
        if invalid != 0 {
            return None;
        }
        if t.all != 0 {
            let last_bit = 1u64 << t.all.ilog2();
            self.last = if last_bit & t.open_object != 0 {
                Last::OpenObject
            } else if last_bit & t.open_array != 0 {
                Last::OpenArray
            } else if last_bit & t.colon != 0 {
                Last::Colon
            } else if last_bit & t.comma_in_object != 0 {
                Last::CommaInObject
            } else if last_bit & t.comma_in_array != 0 {
                Last::CommaInArray
            } else if last_bit & key != 0 {
                Last::Key
            } else {
                Last::Value
            };
        }
        Some(())
    }

    /// The token starting at bit `i` of the block at `pos`. A literal is compared as a word; a
    /// number, `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`, is checked from the digit and
    /// dot masks; anything else goes to the decoders. The token ends inside the block.
    #[inline(always)]
    fn check_token(
        &mut self,
        block: &[u8; 64],
        pos: usize,
        i: usize,
        scalar: u64,
        digits: &mut Option<DigitMasks>,
    ) -> Option<()> {
        let at = pos + i;
        let first = block[i];
        let bit = 1u64 << i;
        // the run of scalar bytes from `i`: adding `bit` carries through it and stops just past it
        let token = scalar & (scalar ^ scalar.wrapping_add(bit));
        debug_assert_eq!(token >> 63, 0, "a token reaching the block's end is checked by `step`");
        let literal_len = usize::from(LITERAL_LEN[usize::from(first)]);
        if literal_len != 0 {
            // the whole token must be the literal: exactly its length, and its bytes; compared
            // as a mask because the x86_64 baseline has no popcnt and its expansion is costly
            if token != ((1u64 << literal_len) - 1) << i {
                return None;
            }
            let word = u32::from_le_bytes(block[i..i + 4].try_into().unwrap());
            let matches = match first {
                b't' => word == u32::from_le_bytes(*b"true"),
                b'n' => word == u32::from_le_bytes(*b"null"),
                _ => word == u32::from_le_bytes(*b"fals") && block[i + 4] == b'e',
            };
            return matches.then_some(());
        }
        let DigitMasks { digit, dot } = *digits.get_or_insert_with(|| super::digit_masks(block));
        let negative = first == b'-';
        let body = if negative { token & !bit } else { token };
        // the mantissa: digits and dots up to the first byte that is neither
        let other = body & !(digit | dot);
        let mantissa = if other == 0 {
            body
        } else {
            body & ((other & other.wrapping_neg()) - 1)
        };
        if mantissa == 0 {
            // `-` alone, or something that is not a number, such as `NaN`: the decoder decides
            return self.check_scalar(first, at).map(drop);
        }
        let dots = dot & mantissa;
        // at most one dot, with a digit on both sides: neither the first byte of the mantissa
        // (its predecessor is outside it) nor the last (its successor is)
        if dots & dots.wrapping_sub(1) != 0 || dots & !((mantissa << 1) & (mantissa >> 1)) != 0 {
            return None;
        }
        // a leading zero stands alone: no digit may follow it
        let first_digit = i + usize::from(negative);
        if block[first_digit] == b'0' && (digit >> (first_digit + 1)) & 1 != 0 {
            return None;
        }
        // an exponent: `e` or `E`, an optional sign, then digits to the end of the token
        let mut exponent = body & !mantissa;
        if exponent != 0 {
            let e = exponent & exponent.wrapping_neg();
            if !matches!(block[e.trailing_zeros() as usize], b'e' | b'E') {
                return self.check_scalar(first, at).map(drop);
            }
            exponent &= !e;
            let sign = exponent & exponent.wrapping_neg();
            if sign != 0 && matches!(block[sign.trailing_zeros() as usize], b'+' | b'-') {
                exponent &= !sign;
            }
            if exponent == 0 || exponent & !digit != 0 {
                return None;
            }
        }
        Some(())
    }

    /// A number or literal starts at `at`: check it with the decoders the per-value skip uses,
    /// and return the index just past it.
    fn check_scalar(&mut self, first: u8, at: usize) -> Option<usize> {
        let end = match first {
            b't' => consume_ident(self.data, at, TRUE_REST),
            b'f' => consume_ident(self.data, at, FALSE_REST),
            b'n' => consume_ident(self.data, at, NULL_REST),
            _ => NumberRange::decode(self.data, at, first, self.allow_inf_nan).map(|(_, end)| end),
        }
        .ok()?;
        // the token must end where the number or literal does
        if self.data.get(end).is_some_and(|&next| is_scalar_byte(next)) {
            return None;
        }
        Some(end)
    }
}

/// The documents `tests/skip_scan.rs` skips, shared so that the tests below can hold the scan to
/// the per-value walk on them.
#[cfg(test)]
#[path = "../../tests/skip_scan_cases/mod.rs"]
mod skip_scan_cases;

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::skip_scan_cases::{HANDOVER_AT, after_handover, apply, block_edge_cases, edge_cases, edit, json_text};
    use super::*;
    use crate::errors::{DEFAULT_RECURSION_LIMIT, JsonErrorType};
    use crate::parse::Parser;
    use crate::string_decoder::Tape;
    use crate::value::{take_value_skip, take_value_skip_per_value};

    /// The masks a block should produce, byte by byte: quote, backslash, structural, brackets,
    /// comma, whitespace, control, digit, dot.
    fn reference_masks(block: &[u8; 64]) -> [u64; 9] {
        let mut m = [0u64; 9];
        for (i, &b) in block.iter().enumerate() {
            let bit = 1u64 << i;
            match b {
                b'"' => m[0] |= bit,
                b'\\' => m[1] |= bit,
                b'{' | b'}' | b'[' | b']' => {
                    m[2] |= bit;
                    m[3] |= bit;
                }
                b',' => {
                    m[2] |= bit;
                    m[4] |= bit;
                }
                b':' => m[2] |= bit,
                b' ' | b'\t' | b'\n' | b'\r' => m[5] |= bit,
                b'0'..=b'9' => m[7] |= bit,
                b'.' => m[8] |= bit,
                _ => {}
            }
            if b < 0x20 {
                m[6] |= bit;
            }
        }
        m
    }

    fn interesting_byte() -> impl Strategy<Value = u8> {
        prop_oneof![
            6 => prop::sample::select(b"\"\\{}[]:, \t\n\r.-0129/e".to_vec()),
            2 => prop::sample::select(vec![0x00u8, 0x01, 0x1f, 0x20, 0x21, 0x7f, 0x80, 0xc3, 0xff]),
            6 => b'a'..=b'z',
            2 => b'0'..=b'9',
            1 => any::<u8>(),
        ]
    }

    /// Every byte value, in four blocks of 64.
    #[test]
    fn classify_block_matches_reference_on_every_byte() {
        for first in (0..=255u8).step_by(64) {
            let block: [u8; 64] = std::array::from_fn(|i| first + u8::try_from(i).unwrap());
            let m = crate::simd::classify_block(&block, false);
            let d = crate::simd::digit_masks(&block);
            assert_eq!(
                [
                    m.quote,
                    m.backslash,
                    m.structural,
                    m.brackets,
                    m.comma,
                    m.whitespace,
                    m.control,
                    d.digit,
                    d.dot
                ],
                reference_masks(&block),
                "block from {first:#x}"
            );
        }
    }

    /// Escaped positions and in-string bits, from the definition: a character is escaped when
    /// an odd number of backslashes immediately precedes it (a backslash extends the run
    /// instead), an unescaped quote toggles being in a string, and a string's opening quote
    /// counts as inside it.
    fn reference_string_state(data: &[u8]) -> (Vec<bool>, Vec<bool>) {
        let mut escaped = Vec::with_capacity(data.len());
        let mut inside = Vec::with_capacity(data.len());
        let mut run = 0usize;
        let mut in_string = false;
        for &b in data {
            let is_escaped = b != b'\\' && run % 2 == 1;
            escaped.push(is_escaped);
            if b == b'\\' {
                run += 1;
            } else {
                if b == b'"' && !is_escaped {
                    in_string = !in_string;
                }
                run = 0;
            }
            inside.push(in_string);
        }
        (escaped, inside)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]

        #[test]
        fn classify_block_matches_reference(bytes in prop::collection::vec(interesting_byte(), 64)) {
            let block: &[u8; 64] = bytes.as_slice().try_into().unwrap();
            let m = crate::simd::classify_block(block, false);
            let d = crate::simd::digit_masks(block);
            prop_assert_eq!(
                [m.quote, m.backslash, m.structural, m.brackets, m.comma, m.whitespace, m.control, d.digit, d.dot],
                reference_masks(block)
            );
            // outside a string, a block without a quote reports no quote, backslash or control
            let want = reference_masks(block);
            let o = crate::simd::classify_block(block, true);
            if want[0] == 0 {
                prop_assert_eq!([o.quote, o.backslash, o.control], [0, 0, 0]);
                prop_assert_eq!([o.structural, o.brackets, o.comma, o.whitespace], [want[2], want[3], want[4], want[5]]);
            } else {
                prop_assert_eq!([o.quote, o.backslash, o.structural, o.brackets, o.comma, o.whitespace, o.control], [want[0], want[1], want[2], want[3], want[4], want[5], want[6]]);
            }
            prop_assert_eq!(
                crate::simd::block_has_string_special(block),
                m.quote | m.backslash | m.control != 0
            );
        }

        /// The carried escape and string state must match the definition across block edges.
        #[test]
        fn string_state_matches_reference(data in prop::collection::vec(interesting_byte(), 0..300)) {
            let (want_escaped, want_inside) = reference_string_state(&data);
            let mut ends_odd = 0u64;
            let mut carried_in_string = 0u64;
            let mut tail = [b' '; 64];
            let mut pos = 0;
            while pos < data.len() {
                let (block, real) = block_at(&data, pos, &mut tail);
                let m = crate::simd::classify_block(block, false);
                let escaped = find_escaped(m.backslash, &mut ends_odd);
                let in_string = prefix_xor(m.quote & !escaped) ^ carried_in_string;
                carried_in_string = 0u64.wrapping_sub(in_string >> 63);
                for i in 0..real {
                    prop_assert_eq!(escaped & (1u64 << i) != 0, want_escaped[pos + i], "escaped bit at {}", pos + i);
                    prop_assert_eq!(in_string & (1u64 << i) != 0, want_inside[pos + i], "in-string bit at {}", pos + i);
                }
                pos += 64;
            }
        }
    }

    type SkipResult = Result<usize, (JsonErrorType, usize)>;

    /// `take_value_skip` on the value at the start of `data`, or with `scan` false the per-value
    /// walk alone: where the value ends, or the error.
    fn skip_outcome(data: &[u8], recursion_limit: u8, scan: bool) -> SkipResult {
        let mut parser = Parser::new(data);
        let mut tape = Tape::default();
        parser
            .peek()
            .and_then(|peek| {
                if scan {
                    take_value_skip(peek, &mut parser, &mut tape, recursion_limit, false)
                } else {
                    take_value_skip_per_value(peek, &mut parser, &mut tape, recursion_limit, false)
                }
            })
            .map(|()| parser.index)
            .map_err(|e| (e.error_type, e.index))
    }

    /// The scan, taking over from the walk as `take_value_skip` has it do, gives the walk's
    /// verdict on `data`: where it ends if it is valid, and a rejection if not. Through the public
    /// API a scan that rejected too much would only be slower, since the walk then takes over.
    fn assert_scan_agrees(data: &[u8]) -> Result<(), TestCaseError> {
        for placed in after_handover(data) {
            for allow_inf_nan in [false, true] {
                let mut parser = Parser::new(&placed);
                let mut tape = Tape::default();
                let walked = parser
                    .peek()
                    .and_then(|peek| {
                        take_value_skip_per_value(peek, &mut parser, &mut tape, DEFAULT_RECURSION_LIMIT, allow_inf_nan)
                    })
                    .map(|()| parser.index);
                let scanned =
                    skip_rest_of_containers(&placed, HANDOVER_AT, 1, [0; 4], DEFAULT_RECURSION_LIMIT, allow_inf_nan);
                prop_assert_eq!(
                    scanned,
                    walked.as_ref().ok().copied(),
                    "allow_inf_nan={} on {:?}: walk {:?}",
                    allow_inf_nan,
                    String::from_utf8_lossy(&placed),
                    walked
                );
            }
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1000))]

        #[test]
        fn scan_agrees_with_walk_on_valid_documents(json in json_text()) {
            assert_scan_agrees(json.as_bytes())?;
        }

        #[test]
        fn scan_agrees_with_walk_on_edited_documents(json in json_text(), edits in prop::collection::vec(edit(), 1..3)) {
            let mut data = json.into_bytes();
            for edit in &edits {
                apply(&mut data, edit);
            }
            assert_scan_agrees(&data)?;
        }
    }

    #[test]
    fn scan_agrees_with_walk_on_edge_cases() {
        for case in edge_cases().iter().chain(&block_edge_cases()) {
            assert_scan_agrees(case.as_bytes()).unwrap();
        }
    }

    /// The scan honours a recursion limit below the default, as serde's ignored-any passes it
    /// one, from wherever it takes over: `tests/skip_scan.rs` can only reach the default.
    #[test]
    fn honours_the_recursion_limit_given() {
        let ones = "1,".repeat(40);
        for limit in [1u8, 2, 3, 10] {
            for n in 0..=12 {
                let (open, close) = ("[".repeat(n), "]".repeat(n));
                let objects = ("{\"a\":".repeat(n), "}".repeat(n));
                for data in [
                    // nested in the part the walk reads, and in the part the scan reads
                    format!("{open}[{ones}1]{close}"),
                    format!("[{ones}{open}1{close}]"),
                    format!("[{ones}{open}{close}]"),
                    format!("[{ones}{}1{}]", objects.0, objects.1),
                    format!("{{\"k\":[{ones}{}1{}]}}", objects.0, objects.1),
                ] {
                    assert_eq!(
                        skip_outcome(data.as_bytes(), limit, true),
                        skip_outcome(data.as_bytes(), limit, false),
                        "limit {limit} on {data:?}"
                    );
                }
            }
        }
    }
}
