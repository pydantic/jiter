use std::fmt;
use std::ops::Range;

use crate::errors::{JsonError, LinePosition, json_err};
use crate::number_decoder::AbstractNumberDecoder;
use crate::string_decoder::{AbstractStringDecoder, Tape};

#[derive(Copy, Clone, PartialEq, Eq)]
pub struct Peek(u8);

#[allow(non_upper_case_globals)] // while testing
impl Peek {
    pub const Null: Self = Self(b'n');
    pub const True: Self = Self(b't');
    pub const False: Self = Self(b'f');
    pub const Minus: Self = Self(b'-');
    pub const Infinity: Self = Self(b'I');
    pub const NaN: Self = Self(b'N');
    pub const String: Self = Self(b'"');
    pub const Array: Self = Self(b'[');
    pub const Object: Self = Self(b'{');
}

impl fmt::Debug for Peek {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            b'n' => write!(f, "Null"),
            b't' => write!(f, "True"),
            b'f' => write!(f, "False"),
            b'-' => write!(f, "Minus"),
            b'I' => write!(f, "Infinity"),
            b'N' => write!(f, "NaN"),
            b'"' => write!(f, "String"),
            b'[' => write!(f, "Array"),
            b'{' => write!(f, "Object"),
            _ => write!(f, "Peek({:?})", self.0 as char),
        }
    }
}

impl Peek {
    pub const fn new(next: u8) -> Self {
        Self(next)
    }

    pub const fn is_num(self) -> bool {
        self.0.is_ascii_digit() || matches!(self, Self::Minus | Self::Infinity | Self::NaN)
    }

    pub const fn into_inner(self) -> u8 {
        self.0
    }
}

static TRUE_REST: [u8; 3] = *b"rue";
static FALSE_REST: [u8; 4] = *b"alse";
static NULL_REST: [u8; 3] = *b"ull";
static NAN_REST: [u8; 2] = *b"aN";
static INFINITY_REST: [u8; 7] = *b"nfinity";

/// Walks JSON a token at a time.
///
/// `INDENTED` chooses how whitespace is skipped. Without it whitespace is taken a byte at a
/// time, which is the least work for a document that has little or none. With it, runs of
/// spaces are skipped eight bytes at a time, which costs a document without them a little and
/// saves an indented one a lot. [`looks_indented`] says which suits a document.
#[derive(Debug, Clone)]
pub(crate) struct Parser<'j, const INDENTED: bool = false> {
    data: &'j [u8],
    pub index: usize,
}

/// Whether `data` starts the way pretty-printed JSON does, with a line break straight after
/// the bracket that opens its root.
///
/// This is how [`JsonValue`](crate::JsonValue) parsing, `jiter::serde::from_slice` and the Python
/// parser choose how to skip whitespace, and what to choose between [`Jiter::new`](crate::Jiter::new)
/// and [`Jiter::new_indented`](crate::Jiter::new_indented) by. The choice only affects speed: a
/// document indented in some other way is read correctly, without the faster skipping.
pub fn looks_indented(data: &[u8]) -> bool {
    matches!(data, [b'{' | b'[', b'\n' | b'\r', ..])
}

impl<'j, const INDENTED: bool> Parser<'j, INDENTED> {
    pub fn new(data: &'j [u8]) -> Self {
        Self { data, index: 0 }
    }

    #[allow(dead_code)]
    pub fn slice(&self, range: Range<usize>) -> Option<&[u8]> {
        self.data.get(range)
    }

    pub fn current_position(&self) -> LinePosition {
        LinePosition::find(self.data, self.index)
    }

    pub fn peek(&mut self) -> Result<Peek, JsonError> {
        if let Some(next) = self.eat_whitespace() {
            Ok(Peek::new(next))
        } else {
            json_err!(EofWhileParsingValue, self.index)
        }
    }

    pub fn array_first(&mut self) -> Result<Option<Peek>, JsonError> {
        self.index += 1;
        if let Some(next) = self.eat_whitespace() {
            if next == b']' {
                self.index += 1;
                Ok(None)
            } else {
                Ok(Some(Peek::new(next)))
            }
        } else {
            json_err!(EofWhileParsingList, self.index)
        }
    }

    #[inline(always)]
    pub fn array_step(&mut self) -> Result<Option<Peek>, JsonError> {
        if let Some(next) = self.eat_whitespace() {
            match next {
                b',' => {
                    // mutants-timeout: `+= with -=` the parser never finishes
                    self.index += 1;
                    let next = self.array_peek()?;
                    if next.is_none() {
                        json_err!(TrailingComma, self.index)
                    } else {
                        Ok(next)
                    }
                }
                b']' => {
                    self.index += 1;
                    Ok(None)
                }
                _ => {
                    json_err!(ExpectedListCommaOrEnd, self.index)
                }
            }
        } else {
            json_err!(EofWhileParsingList, self.index)
        }
    }

    pub fn object_first<'t, D: AbstractStringDecoder<'t, 'j>>(
        &mut self,
        tape: &'t mut Tape,
    ) -> Result<Option<D::Output>, JsonError>
    where
        'j: 't,
    {
        self.index += 1;
        if let Some(next) = self.eat_whitespace() {
            match next {
                b'"' => self.object_key::<D>(tape).map(Some),
                b'}' => {
                    self.index += 1;
                    Ok(None)
                }
                _ => json_err!(KeyMustBeAString, self.index),
            }
        } else {
            json_err!(EofWhileParsingObject, self.index)
        }
    }

    #[inline(always)]
    pub fn object_step<'t, D: AbstractStringDecoder<'t, 'j>>(
        &mut self,
        tape: &'t mut Tape,
    ) -> Result<Option<D::Output>, JsonError>
    where
        'j: 't,
    {
        if let Some(next) = self.eat_whitespace() {
            match next {
                b',' => {
                    self.index += 1;
                    match self.eat_whitespace() {
                        Some(b'"') => self.object_key::<D>(tape).map(Some),
                        Some(b'}') => json_err!(TrailingComma, self.index),
                        Some(_) => json_err!(KeyMustBeAString, self.index),
                        None => json_err!(EofWhileParsingValue, self.index),
                    }
                }
                b'}' => {
                    self.index += 1;
                    Ok(None)
                }
                _ => json_err!(ExpectedObjectCommaOrEnd, self.index),
            }
        } else {
            json_err!(EofWhileParsingObject, self.index)
        }
    }

    pub fn finish(&mut self) -> Result<(), JsonError> {
        if self.eat_whitespace().is_none() {
            Ok(())
        } else {
            json_err!(TrailingCharacters, self.index)
        }
    }

    pub fn consume_true(&mut self) -> Result<(), JsonError> {
        self.consume_ident(TRUE_REST)
    }

    pub fn consume_false(&mut self) -> Result<(), JsonError> {
        self.consume_ident(FALSE_REST)
    }

    pub fn consume_null(&mut self) -> Result<(), JsonError> {
        self.consume_ident(NULL_REST)
    }

    pub fn consume_string<'t, D: AbstractStringDecoder<'t, 'j>>(
        &mut self,
        tape: &'t mut Tape,
        allow_partial: bool,
    ) -> Result<D::Output, JsonError>
    where
        'j: 't,
    {
        let (output, index) = D::decode(self.data, self.index, tape, allow_partial)?;
        self.index = index;
        Ok(output)
    }

    pub fn consume_number<D: AbstractNumberDecoder>(&mut self, first: u8, allow_inf_nan: bool) -> Result<D, JsonError> {
        let (output, index) = D::decode(self.data, self.index, first, allow_inf_nan)?;
        self.index = index;
        Ok(output)
    }

    /// private method to get an object key, then consume the colon which should follow
    fn object_key<'t, D: AbstractStringDecoder<'t, 'j>>(&mut self, tape: &'t mut Tape) -> Result<D::Output, JsonError>
    where
        'j: 't,
    {
        let (output, index) = D::decode(self.data, self.index, tape, false)?;
        self.index = index;
        if let Some(next) = self.eat_whitespace() {
            if next == b':' {
                self.index += 1;
                Ok(output)
            } else {
                json_err!(ExpectedColon, self.index)
            }
        } else {
            json_err!(EofWhileParsingObject, self.index)
        }
    }

    fn consume_ident<const SIZE: usize>(&mut self, expected: [u8; SIZE]) -> Result<(), JsonError> {
        self.index = consume_ident(self.data, self.index, expected)?;
        Ok(())
    }

    fn array_peek(&mut self) -> Result<Option<Peek>, JsonError> {
        if let Some(next) = self.eat_whitespace() {
            match next {
                b']' => Ok(None),
                _ => Ok(Some(Peek::new(next))),
            }
        } else {
            json_err!(EofWhileParsingValue, self.index)
        }
    }

    fn eat_whitespace(&mut self) -> Option<u8> {
        if INDENTED {
            let mut next = *self.data.get(self.index)?;
            // every byte that can start a token is above a space, and whitespace is not
            if next <= b' ' {
                // mutants-equivalent: `== with !=` `skip_whitespace` then skips the space
                if next == b' '
                    // mutants-equivalent: `+ with *` as for the line above
                    && let Some(&after) = self.data.get(self.index + 1)
                    && after > b' '
                {
                    self.index += 1;
                    return Some(after);
                }
                self.index = skip_whitespace(self.data, self.index);
                next = *self.data.get(self.index)?;
            }
            Some(next)
        } else {
            while let Some(next) = self.data.get(self.index) {
                match next {
                    // mutants-timeout: `+= with *=` the parser never finishes
                    b' ' | b'\r' | b'\t' | b'\n' => self.index += 1,
                    _ => return Some(*next),
                }
            }
            None
        }
    }
}

/// The index of the first byte from `index` on that is not whitespace, or `data.len()`. Runs of
/// spaces, which is what indentation is, are skipped eight bytes at a time.
#[inline(never)]
fn skip_whitespace(data: &[u8], mut index: usize) -> usize {
    const SPACES: u64 = u64::from_le_bytes([b' '; 8]);

    while let Some(b' ' | b'\r' | b'\t' | b'\n') = data.get(index) {
        // mutants-timeout: `+= with *=` the parser never finishes
        index += 1;
        while let Some(chunk) = data.get(index..index + 8) {
            // mutants-equivalent: `^ with |` the spaces are then skipped a byte at a time
            let not_spaces = u64::from_le_bytes(chunk.try_into().unwrap()) ^ SPACES;
            if not_spaces != 0 {
                // mutants-timeout: `+= with -=` the parser never finishes
                index += (not_spaces.trailing_zeros() / 8) as usize;
                break;
            }
            index += 8;
        }
    }
    index
}

pub(crate) fn consume_infinity(data: &[u8], index: usize) -> Result<usize, JsonError> {
    consume_ident(data, index, INFINITY_REST)
}

pub(crate) fn consume_nan(data: &[u8], index: usize) -> Result<usize, JsonError> {
    consume_ident(data, index, NAN_REST)
}

fn consume_ident<const SIZE: usize>(data: &[u8], mut index: usize, expected: [u8; SIZE]) -> Result<usize, JsonError> {
    match data.get(index + 1..=index + SIZE) {
        Some(s) if s == expected => Ok(index + SIZE + 1),
        // TODO very sadly iterating over expected cause extra branches in the generated assembly
        //   and is significantly slower than just returning an error
        _ => {
            index += 1;
            for c in &expected {
                match data.get(index) {
                    Some(v) if v == c => index += 1,
                    Some(_) => return json_err!(ExpectedSomeIdent, index),
                    _ => break,
                }
            }
            json_err!(EofWhileParsingValue, index)
        }
    }
}
