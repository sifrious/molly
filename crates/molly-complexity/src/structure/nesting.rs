//! `ControlNesting.php`: the deepest stack of control-structure bodies in one function body,
//! or in a file's top-level code.

use super::lexer::{self, Kind};
use super::stream::{Failure, TokenStream};

pub const MAX_STATEMENT_DEPTH: usize = 256;

const READING: &str = "measuring nesting";

const IF_ENDS: [Kind; 3] = [lexer::T_ELSEIF, lexer::T_ELSE, lexer::T_ENDIF];

const DECLARATIONS: [Kind; 8] = [
    lexer::T_FUNCTION,
    lexer::T_CLASS,
    lexer::T_INTERFACE,
    lexer::T_TRAIT,
    lexer::T_ENUM,
    lexer::T_ABSTRACT,
    lexer::T_FINAL,
    lexer::T_READONLY,
];

const MISPLACED: [Kind; 15] = [
    lexer::T_ELSE,
    lexer::T_ELSEIF,
    lexer::T_ENDIF,
    lexer::T_ENDWHILE,
    lexer::T_ENDFOR,
    lexer::T_ENDFOREACH,
    lexer::T_ENDSWITCH,
    lexer::T_ENDDECLARE,
    lexer::T_CATCH,
    lexer::T_FINALLY,
    lexer::T_CASE,
    lexer::T_DEFAULT,
    Kind::Char(b'}'),
    Kind::Char(b')'),
    Kind::Char(b']'),
];

const SEMICOLON_OR_CLOSE: [Kind; 2] = [Kind::Char(b';'), lexer::T_CLOSE_TAG];

/// The deepest level and the line of the keyword that opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Depth {
    pub depth: usize,
    pub line: Option<usize>,
}

struct Walker<'s, 'a> {
    stream: &'s TokenStream<'a>,
    deepest: usize,
    deepest_line: Option<usize>,
    statement_depth: usize,
}

/// Measure the statements between token `start` (inclusive) and `end` (exclusive).
pub fn measure(stream: &TokenStream<'_>, start: usize, end: usize) -> Result<Depth, Failure> {
    let mut walker = Walker {
        stream,
        deepest: 0,
        deepest_line: None,
        statement_depth: 0,
    };
    walker.statements(start, end, 0, &[])?;

    Ok(Depth {
        depth: walker.deepest,
        line: walker.deepest_line,
    })
}

impl Walker<'_, '_> {
    fn statements(
        &mut self,
        mut index: usize,
        end: usize,
        depth: usize,
        stops: &[Kind],
    ) -> Result<usize, Failure> {
        while index < end && !(!stops.is_empty() && self.stream.is(index, stops)) {
            index = self.statement(index, end, depth)?;
        }

        Ok(index)
    }

    fn statement(&mut self, index: usize, end: usize, depth: usize) -> Result<usize, Failure> {
        self.statement_depth += 1;
        if self.statement_depth > MAX_STATEMENT_DEPTH {
            self.statement_depth -= 1;
            return Err(Failure::Unexpected(format!(
                "Statements nest deeper than {MAX_STATEMENT_DEPTH} levels."
            )));
        }
        let result = self.dispatch(index, end, depth);
        self.statement_depth -= 1;

        result
    }

    fn dispatch(&mut self, index: usize, end: usize, depth: usize) -> Result<usize, Failure> {
        let stream = self.stream;

        if stream.is_char(index, b'{') {
            self.block(index, depth)
        } else if stream.is(index, &[lexer::T_IF]) {
            self.if_statement(index, end, depth)
        } else if stream.is(index, &[lexer::T_WHILE, lexer::T_FOR, lexer::T_FOREACH]) {
            self.loop_statement(index, end, depth)
        } else if stream.is(index, &[lexer::T_DO]) {
            self.do_while(index, end, depth)
        } else if stream.is(index, &[lexer::T_SWITCH]) {
            self.switch_statement(index, end, depth)
        } else if stream.is(index, &[lexer::T_TRY]) {
            self.try_statement(index, depth)
        } else if stream.is(index, &[lexer::T_DECLARE]) {
            self.declare_statement(index, end, depth)
        } else if stream.is(index, &[lexer::T_NAMESPACE]) {
            self.namespace_statement(index, end, depth)
        } else if stream.is(index, &[lexer::T_ATTRIBUTE]) {
            // (int) $stream->closer($index) + 1: a missing closer reads as 0.
            self.dispatch(stream.closer(index).unwrap_or(0) + 1, end, depth)
        } else if stream.is(index, &DECLARATIONS) {
            self.declaration(index, end)
        } else if stream.is(index, &[lexer::T_STRING]) && stream.is_char(index + 1, b':') {
            Ok(index + 2)
        } else if stream.is(index, &[lexer::T_HALT_COMPILER]) {
            Ok(end)
        } else if stream.is(
            index,
            &[Kind::Char(b';'), lexer::T_CLOSE_TAG, lexer::T_INLINE_HTML],
        ) {
            Ok(index + 1)
        } else if stream.is(index, &MISPLACED) {
            Err(stream.unexpected(index, READING))
        } else {
            Ok(self.expression(index, end))
        }
    }

    fn body(
        &mut self,
        keyword: usize,
        index: usize,
        end: usize,
        depth: usize,
        stops: &[Kind],
    ) -> Result<usize, Failure> {
        self.reach(depth, keyword);

        if self.stream.is_char(index, b'{') {
            return self.block(index, depth);
        }

        if !stops.is_empty() && self.stream.is_char(index, b':') {
            return self.statements(index + 1, end, depth, stops);
        }

        self.statement(index, end, depth)
    }

    fn reach(&mut self, depth: usize, keyword: usize) {
        if depth > self.deepest {
            self.deepest = depth;
            self.deepest_line = Some(self.stream.line(keyword));
        }
    }

    fn block(&mut self, index: usize, depth: usize) -> Result<usize, Failure> {
        let closer = self.stream.require_closer(index, READING)?;
        self.statements(index + 1, closer, depth, &[])?;

        Ok(closer + 1)
    }

    fn if_statement(&mut self, index: usize, end: usize, depth: usize) -> Result<usize, Failure> {
        let start = self.stream.after_parentheses(index + 1, READING)?;
        let alternative = self.stream.is_char(start, b':');
        let mut next = self.body(index, start, end, depth + 1, &IF_ENDS)?;

        while self.stream.is(next, &[lexer::T_ELSEIF]) {
            let start = self.stream.after_parentheses(next + 1, READING)?;
            if self.stream.is_char(start, b':') != alternative {
                return Ok(next);
            }
            next = self.body(next, start, end, depth + 1, &IF_ENDS)?;
        }

        if self.stream.is(next, &[lexer::T_ELSE])
            && self.stream.is_char(next + 1, b':') == alternative
        {
            next = if !alternative && self.stream.is(next + 1, &[lexer::T_IF]) {
                self.statement(next + 1, end, depth)?
            } else {
                self.body(next, next + 1, end, depth + 1, &IF_ENDS)?
            };
        }

        if alternative {
            self.closing(next, lexer::T_ENDIF)
        } else {
            Ok(next)
        }
    }

    fn loop_statement(&mut self, index: usize, end: usize, depth: usize) -> Result<usize, Failure> {
        let stop = if self.stream.is(index, &[lexer::T_WHILE]) {
            lexer::T_ENDWHILE
        } else if self.stream.is(index, &[lexer::T_FOR]) {
            lexer::T_ENDFOR
        } else {
            lexer::T_ENDFOREACH
        };
        let start = self.stream.after_parentheses(index + 1, READING)?;
        let next = self.body(index, start, end, depth + 1, &[stop])?;

        if self.stream.is_char(start, b':') {
            self.closing(next, stop)
        } else {
            Ok(next)
        }
    }

    fn do_while(&mut self, index: usize, end: usize, depth: usize) -> Result<usize, Failure> {
        let next = self.body(index, index + 1, end, depth + 1, &[])?;
        if !self.stream.is(next, &[lexer::T_WHILE]) {
            return Err(self.stream.unexpected(next, READING));
        }

        self.terminator(self.stream.after_parentheses(next + 1, READING)?)
    }

    fn switch_statement(
        &mut self,
        index: usize,
        end: usize,
        depth: usize,
    ) -> Result<usize, Failure> {
        let start = self.stream.after_parentheses(index + 1, READING)?;
        self.reach(depth + 1, index);

        if self.stream.is_char(start, b'{') {
            let closer = self.stream.require_closer(start, READING)?;
            self.cases(start + 1, closer, depth + 1, &[])?;

            return Ok(closer + 1);
        }

        if !self.stream.is_char(start, b':') {
            return Err(self.stream.unexpected(start, READING));
        }

        let next = self.cases(start + 1, end, depth + 1, &[lexer::T_ENDSWITCH])?;
        self.closing(next, lexer::T_ENDSWITCH)
    }

    fn cases(
        &mut self,
        mut index: usize,
        end: usize,
        depth: usize,
        stops: &[Kind],
    ) -> Result<usize, Failure> {
        while index < end && !(!stops.is_empty() && self.stream.is(index, stops)) {
            index = if self.stream.is(index, &[lexer::T_CASE]) {
                self.case_label(index + 1, end)?
            } else if self.stream.is(index, &[lexer::T_DEFAULT])
                && self
                    .stream
                    .is(index + 1, &[Kind::Char(b':'), Kind::Char(b';')])
            {
                index + 2
            } else {
                self.statement(index, end, depth)?
            };
        }

        Ok(index)
    }

    fn case_label(&self, mut index: usize, end: usize) -> Result<usize, Failure> {
        let mut ternaries = 0;
        while index < end {
            if let Some(closer) = self.stream.closer(index) {
                index = closer;
            } else if self.stream.is_char(index, b'?') {
                ternaries += 1;
            } else if self.stream.is_char(index, b':') && ternaries > 0 {
                ternaries -= 1;
            } else if self.stream.is(index, &[Kind::Char(b':'), Kind::Char(b';')]) {
                return Ok(index + 1);
            }
            index += 1;
        }

        Err(self.stream.unexpected(index, READING))
    }

    fn try_statement(&mut self, index: usize, depth: usize) -> Result<usize, Failure> {
        let mut next = self.guarded(index, index + 1, depth)?;
        while self.stream.is(next, &[lexer::T_CATCH]) {
            let brace = self.stream.after_parentheses(next + 1, READING)?;
            next = self.guarded(next, brace, depth)?;
        }

        if self.stream.is(next, &[lexer::T_FINALLY]) {
            self.guarded(next, next + 1, depth)
        } else {
            Ok(next)
        }
    }

    fn guarded(&mut self, keyword: usize, brace: usize, depth: usize) -> Result<usize, Failure> {
        if !self.stream.is_char(brace, b'{') {
            return Err(self.stream.unexpected(brace, READING));
        }

        self.reach(depth + 1, keyword);

        self.block(brace, depth + 1)
    }

    fn declare_statement(
        &mut self,
        index: usize,
        end: usize,
        depth: usize,
    ) -> Result<usize, Failure> {
        let start = self.stream.after_parentheses(index + 1, READING)?;
        if self.stream.is_char(start, b':') {
            let next = self.statements(start + 1, end, depth, &[lexer::T_ENDDECLARE])?;
            return self.closing(next, lexer::T_ENDDECLARE);
        }

        self.statement(start, end, depth)
    }

    fn namespace_statement(
        &mut self,
        index: usize,
        end: usize,
        depth: usize,
    ) -> Result<usize, Failure> {
        for next in index + 1..end {
            if self.stream.is_char(next, b'{') {
                return self.block(next, depth);
            }
            if self.stream.is(next, &SEMICOLON_OR_CLOSE) {
                return Ok(next + 1);
            }
        }

        Ok(end)
    }

    fn declaration(&self, mut index: usize, end: usize) -> Result<usize, Failure> {
        while index < end {
            if self.stream.is_char(index, b'{') {
                return Ok(self.stream.require_closer(index, READING)? + 1);
            }
            if self.stream.is_char(index, b';') {
                return Ok(index + 1);
            }
            index = self.stream.closer(index).unwrap_or(index) + 1;
        }

        Ok(end)
    }

    fn expression(&self, mut index: usize, end: usize) -> usize {
        while index < end {
            if let Some(closer) = self.stream.closer(index) {
                index = closer;
            } else if self.stream.is(index, &SEMICOLON_OR_CLOSE) {
                return index + 1;
            }
            index += 1;
        }

        end
    }

    fn closing(&self, index: usize, keyword: Kind) -> Result<usize, Failure> {
        if !self.stream.is(index, &[keyword]) {
            return Err(self.stream.unexpected(index, READING));
        }

        self.terminator(index + 1)
    }

    fn terminator(&self, index: usize) -> Result<usize, Failure> {
        if !self.stream.is(index, &SEMICOLON_OR_CLOSE) {
            return Err(self.stream.unexpected(index, READING));
        }

        Ok(index + 1)
    }
}
