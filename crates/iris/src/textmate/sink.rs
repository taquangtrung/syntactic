//! Where a line's tokens go as they are made: a [`TokenSink`], fed by an
//! [`Emitter`] that holds back each token until the next, so the token of
//! the line feed searches see is dropped and the last token ends at the
//! line's end.

use super::scope::Scopes;
use super::tokenizer::Token;

// ========================================================================
// Traits
// ========================================================================

/// Takes a line's tokens as the tokenizer makes them: in order, covering
/// the line, each nonempty but for the one token of an empty line.
///
/// `Vec<Token>` is one; implement it to handle tokens without collecting
/// them, as a highlighter painting runs straight from their scopes would.
pub trait TokenSink {
    /// Takes the line's next token.
    fn token(&mut self, token: Token);
}

impl TokenSink for Vec<Token> {
    fn token(&mut self, token: Token) {
        self.push(token);
    }
}

// ========================================================================
// Data Structures
// ========================================================================

/// Feeds a sink the tokens of one line.
pub(crate) struct Emitter<'s> {
    /// Where the tokens go; `None` when only the line's state is wanted.
    sink: Option<&'s mut dyn TokenSink>,
    /// The line's length, without the line feed searched after it.
    line_len: usize,
    /// Where the last token made ends.
    last_end: usize,
    /// The last token made, held back until the next.
    held: Option<Token>,
    /// Whether any token reached the sink.
    emitted: bool,
}

// ========================================================================
// Emitter Implementations
// ========================================================================

impl<'s> Emitter<'s> {
    /// An emitter for a line of `line_len` bytes, into `sink`.
    pub(crate) fn new(sink: Option<&'s mut dyn TokenSink>, line_len: usize) -> Self {
        Self {
            sink,
            line_len,
            last_end: 0,
            held: None,
            emitted: false,
        }
    }

    /// Whether tokens are wanted at all: a line tokenized for its state
    /// alone need not scope a match's groups.
    pub(crate) fn wants_tokens(&self) -> bool {
        self.sink.is_some()
    }

    /// Ends the current token at `end` in `scopes`, unless it already
    /// reaches that far.
    pub(crate) fn produce(&mut self, scopes: &Scopes, end: usize) {
        if self.last_end >= end || self.sink.is_none() {
            return;
        }
        let token = Token {
            start: self.last_end,
            end,
            scopes: scopes.clone(),
        };
        self.last_end = end;
        if let Some(held) = self.held.replace(token) {
            self.emit(held);
        }
    }

    /// Ends the line: the held token goes out unless it is the line feed's
    /// alone, and a line that gave no token gets one, in `scopes`.
    pub(crate) fn finish(mut self, scopes: &Scopes) {
        if let Some(held) = self.held.take()
            && held.start < self.line_len
        {
            self.emit(held);
        }
        if !self.emitted && self.sink.is_some() {
            let whole = Token {
                start: 0,
                end: self.line_len,
                scopes: scopes.clone(),
            };
            self.emit(whole);
        }
    }

    /// Sends `token` to the sink, ending it at the line's end at most.
    fn emit(&mut self, mut token: Token) {
        token.end = token.end.min(self.line_len);
        if let Some(sink) = self.sink.as_deref_mut() {
            sink.token(token);
            self.emitted = true;
        }
    }
}
