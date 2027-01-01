#![no_main]
//! Partial mode parses a document cut off at any byte. Every prefix of a valid document must give
//! a value the full document extends, the full document must give the same value in every mode,
//! and an error other than the input ending early must not be forgiven.

use jiter::{JsonErrorType, JsonValue, PartialMode};
use libfuzzer_sys::fuzz_target;

/// The longest input whose every prefix is parsed; longer ones are cut at this many points.
const MAX_CUTS: usize = 2048;

fuzz_target!(|data: &[u8]| {
    for mode in [PartialMode::On, PartialMode::TrailingStrings] {
        check(data, mode);
    }
});

fn check(data: &[u8], mode: PartialMode) {
    match JsonValue::parse(data, false) {
        Ok(full) => {
            let partial = JsonValue::parse_with_config(data, false, mode, false).expect("a valid document parses");
            assert_eq!(partial, full, "a complete document parses the same in {mode:?}");
            let step = data.len().div_ceil(MAX_CUTS).max(1);
            for cut in (0..data.len()).step_by(step) {
                check_prefix(&data[..cut], &full, mode);
            }
        }
        Err(error) if is_eof(&error.error_type) => {
            // the input ended early; what partial mode makes of it is what the prefix checks cover
            let _ = JsonValue::parse_with_config(data, false, mode, false);
        }
        Err(error) if error.error_type == JsonErrorType::TrailingCharacters => {
            // partial mode stops at the end of the first value
            let value = JsonValue::parse_with_config(data, false, mode, false).expect("trailing characters are ignored");
            let first = JsonValue::parse(&data[..error.index], false).expect("the first value is complete");
            assert_eq!(value, first);
        }
        Err(error) => {
            let partial_error = JsonValue::parse_with_config(data, false, mode, false).expect_err("an error that isn't EOF");
            assert_eq!(partial_error, error, "partial mode reports the same error in {mode:?}");
        }
    }
}

/// `prefix` is the start of a document that parses to `full`.
fn check_prefix(prefix: &[u8], full: &JsonValue, mode: PartialMode) {
    match JsonValue::parse_with_config(prefix, false, mode, false) {
        Ok(value) => assert!(
            extends(full, &value, mode, trailing_number(prefix)),
            "{:?} in {mode:?} gave {value:?}, which {full:?} doesn't extend",
            String::from_utf8_lossy(prefix)
        ),
        Err(error) => {
            assert!(
                is_eof(&error.error_type),
                "{:?} in {mode:?}: {error:?}",
                String::from_utf8_lossy(prefix)
            );
            // only a scalar at the top level can be cut off with nothing to return
            let first = prefix.iter().find(|b| !b.is_ascii_whitespace());
            assert!(
                !matches!(first, Some(b'[' | b'{')),
                "{:?} in {mode:?}: {error:?}",
                String::from_utf8_lossy(prefix)
            );
        }
    }
}

/// The number the prefix ends in, as it would parse on its own: `None` when the prefix does not end
/// in a number, or ends in one that cannot be complete as it stands, such as `1.`, which partial
/// mode leaves out.
fn trailing_number(prefix: &[u8]) -> Option<JsonValue<'_>> {
    let start = prefix
        .iter()
        .rposition(|b| !matches!(b, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'))
        .map_or(0, |i| i + 1);
    JsonValue::parse(&prefix[start..], false).ok()
}

fn is_eof(error_type: &JsonErrorType) -> bool {
    matches!(
        error_type,
        JsonErrorType::EofWhileParsingList
            | JsonErrorType::EofWhileParsingObject
            | JsonErrorType::EofWhileParsingString
            | JsonErrorType::EofWhileParsingValue
    )
}

/// Whether `partial` can be what a prefix of `full` parses to: every value but the last one
/// opened is complete, and that one may be a shorter string (only with trailing strings), array or
/// object, or the number the prefix ends in.
fn extends(full: &JsonValue, partial: &JsonValue, mode: PartialMode, number: Option<JsonValue>) -> bool {
    match (full, partial) {
        (JsonValue::Array(full), JsonValue::Array(partial)) => {
            let Some((last, complete)) = partial.split_last() else {
                return true;
            };
            partial.len() <= full.len()
                && complete == &full[..complete.len()]
                && extends(&full[complete.len()], last, mode, number)
        }
        (JsonValue::Object(full), JsonValue::Object(partial)) => {
            let Some(((last_key, last), complete)) = partial.split_last() else {
                return true;
            };
            partial.len() <= full.len()
                && complete == &full[..complete.len()]
                && *last_key == full[complete.len()].0
                && extends(&full[complete.len()].1, last, mode, number)
        }
        (JsonValue::Str(full), JsonValue::Str(partial)) => match mode {
            PartialMode::TrailingStrings => full.starts_with(partial.as_ref()),
            _ => full == partial,
        },
        // a number cut short, `1` of `1.5e3`, is what its digits so far parse to
        (
            JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_),
            JsonValue::Int(_) | JsonValue::BigInt(_) | JsonValue::Float(_),
        ) if full != partial => number.as_ref() == Some(partial),
        _ => full == partial,
    }
}
