---
description: "Complete Rust examples for jiter: read one field from a large document, total a column without allocating, and read and write JSON lines with serde."
---

# Examples

Each example is a complete program, apart from `fn main`.

## Read one field from a large document

To get one value out of a document, [`Jiter`](iterator.md) can skip everything else.
Skipped values are checked for syntax but nothing is built for them, and no memory is allocated.

```rust
use jiter::{Jiter, JiterError};

/// The `"version"` of a package manifest, if it has one.
fn version(json: &[u8]) -> Result<Option<String>, JiterError> {
    let mut jiter = Jiter::new(json);
    let mut next = jiter.next_object()?;
    while let Some(key) = next {
        if key == "version" {
            return Ok(Some(jiter.next_str()?.to_owned()));
        }
        jiter.next_skip()?;
        next = jiter.next_key()?;
    }
    Ok(None)
}

let manifest = br#"{
    "name": "jiter",
    "dependencies": {"serde": {"version": "1", "optional": true}},
    "version": "0.19.0",
    "keywords": ["JSON", "parsing"]
}"#;
assert_eq!(version(manifest).unwrap().as_deref(), Some("0.19.0"));
```

The `"version"` inside `"dependencies"` is not found, because `next_skip` moves past the whole of that object.
Returning as soon as the field is found leaves the rest of the document unread, and unchecked.

## Total a column without allocating

Reading numbers with `Jiter` puts each one straight into an `f64`.
The function allocates nothing, however long the array is, unless a key has an escape sequence in it: decoding one
needs a buffer.

```rust
use jiter::{Jiter, JiterError};

/// Sum the `"amount"` of every object in an array.
fn total(json: &[u8]) -> Result<f64, JiterError> {
    let mut jiter = Jiter::new(json);
    let mut total = 0.0;
    let mut next_item = jiter.next_array()?;
    while next_item.is_some() {
        let mut next_key = jiter.next_object()?;
        while let Some(key) = next_key {
            if key == "amount" {
                total += jiter.next_float()?;
            } else {
                jiter.next_skip()?;
            }
            next_key = jiter.next_key()?;
        }
        next_item = jiter.array_step()?;
    }
    jiter.finish()?;
    Ok(total)
}

let json = br#"[
    {"id": 1, "amount": 12.5, "note": "first"},
    {"id": 2, "amount": 30},
    {"id": 3, "tags": ["no amount"]}
]"#;
assert_eq!(total(json).unwrap(), 42.5);
```

## Remove a field from a document

`Jiter` and [`JsonWriter`](writing.md) together rewrite a document without parsing the parts that do not
change.
Here each value that is kept is copied from the input as text, with `slice_to_current` and `write_raw`.

```rust
use jiter::{Jiter, JiterError, JsonWriter};

/// Copy a JSON object, leaving out the key `remove`.
fn without_key(json: &[u8], remove: &str) -> Result<Vec<u8>, JiterError> {
    let mut out = Vec::with_capacity(json.len());
    let mut writer = JsonWriter::new(&mut out);
    let mut jiter = Jiter::new(json);

    writer.start_object().unwrap();
    let mut next = jiter.next_object()?;
    while let Some(key) = next {
        let keep = key != remove;
        if keep {
            writer.write_key(key).unwrap();
        }
        // move to the first byte of the value, then past the value
        jiter.peek()?;
        let start = jiter.current_index();
        jiter.next_skip()?;
        if keep {
            let value = std::str::from_utf8(jiter.slice_to_current(start)).expect("the input is UTF-8");
            writer.write_raw(value).unwrap();
        }
        next = jiter.next_key()?;
    }
    writer.end_object().unwrap();
    writer.finish();
    jiter.finish()?;
    Ok(out)
}

let json = br#"{"user": "alice", "password": "hunter2", "roles": ["admin", "dev"]}"#;
let cleaned = without_key(json, "password").unwrap();
assert_eq!(cleaned, br#"{"user":"alice","roles":["admin", "dev"]}"#);
```

The values are copied as they were written, so the space inside `["admin", "dev"]` is still there.
`next_skip` does not check that strings are valid UTF-8, which is why the conversion to `&str` is checked here.

## Deserialize JSON lines with serde

With the `serde` feature, each line of a JSON lines file deserializes into a struct.
The `&str` fields borrow from the input, so no strings are copied.

```rust
use serde::Deserialize;

#[derive(Deserialize, Debug, PartialEq)]
struct Event<'a> {
    event: &'a str,
    user: &'a str,
    ms: u32,
}

let input = r#"{"event": "login", "user": "alice", "ms": 12}
{"event": "search", "user": "bob", "ms": 250}

{"event": "login", "user": "carol", "ms": 9}
"#;

let mut slowest: Option<Event> = None;
for (number, line) in input.lines().enumerate() {
    if line.trim().is_empty() {
        continue;
    }
    let event: Event = match jiter::serde::from_str(line) {
        Ok(event) => event,
        Err(error) => panic!("line {}: {}", number + 1, error.description(line.as_bytes())),
    };
    if slowest.as_ref().is_none_or(|s| event.ms > s.ms) {
        slowest = Some(event);
    }
}
assert_eq!(slowest, Some(Event { event: "search", user: "bob", ms: 250 }));
```

A `&str` field fails for a string with an escape sequence in it.
Use `Cow<str>` with `#[serde(borrow)]` where that can happen, see [borrowing strings](serde.md#borrowing-strings).

## Write JSON lines with serde

`write_to_vec` appends the JSON for a value to a `Vec<u8>`, so a file of JSON lines can be built in one buffer with
no allocation for each record.

```rust
use serde::Serialize;

#[derive(Serialize)]
struct Event<'a> {
    event: &'a str,
    user: &'a str,
    ms: u32,
}

let events = [
    Event { event: "login", user: "alice", ms: 12 },
    Event { event: "search", user: "bob", ms: 250 },
];

let mut lines = Vec::new();
for event in &events {
    jiter::serde::write_to_vec(&mut lines, event).unwrap();
    lines.push(b'\n');
}

let expected = r#"{"event":"login","user":"alice","ms":12}
{"event":"search","user":"bob","ms":250}
"#;
assert_eq!(String::from_utf8(lines).unwrap(), expected);
```

## Write a response without building it first

[`JsonWriter`](writing.md) writes rows straight from an iterator, so a large response needs no `Vec` of structs and
no `JsonValue` in memory.
A part which is already JSON, here a cached summary, is copied in with `write_raw`.

```rust
use jiter::JsonWriter;

fn write_page(json: &mut Vec<u8>, rows: impl Iterator<Item = (u64, f64)>, summary: &str) {
    let mut writer = JsonWriter::new(json);
    writer.start_object().unwrap();
    writer.write_key("rows").unwrap();
    writer.start_array().unwrap();
    for (id, score) in rows {
        writer.start_object().unwrap();
        writer.write_key("id").unwrap();
        writer.write_u64(id).unwrap();
        writer.write_key("score").unwrap();
        writer.write_f64(score).unwrap();
        writer.end_object().unwrap();
    }
    writer.end_array().unwrap();
    writer.write_key("summary").unwrap();
    writer.write_raw(summary).unwrap();
    writer.end_object().unwrap();
    writer.finish();
}

let mut json = Vec::new();
let rows = (1..=2).map(|id| (id, id as f64 / 4.0));
write_page(&mut json, rows, r#"{"mean":0.375}"#);

assert_eq!(
    String::from_utf8(json).unwrap(),
    r#"{"rows":[{"id":1,"score":0.25},{"id":2,"score":0.5}],"summary":{"mean":0.375}}"#
);
```

## Read a document that is still arriving

`PartialMode` lets `JsonValue` parse a document which stops early, for input that arrives in pieces.
Parse the bytes received so far after each piece.

```rust
use jiter::{JsonValue, PartialMode};

let chunks: [&[u8]; 3] = [br#"{"title": "Par"#, br#"tial JSON", "tags": ["a", "#, br#""b"]}"#];

let mut received = Vec::new();
let mut seen = Vec::new();
for chunk in chunks {
    received.extend_from_slice(chunk);
    let value = JsonValue::parse_with_config(&received, false, PartialMode::TrailingStrings).unwrap();
    seen.push(String::from_utf8(value.to_json()).unwrap());
}

assert_eq!(
    seen,
    [
        r#"{"title":"Par"}"#,
        r#"{"title":"Partial JSON","tags":["a"]}"#,
        r#"{"title":"Partial JSON","tags":["a","b"]}"#,
    ]
);

// once the input has ended, parse without partial mode to check that the document is complete
assert!(JsonValue::parse(&received, false).is_ok());
```
