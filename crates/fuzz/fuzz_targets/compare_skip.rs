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

fn float_overflow(json_data: &[u8], json_error: &JsonError) -> bool {
    json_error.error_type == JsonErrorType::NumberOutOfRange
        && JsonValue::parse(json_data, true).err().as_ref() != Some(json_error)
}

fuzz_target!(|json: String| {
    let json_data = json.as_bytes();
    match JsonValue::parse(json_data, false) {
        Ok(_) => {
            let mut jiter = Jiter::new(json_data);
            jiter.next_skip().unwrap();
            jiter.finish().unwrap();
        }
        Err(json_error) if float_overflow(json_data, &json_error) => {
            let mut jiter = Jiter::new(json_data).with_allow_inf_nan();
            let skipped = jiter.next_skip().and_then(|()| jiter.finish());
            match (JsonValue::parse(json_data, true), skipped) {
                (Ok(_), Ok(())) => {}
                (Err(json_error), Err(jiter_error)) => errors_equal(&json_error, &jiter_error),
                (parsed, skipped) => panic!("parse and skip disagree: {parsed:?} {skipped:?}"),
            }
        }
        Err(json_error) => {
            let mut jiter = Jiter::new(json_data);
            let jiter_error = match jiter.next_skip() {
                Ok(_) => jiter.finish().unwrap_err(),
                Err(e) => e,
            };
            errors_equal(&json_error, &jiter_error);
        }
    };
});
