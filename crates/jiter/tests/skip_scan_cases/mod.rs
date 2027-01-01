//! JSON documents for testing the structural scan that skips arrays and objects: generated
//! ones, valid and edited, and hand-picked shapes. Used by `tests/skip_scan.rs` and, through a
//! `#[path]` module, by the scan's own tests in `src/simd/structural.rs`.

use proptest::prelude::*;

pub fn json_string() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => prop::collection::vec(
            prop_oneof![
                8 => any::<char>(),
                1 => Just('"'), 1 => Just('\\'), 1 => Just('/'), 1 => Just('\n'), 1 => Just('\t'),
                1 => Just('{'), 1 => Just('}'), 1 => Just('['), 1 => Just(']'), 1 => Just(','),
                1 => Just('\u{1}'), 1 => Just('\u{1F600}'), 1 => Just('\u{e9}'),
            ],
            0..40,
        )
        .prop_map(|chars| serde_json::to_string(&chars.into_iter().collect::<String>()).unwrap()),
        // long enough to span several blocks
        1 => (60usize..300).prop_map(|n| format!("\"{}\"", "abcdefgh".repeat(n / 8 + 1))),
        // explicit escapes, surrogate pairs included
        1 => prop::sample::select(vec![
            r#""éA""#, r#""😀""#, r#""a\\\"b""#, r#""\/\b\f\n\r\t""#,
            r#""é tail""#, "\"\\\\\\\\\"",
        ]).prop_map(str::to_string),
    ]
}

pub fn json_number() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<i64>().prop_map(|i| i.to_string()),
        "-?(0|[1-9][0-9]{0,25})(\\.[0-9]{1,30})?([eE][+-]?[0-9]{1,3})?",
        any::<f64>()
            .prop_filter("finite", |f| f.is_finite())
            .prop_map(|f| format!("{f:?}")),
        prop::sample::select(vec!["NaN", "Infinity", "-Infinity"]).prop_map(str::to_string),
    ]
}

/// Well-formed documents (bar the `NaN`/`Infinity` extension, which only `allow_inf_nan`
/// admits), with varied whitespace, as text so number spellings are generated too.
pub fn json_text() -> impl Strategy<Value = String> {
    let ws = prop::sample::select(vec!["", " ", "\n", "\t ", " \r\n  "]);
    let leaf = prop_oneof![
        Just("null".to_string()),
        Just("true".to_string()),
        Just("false".to_string()),
        json_number(),
        json_string(),
    ];
    leaf.prop_recursive(6, 80, 8, move |inner| {
        let ws2 = ws.clone();
        prop_oneof![
            (prop::collection::vec(inner.clone(), 0..8), ws.clone())
                .prop_map(|(items, w)| { format!("[{w}{}{w}]", items.join(&format!("{w},{w}"))) }),
            (prop::collection::vec((json_string(), inner), 0..8), ws2).prop_map(|(entries, w)| {
                let body = entries
                    .iter()
                    .map(|(k, v)| format!("{k}{w}:{w}{v}"))
                    .collect::<Vec<_>>()
                    .join(&format!("{w},{w}"));
                format!("{{{w}{body}{w}}}")
            }),
        ]
    })
}

/// A single edit that usually breaks a document.
#[derive(Debug, Clone)]
pub enum Edit {
    Replace(prop::sample::Index, u8),
    Insert(prop::sample::Index, u8),
    Delete(prop::sample::Index),
    Truncate(prop::sample::Index),
}

pub fn edit() -> impl Strategy<Value = Edit> {
    let byte = prop::sample::select(b"\"\\{}[]:, x0-.e\x01\xc3u".to_vec());
    prop_oneof![
        (any::<prop::sample::Index>(), byte.clone()).prop_map(|(i, b)| Edit::Replace(i, b)),
        (any::<prop::sample::Index>(), byte).prop_map(|(i, b)| Edit::Insert(i, b)),
        any::<prop::sample::Index>().prop_map(Edit::Delete),
        any::<prop::sample::Index>().prop_map(Edit::Truncate),
    ]
}

pub fn apply(data: &mut Vec<u8>, edit: &Edit) {
    if data.is_empty() {
        return;
    }
    match *edit {
        Edit::Replace(i, b) => {
            let at = i.index(data.len());
            data[at] = b;
        }
        Edit::Insert(i, b) => data.insert(i.index(data.len() + 1), b),
        Edit::Delete(i) => {
            data.remove(i.index(data.len()));
        }
        Edit::Truncate(i) => data.truncate(i.index(data.len() + 1)),
    }
}

/// Hand-picked shapes: empty and whitespace-only containers, escapes of every kind and
/// escapes and tokens straddling a 64-byte block edge, every grammar error the skip reports,
/// the recursion limit on both sides, and what follows a container's end.
pub fn edge_cases() -> Vec<String> {
    let deep = |n: usize| format!("{}1{}", "[".repeat(n), "]".repeat(n));
    let ones = "1,".repeat(40);
    vec![
        // the scan takes over inside an array whose depth an object held before
        format!(r#"[{{"k":[1]}},[{ones}1]]"#),
        format!(r#"{{"a":[{{"k":{{"j":1}}}},{{"m":[{ones}1]}}]}}"#),
        // ... and the rest is invalid, past where it takes over
        format!(r#"[{{"k":[1]}},[{ones}1}}]"#),
        format!("[{ones}1,]"),
        // ... and closed with the other kind of bracket
        format!(r#"{{"a":"{ones}"]"#),
        format!(r#"["{ones}"}}"#),
        format!(r#"{{"a":["{ones}"]]"#),
        format!(r#"[{{"a":"{ones}"]]"#),
        format!(r#"{{"a":[{ones}1],"b" 1}}"#),
        format!("[{ones}[[[[1]]]]]"),
        format!("[{ones}{}]", deep(250)),
        // nesting past the handover, innermost empty and not
        format!("[{ones}[[[[]]]]]"),
        format!("[{ones}[[[[1]]]]]"),
        "[]".into(),
        "{}".into(),
        "[ ]".into(),
        "{ }".into(),
        r#"{"a":"}"}"#.into(),
        r#"["\"]", 1]"#.into(),
        r#"["\\"]"#.into(),
        r#"["\\\"]"]"#.into(),
        r#"["😀"]"#.into(),
        r#"["\ud83d"]"#.into(),
        r#"["\ude00"]"#.into(),
        r#"["\ud83dA"]"#.into(),
        r#"["\u12"]"#.into(),
        r#"["\x"]"#.into(),
        r#"["\"#.into(),
        "[\"\u{1}\"]".into(),
        "[\"\t\"]".into(),
        format!("[{}]", "\"x\",".repeat(30) + "1"),
        format!("{{\"k\":\"{}\"}}", "\\\\".repeat(70)),
        format!("{{\"k\":\"{}\\\"\"}}", "\\\\".repeat(31)),
        format!("[\"{}\"]", "a".repeat(200)),
        format!("[\"{}\\n\"]", "a".repeat(63)),
        format!("[\"{}\\u00e9\"]", "a".repeat(61)),
        format!("[{}1]", " ".repeat(63)),
        format!("[{}]", "1,".repeat(40) + "1"),
        format!("[{}12345]", " ".repeat(60)),
        format!("[{}true]", " ".repeat(61)),
        format!("[{}truex]", " ".repeat(61)),
        "[1,2".into(),
        r#"{"a":"unterminated}"#.into(),
        "[1,]".into(),
        r#"{"a":1,}"#.into(),
        "[,1]".into(),
        "[1 2]".into(),
        r#"{"a" 1}"#.into(),
        r#"{"a":}"#.into(),
        r#"{"a"}"#.into(),
        "{,}".into(),
        "{1:2}".into(),
        "[1}".into(),
        "{]".into(),
        r#"{"a":[1}]"#.into(),
        "[01]".into(),
        "[1.]".into(),
        "[1e]".into(),
        "[-]".into(),
        "[+1]".into(),
        "[.5]".into(),
        "[1.5e3]".into(),
        "[123abc]".into(),
        "[nul]".into(),
        "[nulll]".into(),
        "[NaN]".into(),
        "[Infinity]".into(),
        "[-Infinity]".into(),
        "[-Infinityx]".into(),
        "[Inf]".into(),
        "[\u{e9}]".into(),
        "[\u{1}]".into(),
        "[\"a\"\"b\"]".into(),
        "[1\"a\"]".into(),
        deep(199),
        deep(200),
        deep(201),
        deep(1000),
        // the container ends and what follows must not be looked at, even in the same block
        "[]\n\"\u{1}\"".into(),
        "[]\"\\x\"".into(),
        "{}}".into(),
        "[]]".into(),
        "[] x".into(),
        "{}\"\\ud83d\"".into(),
        "[1]\"unterminated".into(),
        "[[]]\"\u{1}".into(),
        format!("[]{}\"\u{1}\"", " ".repeat(70)),
        format!("[\"{}\"]\u{1}", "a".repeat(60)),
    ]
}

/// Shapes that straddle a 64-byte block edge or sit at the end of a block: escapes, long
/// tokens, and literals whose token is shorter than the literal.
pub fn block_edge_cases() -> Vec<String> {
    vec![
        // an escape straddling a block edge, the rest of the next block plain string content
        format!("[\"{}\\n{}\"]", "a".repeat(61), "b".repeat(70)),
        format!("[\"{}\\a{}\"]", "a".repeat(61), "b".repeat(70)),
        format!("[\"{}\\u00e9{}\"]", "a".repeat(61), "b".repeat(70)),
        format!("[\"{}\\u00g9{}\"]", "a".repeat(61), "b".repeat(70)),
        format!("[\"{}\\\"{}\"]", "a".repeat(61), "b".repeat(70)),
        format!("[\"{}\\\\{}\"]", "a".repeat(61), "b".repeat(70)),
        format!("[\"{}\\\\{}\"]", "a".repeat(62), "b".repeat(70)),
        format!("[\"{}\\ud83d\\ude00{}\"]", "a".repeat(58), "b".repeat(70)),
        format!("[\"{}\\ud83d\\ude00{}\"]", "a".repeat(55), "b".repeat(70)),
        format!("{}1{}", "{\"a\":".repeat(200), "}".repeat(200)),
        format!("{}1{}", "{\"a\":".repeat(201), "}".repeat(201)),
        // literals entirely inside a block, ending at its last byte or just before
        format!("[{}true]", " ".repeat(58)),
        format!("[{}null]", " ".repeat(58)),
        format!("[{}false]", " ".repeat(57)),
        format!("[{}true,1]", " ".repeat(30)),
        format!("[{}false,null,true]", " ".repeat(20)),
        format!("[{}truex]", " ".repeat(30)),
        // right length, wrong bytes: only the word compare can reject these
        format!("[{}trux]", " ".repeat(58)),
        format!("[{}nulx]", " ".repeat(30)),
        format!("[{}fxlse]", " ".repeat(30)),
        format!("[{}falsx]", " ".repeat(57)),
        format!("[{}fals]", " ".repeat(30)),
        format!("[{}nulll]", " ".repeat(30)),
        format!("[{}tru]", " ".repeat(58)),
        format!("[{}nul]", " ".repeat(30)),
        // a literal's first byte near the end of a block, the token shorter than the literal
        format!("[{}t,1]", " ".repeat(60)),
        format!("[{}fa,1]", " ".repeat(59)),
        format!("[{}nul]", " ".repeat(60)),
        format!("[{}true]", " ".repeat(59)),
        format!("[{}-5]", " ".repeat(60)),
        // tokens of a block or more, starting like a literal, a number, or nothing known
        format!("[{}]", "t".repeat(70)),
        format!("[{}]", "false".repeat(20)),
        format!("[{}]", "n".repeat(64)),
        format!("[{}]", "1".repeat(70)),
        format!("[{}]", "x".repeat(70)),
        format!("[{}]", "-".repeat(70)),
        format!("[{}.{}e{}]", "1".repeat(30), "2".repeat(30), "3".repeat(30)),
    ]
}

/// The index at which `take_value_skip` hands the documents from [`after_handover`] to the scan:
/// that of the comma after the string, 64 bytes past the string's start.
pub const HANDOVER_AT: usize = 69;

/// `data` in an array after a 66-byte string, so that the scan, which takes over at the comma
/// after it, reads all of `data`: once starting at the scan's second byte, and once at the start
/// of its second block.
pub fn after_handover(data: &[u8]) -> [Vec<u8>; 2] {
    [0, 63].map(|spaces| {
        let mut placed = format!("[\"{}\",{}", "x".repeat(66), " ".repeat(spaces)).into_bytes();
        debug_assert_eq!(placed[HANDOVER_AT], b',');
        placed.extend_from_slice(data);
        placed.push(b']');
        placed
    })
}
