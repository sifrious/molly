<?php

declare(strict_types=1);

namespace Sifrious\Molly\Complexity\Structure;

use ParseError;
use UnexpectedValueException;

/**
 * Structural measurements of one PHP source, read with PHP's own tokenizer and never
 * executed: physical and logical lines, the span and executable nesting of every function,
 * method, closure and arrow function, and the normalized code lines duplicate detection
 * compares. Definitions are frozen in docs/structure-evidence.md.
 *
 * @phpstan-type FunctionMeasure array{symbol: string, kind: 'function'|'method'|'closure'|'arrow_function', start: int, end: int, lines: int, nesting: int|null, nesting_line: int|null}
 * @phpstan-type CodeLine array{line: int, text: string}
 * @phpstan-type Measured array{status: 'measured', physical_lines: int, logical_lines: int, functions: list<FunctionMeasure>, main_nesting: int, main_nesting_line: int|null, code_lines: list<CodeLine>, gaps: list<string>, warnings: list<string>}
 * @phpstan-type Unmeasured array{status: 'malformed'|'unsupported', physical_lines: int, reason: string}
 */
final class PhpStructure
{
    /** Lines starting with these keywords are imports and declarations, never compared as duplicates. */
    private const array PREAMBLE = [T_USE, T_NAMESPACE, T_DECLARE];

    /**
     * @return Measured|Unmeasured
     */
    public function measure(string $source): array
    {
        $physical = self::physicalLines($source);

        try {
            $stream = TokenStream::parse($source);
            $scopes = (new Scopes($stream))->all();
            $main = ControlNesting::measure($stream, 0, $stream->count());

            return [
                'status' => 'measured',
                'physical_lines' => $physical,
                'logical_lines' => $this->logicalLines($stream),
                'functions' => $this->functions($stream, $scopes),
                'main_nesting' => $main['depth'],
                'main_nesting_line' => $main['line'],
                'code_lines' => $this->codeLines($stream),
                'gaps' => $this->gaps($stream, $scopes),
                'warnings' => $stream->warnings,
            ];
        } catch (ParseError $exception) {
            // PHP's parser reports a too-deep stack as "memory exhausted": the code may be valid.
            $status = $exception->getMessage() === 'memory exhausted' ? 'unsupported' : 'malformed';

            return ['status' => $status, 'physical_lines' => $physical, 'reason' => sprintf('Line %d: %s', $exception->getLine(), $exception->getMessage())];
        } catch (UnexpectedValueException $exception) {
            return ['status' => 'unsupported', 'physical_lines' => $physical, 'reason' => $exception->getMessage()];
        }
    }

    /**
     * Physical lines: line terminators (CRLF, CR or LF), plus one for a last line without a
     * terminator. An empty source has none. This is `wc -l`, plus one for an unterminated last line.
     */
    public static function physicalLines(string $source): int
    {
        if ($source === '') {
            return 0;
        }

        $breaks = (int) preg_match_all('/\r\n|\r|\n/', $source);

        return $breaks + (preg_match('/(?:\r\n|\r|\n)\z/', $source) === 1 ? 0 : 1);
    }

    /**
     * Logical lines: lines carrying at least one non-whitespace character of a token other
     * than whitespace, a comment or a doc comment. Strings and heredocs count on every line
     * they cover; the open tag and inline HTML count as code.
     */
    private function logicalLines(TokenStream $stream): int
    {
        $lines = [];

        foreach ($stream->all as $token) {
            if ($token->is([T_WHITESPACE, T_COMMENT, T_DOC_COMMENT])) {
                continue;
            }

            foreach ((array) preg_split('/\r\n|\r|\n/', $token->text) as $offset => $segment) {
                if (trim((string) $segment) !== '') {
                    $lines[$token->line + $offset] = true;
                }
            }
        }

        return count($lines);
    }

    /**
     * @param  list<array{kind: string, keyword: int, close: int, open: int, symbol: string, function: string|null}>  $scopes
     * @return list<FunctionMeasure>
     */
    private function functions(TokenStream $stream, array $scopes): array
    {
        $functions = [];

        foreach ($scopes as $scope) {
            if ($scope['function'] === null) {
                continue;
            }

            $nesting = $scope['function'] === 'arrow_function'
                ? null
                : ControlNesting::measure($stream, $scope['open'] + 1, $scope['close']);
            $start = $stream->line($scope['keyword']);
            $end = $this->lastLine($stream, $scope['close']);

            $functions[] = [
                'symbol' => $scope['symbol'],
                'kind' => $scope['function'],
                'start' => $start,
                'end' => $end,
                'lines' => $end - $start + 1,
                'nesting' => $nesting['depth'] ?? null,
                'nesting_line' => $nesting['line'] ?? null,
            ];
        }

        return $functions;
    }

    /**
     * The last line a token covers: a heredoc or multi-line string ends below its first line.
     */
    private function lastLine(TokenStream $stream, int $index): int
    {
        $token = $stream->tokens[$index];

        return $token->line + (int) preg_match_all('/\r\n|\r|\n/', $token->text);
    }

    /**
     * Each line's significant tokens, joined by one space, keyed by the line the first starts
     * on. Whitespace and comments are dropped, so reformatting and comments do not hide a copy.
     * Every line of an import, trait use, namespace or declare statement that starts a line
     * is left out, through its ';' (or the '{' opening a namespace or declare block).
     *
     * @return list<CodeLine>
     */
    private function codeLines(TokenStream $stream): array
    {
        $lines = [];
        $skipped = [];
        $ends = null;

        foreach ($stream->tokens as $index => $token) {
            if ($ends === null && ! isset($lines[$token->line]) && $this->startsPreamble($stream, $index)) {
                $ends = $token->is(T_USE) ? [';'] : [';', '{'];
            }
            if ($ends !== null) {
                $skipped[$token->line] = true;
                $ends = TokenStream::matches($token, $ends) ? null : $ends;

                continue;
            }
            if (! isset($skipped[$token->line])) {
                $lines[$token->line][] = $token->text;
            }
        }

        ksort($lines);
        $codeLines = [];
        foreach ($lines as $line => $texts) {
            $codeLines[] = ['line' => $line, 'text' => implode(' ', $texts)];
        }

        return $codeLines;
    }

    /**
     * A closure's `use (...)` clause is code, not an import.
     */
    private function startsPreamble(TokenStream $stream, int $index): bool
    {
        return $stream->is($index, self::PREAMBLE) && ! ($stream->is($index, T_USE) && $stream->is($index + 1, '('));
    }

    /**
     * Constructs whose code this measurement does not cover.
     *
     * @param  list<array{kind: string, keyword: int, close: int, open: int, symbol: string, function: string|null}>  $scopes
     * @return list<string>
     */
    private function gaps(TokenStream $stream, array $scopes): array
    {
        foreach ($scopes as $scope) {
            if ($scope['kind'] !== 'class') {
                continue;
            }

            for ($index = $scope['open'] + 1; $index < $scope['close']; $index++) {
                if ($stream->is($index, T_VARIABLE) && $stream->is($index + 1, '{')) {
                    return ['Property hook bodies are not measured for length or nesting.'];
                }
                $index = $stream->closer($index) ?? $index;
            }
        }

        return [];
    }
}
