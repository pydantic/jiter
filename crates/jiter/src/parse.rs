use std::fmt;
use std::marker::PhantomData;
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

/// How whitespace between tokens is skipped, [`Json`] or [`Jsonc`].
pub trait Whitespace: fmt::Debug + Clone {
    /// Skip whitespace from `index`, returning the next byte.
    fn eat_whitespace(data: &[u8], index: &mut usize) -> Option<u8>;
}

/// Strict JSON, the default.
#[derive(Debug, Clone, Copy, Default)]
pub struct Json;

/// JSON with `// line` and `/* block */` comments.
#[derive(Debug, Clone, Copy, Default)]
pub struct Jsonc;

impl Whitespace for Json {
    #[inline(always)]
    fn eat_whitespace(data: &[u8], index: &mut usize) -> Option<u8> {
        let mut next = *data.get(*index)?;
        // every byte that can start a token is above a space, and whitespace is not
        if next <= b' ' {
            if next == b' '
                // mutants-equivalent: `+ with *` the run is then skipped by `skip_whitespace`
                && let Some(&after) = data.get(*index + 1)
                && after > b' '
            {
                *index += 1;
                return Some(after);
            }
            *index = skip_whitespace(data, *index);
            next = *data.get(*index)?;
        }
        Some(next)
    }
}

impl Whitespace for Jsonc {
    #[inline(always)]
    fn eat_whitespace(data: &[u8], index: &mut usize) -> Option<u8> {
        loop {
            match Json::eat_whitespace(data, index)? {
                // `/` can't start a value, so if it's not a comment the caller errors on it
                // mutants-timeout: `with true` a slash that does not start a comment is never moved past
                b'/' if skip_comment(data, index) => {}
                next => return Some(next),
            }
        }
    }
}

/// Skip the comment starting at `index`, false if it's not a terminated comment.
#[cold]
#[inline(never)]
fn skip_comment(data: &[u8], index: &mut usize) -> bool {
    // mutants-timeout: `with true` a slash that does not start a comment is never moved past
    let start = *index + 2;
    match data.get(*index + 1) {
        Some(b'/') => {
            *index = match data[start..].iter().position(|&b| matches!(b, b'\r' | b'\n')) {
                Some(offset) => start + offset,
                None => data.len(),
            };
            true
        }
        Some(b'*') => {
            let mut i = start;
            while let Some(offset) = data.get(i..).and_then(|rest| rest.iter().position(|&b| b == b'*')) {
                // mutants-timeout: `+ with *`, `+ with -` the scan stops moving at a star
                i += offset + 1;
                if data.get(i) == Some(&b'/') {
                    *index = i + 1;
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Parser<'j, W: Whitespace = Json> {
    data: &'j [u8],
    pub index: usize,
    _whitespace: PhantomData<W>,
}

impl<'j, W: Whitespace> Parser<'j, W> {
    pub fn new(data: &'j [u8]) -> Self {
        Self {
            data,
            index: 0,
            _whitespace: PhantomData,
        }
    }

    pub fn into_whitespace<W2: Whitespace>(self) -> Parser<'j, W2> {
        Parser {
            data: self.data,
            index: self.index,
            _whitespace: PhantomData,
        }
    }

    #[allow(dead_code)]
    pub fn slice(&self, range: Range<usize>) -> Option<&[u8]> {
        self.data.get(range)
    }

    /// Move to the end of the input, so that nothing more is read.
    pub fn skip_to_end(&mut self) {
        self.index = self.data.len();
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
    #[inline]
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

    #[inline(always)]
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

    #[inline(always)]
    fn eat_whitespace(&mut self) -> Option<u8> {
        W::eat_whitespace(self.data, &mut self.index)
    }
}

/// The index of the first byte from `index` on that is not whitespace, or `data.len()`. Runs of
/// spaces, which is what indentation is, are skipped eight bytes at a time.
///
/// Out of line so that the many callers `eat_whitespace` is inlined into stay small.
#[inline(never)]
fn skip_whitespace(data: &[u8], mut index: usize) -> usize {
    // mutants-timeout: `with 1` the parser never finishes
    const SPACES: u64 = u64::from_le_bytes([b' '; 8]);

    while let Some(b' ' | b'\r' | b'\t' | b'\n') = data.get(index) {
        // mutants-timeout: `+= with *=` the parser never finishes
        index += 1;
        while let Some(chunk) = data.get(index..index + 8) {
            // mutants-equivalent: `^ with |` the spaces are then skipped a byte at a time
            let not_spaces = u64::from_le_bytes(chunk.try_into().unwrap()) ^ SPACES;
            if not_spaces != 0 {
                // mutants-timeout: `+= with -=`, `+= with *=` the parser never finishes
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
