# Writing JSON

[`JsonWriter`](api/writer.md#jsonwriter) appends JSON to a `Vec<u8>`, one value at a time.
It is the mirror of [`Jiter`](iterator.md): you make the calls in the order of the document, and nothing is built in
between.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_object();
writer.write_key("name");
writer.write_str("John Doe");
writer.write_key("age");
writer.write_u64(43);
writer.write_key("phones");
writer.start_array();
writer.write_str("+44 1234567");
writer.write_str("+44 2345678");
writer.end_array();
writer.end_object();
writer.finish();

assert_eq!(json, br#"{"name":"John Doe","age":43,"phones":["+44 1234567","+44 2345678"]}"#);
```

To serialize a type which implements serde's `Serialize`, use [`jiter::serde::to_vec`](serde.md#serializing).
To serialize a [`JsonValue`](json-value.md#writing-a-value-back), use `JsonValue::to_json` or `to_json_pretty`.

## The rules

- Call `write_key` before each value of an object, and put the items of an array between `start_array` and
  `end_array`.
  The writer adds the commas and colons.
- Call `finish` when the value is complete.
  Until then the contents of the `Vec` are not specified.
- The writer does not check that the calls describe a valid document.
  A value in an object with no key before it, or an `end_array` with no `start_array`, gives malformed JSON and no
  error.

`JsonWriter::new` appends, so anything already in the `Vec` is kept in front of the JSON.

## Values

| Method                                               | Writes                               |
| ---------------------------------------------------- | ------------------------------------ |
| `write_null`                                         | `null`                               |
| `write_bool`                                         | `true` or `false`                    |
| `write_i64`, `write_u64`, `write_i128`, `write_u128` | an integer                           |
| `write_f64`, `write_f32`                             | a float                              |
| `write_str`                                          | a string, with quotes and escapes    |
| `write_raw`                                          | text which is already JSON, as it is |

A float is written as the shortest decimal which parses back to the same value.

`NaN` and the infinities are not JSON, and `write_f64` and `write_f32` write them as `null`.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_array();
writer.write_f64(0.1 + 0.2);
writer.write_f64(1e21);
writer.write_f64(f64::NAN);
writer.write_str("tab\t \"quoted\" é");
writer.end_array();
writer.finish();

assert_eq!(String::from_utf8(json).unwrap(), r#"[0.30000000000000004,1e+21,null,"tab\t \"quoted\" é"]"#);
```

Strings are escaped as `serde_json` escapes them: quotes, backslashes and control characters, and nothing else.
Characters outside ASCII are written as UTF-8, not as `\u` escapes.

### Raw JSON

`write_raw` copies text into the output without looking at it, for JSON you already have as text.
It has to be one complete JSON value.

```rust
use jiter::JsonWriter;

let cached = r#"{"id":7,"tags":["a","b"]}"#;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_object();
writer.write_key("count");
writer.write_u64(1);
writer.write_key("item");
writer.write_raw(cached);
writer.end_object();
writer.finish();

assert_eq!(json, br#"{"count":1,"item":{"id":7,"tags":["a","b"]}}"#);
```

### Integer keys

JSON object keys are strings.
`write_key_u64` and `write_key_i64` write an integer as a key, in quotes, without making a `String` of it first.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_object();
writer.write_key_u64(404);
writer.write_str("not found");
writer.end_object();
writer.finish();

assert_eq!(json, br#"{"404":"not found"}"#);
```

## Empty containers

`end_array` and `end_object` find out for themselves whether anything was written since the matching start.
`end_array_of(empty)` and `end_object_of(empty)` take that from you instead, which saves the check when you already
know, for example from the length of the collection you are writing.
Passing the wrong value gives malformed JSON.

## Indented output

`JsonWriter::new` writes compact JSON, with no whitespace anywhere.
`JsonWriter::pretty(buf, indent)` writes each array item and object member on a line of its own, indented by `indent`
spaces for each level of nesting, with a space after the colon of a key.
The calls are the same.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::pretty(&mut json, 2);
writer.start_object();
writer.write_key("name");
writer.write_str("jiter");
writer.write_key("versions");
writer.start_array();
writer.write_u64(1);
writer.write_f64(2.5);
writer.end_array();
writer.write_key("tags");
writer.start_array();
writer.end_array();
writer.end_object();
writer.finish();

let expected = r#"{
  "name": "jiter",
  "versions": [
    1,
    2.5
  ],
  "tags": []
}"#;
assert_eq!(String::from_utf8(json).unwrap(), expected);
```

Empty arrays and objects are written as `[]` and `{}`.
`write_raw` copies its text as it is, so the whitespace inside it is not changed.

The two kinds of writer are different types: `JsonWriter<'a>` is the compact one, and `pretty` returns a
`JsonWriter<'a, PrettyFormat>`.
A function which takes either is generic over [`JsonFormat`](api/writer.md#jsonformat).

## Other buffers

A writer can append to any type which implements [`JsonBuffer`](api/writer.md#jsonbuffer), not only a `Vec<u8>`.
The trait is for a buffer whose bytes are all initialized and which can be made longer, so that JSON can be written
where it is wanted without a copy.
The Python package uses it to write straight into the `bytes` object that `to_json` returns.

## Matching `serde_json`

Compact output is the same, byte for byte, as `serde_json::to_vec` writes for the same values.
Output indented by two spaces is the same as `serde_json::to_vec_pretty` writes.
Two of `serde_json`'s own types are exceptions when written through [`jiter::serde`](serde.md#serializing).
