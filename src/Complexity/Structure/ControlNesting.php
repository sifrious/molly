<?php

declare(strict_types=1);

namespace Sifrious\Molly\Complexity\Structure;

use UnexpectedValueException;

/**
 * Executable nesting of one function body, or of a file's top-level code: the deepest stack
 * of control-structure bodies (if, elseif, else, for, foreach, while, do, switch, try, catch,
 * finally) around any statement. Braced, alternative (endif) and single-statement bodies
 * count alike, and `else if` counts like `elseif`. Functions, closures and classes declared
 * inside are skipped here and measured as their own symbols. match arms, plain blocks,
 * declare and namespace blocks add no level. A token the walker does not expect throws, so
 * the caller reports the file as unsupported instead of measuring it wrongly.
 */
final class ControlNesting
{
    public const int MAX_STATEMENT_DEPTH = 256;

    private const string READING = 'measuring nesting';

    private const array IF_ENDS = [T_ELSEIF, T_ELSE, T_ENDIF];

    private const array DECLARATIONS = [T_FUNCTION, T_CLASS, T_INTERFACE, T_TRAIT, T_ENUM, T_ABSTRACT, T_FINAL, T_READONLY];

    private const array MISPLACED = [
        T_ELSE, T_ELSEIF, T_ENDIF, T_ENDWHILE, T_ENDFOR, T_ENDFOREACH, T_ENDSWITCH, T_ENDDECLARE,
        T_CATCH, T_FINALLY, T_CASE, T_DEFAULT, '}', ')', ']',
    ];

    private int $deepest = 0;

    private ?int $deepestLine = null;

    private int $statementDepth = 0;

    private function __construct(private readonly TokenStream $stream) {}

    /**
     * Measure the statements between token $start (inclusive) and $end (exclusive).
     *
     * @return array{depth: int, line: int|null} line is where the deepest structure starts
     *
     * @throws UnexpectedValueException
     */
    public static function measure(TokenStream $stream, int $start, int $end): array
    {
        $walker = new self($stream);
        $walker->statements($start, $end, 0, []);

        return ['depth' => $walker->deepest, 'line' => $walker->deepestLine];
    }

    /**
     * @param  list<int|string>  $stops  keywords that end an alternative-syntax body
     */
    private function statements(int $index, int $end, int $depth, array $stops): int
    {
        while ($index < $end && ! ($stops !== [] && $this->stream->is($index, $stops))) {
            $index = $this->statement($index, $end, $depth);
        }

        return $index;
    }

    private function statement(int $index, int $end, int $depth): int
    {
        if (++$this->statementDepth > self::MAX_STATEMENT_DEPTH) {
            throw new UnexpectedValueException('Statements nest deeper than '.self::MAX_STATEMENT_DEPTH.' levels.');
        }

        try {
            return $this->dispatch($index, $end, $depth);
        } finally {
            $this->statementDepth--;
        }
    }

    private function dispatch(int $index, int $end, int $depth): int
    {
        $stream = $this->stream;

        return match (true) {
            $stream->is($index, '{') => $this->block($index, $depth),
            $stream->is($index, T_IF) => $this->ifStatement($index, $end, $depth),
            $stream->is($index, [T_WHILE, T_FOR, T_FOREACH]) => $this->loop($index, $end, $depth),
            $stream->is($index, T_DO) => $this->doWhile($index, $end, $depth),
            $stream->is($index, T_SWITCH) => $this->switchStatement($index, $end, $depth),
            $stream->is($index, T_TRY) => $this->tryStatement($index, $depth),
            $stream->is($index, T_DECLARE) => $this->declareStatement($index, $end, $depth),
            $stream->is($index, T_NAMESPACE) => $this->namespaceStatement($index, $end, $depth),
            $stream->is($index, T_ATTRIBUTE) => $this->dispatch((int) $stream->closer($index) + 1, $end, $depth),
            $stream->is($index, self::DECLARATIONS) => $this->declaration($index, $end),
            $stream->is($index, T_STRING) && $stream->is($index + 1, ':') => $index + 2,
            $stream->is($index, T_HALT_COMPILER) => $end,
            $stream->is($index, [';', T_CLOSE_TAG, T_INLINE_HTML]) => $index + 1,
            $stream->is($index, self::MISPLACED) => throw $this->stream->unexpected($index, self::READING),
            default => $this->expression($index, $end),
        };
    }

    /**
     * The body of a control structure whose keyword is at $keyword: a braced block, an
     * alternative-syntax run of statements ending at one of $stops, or one statement.
     *
     * @param  list<int|string>  $stops
     */
    private function body(int $keyword, int $index, int $end, int $depth, array $stops): int
    {
        $this->reach($depth, $keyword);

        if ($this->stream->is($index, '{')) {
            return $this->block($index, $depth);
        }

        if ($stops !== [] && $this->stream->is($index, ':')) {
            return $this->statements($index + 1, $end, $depth, $stops);
        }

        return $this->statement($index, $end, $depth);
    }

    private function reach(int $depth, int $keyword): void
    {
        if ($depth > $this->deepest) {
            $this->deepest = $depth;
            $this->deepestLine = $this->stream->line($keyword);
        }
    }

    private function block(int $index, int $depth): int
    {
        $closer = $this->stream->requireCloser($index, self::READING);
        $this->statements($index + 1, $closer, $depth, []);

        return $closer + 1;
    }

    private function ifStatement(int $index, int $end, int $depth): int
    {
        $start = $this->stream->afterParentheses($index + 1, self::READING);
        $alternative = $this->stream->is($start, ':');
        $next = $this->body($index, $start, $end, $depth + 1, self::IF_ENDS);

        while ($this->stream->is($next, T_ELSEIF)) {
            $start = $this->stream->afterParentheses($next + 1, self::READING);
            if ($this->stream->is($start, ':') !== $alternative) {
                return $next;
            }
            $next = $this->body($next, $start, $end, $depth + 1, self::IF_ENDS);
        }

        if ($this->stream->is($next, T_ELSE) && $this->stream->is($next + 1, ':') === $alternative) {
            $next = ! $alternative && $this->stream->is($next + 1, T_IF)
                ? $this->statement($next + 1, $end, $depth)
                : $this->body($next, $next + 1, $end, $depth + 1, self::IF_ENDS);
        }

        return $alternative ? $this->closing($next, T_ENDIF) : $next;
    }

    private function loop(int $index, int $end, int $depth): int
    {
        $stop = match (true) {
            $this->stream->is($index, T_WHILE) => T_ENDWHILE,
            $this->stream->is($index, T_FOR) => T_ENDFOR,
            default => T_ENDFOREACH,
        };
        $start = $this->stream->afterParentheses($index + 1, self::READING);
        $next = $this->body($index, $start, $end, $depth + 1, [$stop]);

        return $this->stream->is($start, ':') ? $this->closing($next, $stop) : $next;
    }

    private function doWhile(int $index, int $end, int $depth): int
    {
        $next = $this->body($index, $index + 1, $end, $depth + 1, []);
        if (! $this->stream->is($next, T_WHILE)) {
            throw $this->stream->unexpected($next, self::READING);
        }

        return $this->terminator($this->stream->afterParentheses($next + 1, self::READING));
    }

    private function switchStatement(int $index, int $end, int $depth): int
    {
        $start = $this->stream->afterParentheses($index + 1, self::READING);
        $this->reach($depth + 1, $index);

        if ($this->stream->is($start, '{')) {
            $closer = $this->stream->requireCloser($start, self::READING);
            $this->cases($start + 1, $closer, $depth + 1, []);

            return $closer + 1;
        }

        if (! $this->stream->is($start, ':')) {
            throw $this->stream->unexpected($start, self::READING);
        }

        return $this->closing($this->cases($start + 1, $end, $depth + 1, [T_ENDSWITCH]), T_ENDSWITCH);
    }

    /**
     * @param  list<int|string>  $stops
     */
    private function cases(int $index, int $end, int $depth, array $stops): int
    {
        while ($index < $end && ! ($stops !== [] && $this->stream->is($index, $stops))) {
            $index = match (true) {
                $this->stream->is($index, T_CASE) => $this->caseLabel($index + 1, $end),
                $this->stream->is($index, T_DEFAULT) && $this->stream->is($index + 1, [':', ';']) => $index + 2,
                default => $this->statement($index, $end, $depth),
            };
        }

        return $index;
    }

    /**
     * Skip a case expression to the ':' or ';' that ends the label. A ':' that closes a
     * ternary inside the expression is not the end.
     */
    private function caseLabel(int $index, int $end): int
    {
        $ternaries = 0;
        for (; $index < $end; $index++) {
            if (($closer = $this->stream->closer($index)) !== null) {
                $index = $closer;
            } elseif ($this->stream->is($index, '?')) {
                $ternaries++;
            } elseif ($this->stream->is($index, ':') && $ternaries > 0) {
                $ternaries--;
            } elseif ($this->stream->is($index, [':', ';'])) {
                return $index + 1;
            }
        }

        throw $this->stream->unexpected($index, self::READING);
    }

    private function tryStatement(int $index, int $depth): int
    {
        $next = $this->guarded($index, $index + 1, $depth);
        while ($this->stream->is($next, T_CATCH)) {
            $next = $this->guarded($next, $this->stream->afterParentheses($next + 1, self::READING), $depth);
        }

        return $this->stream->is($next, T_FINALLY) ? $this->guarded($next, $next + 1, $depth) : $next;
    }

    private function guarded(int $keyword, int $brace, int $depth): int
    {
        if (! $this->stream->is($brace, '{')) {
            throw $this->stream->unexpected($brace, self::READING);
        }

        $this->reach($depth + 1, $keyword);

        return $this->block($brace, $depth + 1);
    }

    private function declareStatement(int $index, int $end, int $depth): int
    {
        $start = $this->stream->afterParentheses($index + 1, self::READING);
        if ($this->stream->is($start, ':')) {
            return $this->closing($this->statements($start + 1, $end, $depth, [T_ENDDECLARE]), T_ENDDECLARE);
        }

        return $this->statement($start, $end, $depth);
    }

    private function namespaceStatement(int $index, int $end, int $depth): int
    {
        for ($next = $index + 1; $next < $end; $next++) {
            if ($this->stream->is($next, '{')) {
                return $this->block($next, $depth);
            }
            if ($this->stream->is($next, [';', T_CLOSE_TAG])) {
                return $next + 1;
            }
        }

        return $end;
    }

    /**
     * Skip a function or class-like declaration: everything to the end of its body, or to
     * the ';' of a function without one.
     */
    private function declaration(int $index, int $end): int
    {
        for (; $index < $end; $index++) {
            if ($this->stream->is($index, '{')) {
                return $this->stream->requireCloser($index, self::READING) + 1;
            }
            if ($this->stream->is($index, ';')) {
                return $index + 1;
            }
            $index = $this->stream->closer($index) ?? $index;
        }

        return $end;
    }

    /**
     * Skip an expression statement to its ';' or closing tag. Closures, match blocks and
     * anonymous classes inside it are skipped whole through their brackets.
     */
    private function expression(int $index, int $end): int
    {
        for (; $index < $end; $index++) {
            if (($closer = $this->stream->closer($index)) !== null) {
                $index = $closer;
            } elseif ($this->stream->is($index, [';', T_CLOSE_TAG])) {
                return $index + 1;
            }
        }

        return $end;
    }

    private function closing(int $index, int $keyword): int
    {
        if (! $this->stream->is($index, $keyword)) {
            throw $this->stream->unexpected($index, self::READING);
        }

        return $this->terminator($index + 1);
    }

    private function terminator(int $index): int
    {
        if (! $this->stream->is($index, [';', T_CLOSE_TAG])) {
            throw $this->stream->unexpected($index, self::READING);
        }

        return $index + 1;
    }
}
