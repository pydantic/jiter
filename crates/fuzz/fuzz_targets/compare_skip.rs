#![no_main]

use jiter::{Jiter, JiterError, JiterErrorType, JsonError, JsonErrorType, JsonValue};

use libfuzzer_sys::fuzz_target;
fn errors_equal(value_error: &JsonError, jiter_error: &JiterError) {
    let jiter_error_type = match &jiter_error.error_type {
        JiterErrorType::JsonError(json_error_type) => json_error_type,
        JiterErrorType::WrongType { .. } => panic!("Expected JsonError, found WrongType"),
    };
    assert_eq!(&value_error.error_type, jiter_error_type);
    assert_eq!(value_error.index, jiter_error.index);
}

/// For input that fails only because a float overflows, the result of parsing it with
/// `allow_inf_nan` on, which skipping with `allow_inf_nan` on has to match.
fn float_overflow<'j>(json_data: &'j [u8], json_error: &JsonError) -> Option<Result<JsonValue<'j>, JsonError>> {
    if json_error.error_type != JsonErrorType::NumberOutOfRange {
        return None;
    }
    let parsed = JsonValue::parse(json_data, true);
    (parsed.as_ref().err() != Some(json_error)).then_some(parsed)
}

fuzz_target!(|json: String| {
    let json_data = json.as_bytes();
    match JsonValue::parse(json_data, false) {
        Ok(_) => {
            let mut jiter = Jiter::new(json_data);
            jiter.next_skip().unwrap();
            jiter.finish().unwrap();
        }
        Err(json_error) => {
            if let Some(parsed) = float_overflow(json_data, &json_error) {
                let mut jiter = Jiter::new(json_data).with_allow_inf_nan();
                let skipped = jiter.next_skip().and_then(|()| jiter.finish());
                match (parsed, skipped) {
                    (Ok(_), Ok(())) => {}
                    (Err(json_error), Err(jiter_error)) => errors_equal(&json_error, &jiter_error),
                    (parsed, skipped) => panic!("parse and skip disagree: {parsed:?} {skipped:?}"),
                }
                return;
            }
            let mut jiter = Jiter::new(json_data);
            let jiter_error = match jiter.next_skip() {
                Ok(_) => jiter.finish().unwrap_err(),
                Err(e) => e,
            };
            errors_equal(&json_error, &jiter_error);
        }
    };
});
