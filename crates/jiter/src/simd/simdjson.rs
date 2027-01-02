//! simdjson's UTF-8 check, compiled by `build.rs` from `simdjson.cpp` and the submodule in `vendor/simdjson`.
//!
//! Its parser is not used, though it reads records and arrays of numbers faster than `PythonParse`. It finds the structure
//! of a whole document before it reads a value, at a fixed cost for each byte, so documents made of long strings, such as
//! messages and base64, take longer. Its tape also raises the peak memory.

/// The shortest string given to simdjson: below about this length `std` is faster.
const MIN_LEN: usize = 16;

unsafe extern "C" {
    fn jiter_simdjson_validate_utf8(data: *const u8, len: usize) -> bool;
}

/// Whether simdjson finds that `bytes` are UTF-8.
///
/// `false` can also mean that they are too few, or that the processor lacks the instructions.
pub(crate) fn is_utf8(bytes: &[u8]) -> bool {
    // SAFETY: the function reads only `bytes`, and the processor has the instructions it was compiled for.
    bytes.len() >= MIN_LEN && is_supported() && unsafe { jiter_simdjson_validate_utf8(bytes.as_ptr(), bytes.len()) }
}

/// Whether the processor has the instructions of the kernel that `simdjson.cpp` names.
///
/// Never inlined: on x86-64 these checks would make `to_str` too big to be inlined itself, and then every string costs a
/// call, ASCII or not.
#[inline(never)]
fn is_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::is_x86_feature_detected as has;
        // what simdjson compiles its `haswell` kernel for: `lzcnt` and `popcnt` too, which it does not check itself
        has!("avx2") && has!("bmi1") && has!("bmi2") && has!("lzcnt") && has!("pclmulqdq") && has!("popcnt")
    }
    #[cfg(target_arch = "aarch64")]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::is_utf8;

    /// Every length from the shortest that simdjson is given to several of its 64-byte blocks, then the same text with
    /// each byte made wrong in turn. simdjson reads plain ASCII on a path of its own, which on aarch64 takes two blocks at
    /// a time in a text longer than 256 bytes: hence the second text. Then every pair of bytes, followed by none, one and
    /// two continuations, which holds every kind of wrong sequence.
    #[test]
    fn same_answer_as_std() {
        const MAX_LEN: usize = 320;
        #[cfg(target_arch = "x86_64")]
        if !std::arch::is_x86_feature_detected!("avx2") {
            return; // simdjson is not used. With `is_supported` here, a wrong "no" from it would pass
        }
        let check = |bytes: &[u8]| {
            let expected = std::str::from_utf8(bytes).is_ok();
            assert_eq!(is_utf8(bytes), expected, "{}", bytes.escape_ascii());
        };
        for text in ["plain ASCII, then é, € and 😀, ", "nothing but plain ASCII, "] {
            let mut text = text.repeat(MAX_LEN / text.len() + 1).into_bytes();
            for len in 16..=MAX_LEN {
                let bytes = &mut text[..len];
                check(bytes);
                for i in 0..len {
                    let byte = bytes[i];
                    // a continuation, the first byte of two, three and four, and two that UTF-8 never uses
                    for wrong in [0x80, 0xC3, 0xE2, 0xF0, 0xC0, 0xFF] {
                        bytes[i] = wrong;
                        check(bytes);
                    }
                    bytes[i] = byte;
                }
            }
        }
        let mut bytes = [b' '; 16];
        for pair in 0..=u16::MAX {
            bytes[12..14].copy_from_slice(&pair.to_be_bytes());
            for end in [*b"  ", *b"\xBF ", *b"\xBF\xBF"] {
                bytes[14..].copy_from_slice(&end);
                check(&bytes);
            }
        }
    }
}
