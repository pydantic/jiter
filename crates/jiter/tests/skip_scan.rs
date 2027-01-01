//! `Jiter::next_skip` against `JsonValue::parse` on documents built to reach the structural scan
//! that skips arrays and objects, from `skip_scan_cases`.
//!
//! The skip walks a container value by value and hands the rest to the scan 64 bytes into it, so
//! each document is checked as it is, where the scan takes over part way through any container
//! longer than that, and after a 66-byte string in an array, where the scan reads all of it.
//! The scan's 64-byte blocks then start one byte before the document or 64 bytes before it.

mod skip_parity;
mod skip_scan_cases;

use jiter::JsonErrorType;
use proptest::prelude::*;
use skip_parity::{Outcome, parse_outcome, skip_outcome};
use skip_scan_cases::{apply, block_edge_cases, edge_cases, edit, json_text};

/// `data` as it is, and after a string long enough that the scan reads all of `data`, at two
/// alignments against its blocks.
fn placements(data: &[u8]) -> Vec<Vec<u8>> {
    let mut all = vec![data.to_vec()];
    all.extend(skip_scan_cases::after_handover(data));
    all
}

/// Whether `next_skip` can be held to `JsonValue::parse`'s outcome: it does not check that strings
/// are valid UTF-8, and it accepts integers beyond i64 without `num-bigint`.
fn comparable(parsed: &Outcome) -> bool {
    match parsed {
        Err((JsonErrorType::InvalidUnicodeCodePoint, _)) => false,
        #[cfg(not(feature = "num-bigint"))]
        Err((JsonErrorType::NumberOutOfRange, _)) => false,
        _ => true,
    }
}

fn assert_agree(data: &[u8]) -> Result<(), TestCaseError> {
    for placed in placements(data) {
        for allow_inf_nan in [false, true] {
            let parsed = parse_outcome(&placed, allow_inf_nan);
            if comparable(&parsed) {
                prop_assert_eq!(
                    skip_outcome(&placed, allow_inf_nan),
                    parsed,
                    "allow_inf_nan={} on {:?}",
                    allow_inf_nan,
                    String::from_utf8_lossy(&placed)
                );
            }
        }
    }
    Ok(())
}

proptest! {
    // 20k cases of each ran on both architectures while the scan was written; enough here to
    // catch a regression without slowing the suite
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn agrees_with_parse_on_valid_documents(json in json_text()) {
        assert_agree(json.as_bytes())?;
    }

    #[test]
    fn agrees_with_parse_on_edited_documents(json in json_text(), edits in prop::collection::vec(edit(), 1..3)) {
        let mut data = json.into_bytes();
        for edit in &edits {
            apply(&mut data, edit);
        }
        assert_agree(&data)?;
    }
}

#[test]
fn edge_cases_agree_with_parse() {
    for case in edge_cases().iter().chain(&block_edge_cases()) {
        assert_agree(case.as_bytes()).unwrap();
    }
}
