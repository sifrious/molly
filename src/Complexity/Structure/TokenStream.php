<?php

declare(strict_types=1);

namespace Sifrious\Molly\Complexity\Structure;

use ParseError;
use PhpToken;
use UnexpectedValueException;

/**
 * One PHP source as PHP's own tokenizer reads it. TOKEN_PARSE runs PHP's parser over the
 * source to reject invalid syntax and to read keywords in name positions as names; nothing
 * is compiled, included or executed. Whitespace, comments, doc comments and the open tag
 * are dropped from $tokens, so strings, heredocs and attributes can never pass for structure.
 */
final readonly class TokenStream
{
    /**
     * @param  list<PhpToken>  $all  every token, for line counting
     * @param  list<PhpToken>  $tokens  significant tokens
     * @param  array<int, int>  $pairs  index of each bracket's partner in $tokens, both ways
     * @param  list<string>  $warnings  the last warning PHP's lexer raised, if any
     */
    private function __construct(
        public array $all,
        public array $tokens,
        public array $pairs,
        public array $warnings,
    ) {}

    /**
     * @throws ParseError when PHP cannot parse the source
     * @throws UnexpectedValueException when brackets do not balance
     */
    public static function parse(string $source): self
    {
        error_clear_last();
        // The lexer reports problems such as an octal escape overflow as compile warnings,
        // which no error handler can catch. Silence them and keep the message as evidence.
        $all = @PhpToken::tokenize($source, TOKEN_PARSE);
        $last = error_get_last();
        error_clear_last();

        $tokens = array_values(array_filter($all, fn (PhpToken $token): bool => ! $token->isIgnorable()));

        return new self(
            $all,
            $tokens,
            self::pairs($tokens),
            $last === null ? [] : [sprintf('Line %d: %s', $last['line'], $last['message'])],
        );
    }

    public function count(): int
    {
        return count($this->tokens);
    }

    /**
     * @param  int|string|list<int|string>  $kind  a token id, a single character, or a list of either
     */
    public function is(int $index, int|string|array $kind): bool
    {
        return isset($this->tokens[$index]) && self::matches($this->tokens[$index], $kind);
    }

    /**
     * Single characters are compared by token id, never by text: PhpToken::is('[') would also
     * accept a string fragment such as the "[" in "{$key}[{$index}]".
     *
     * @param  int|string|list<int|string>  $kind
     */
    public static function matches(PhpToken $token, int|string|array $kind): bool
    {
        foreach ((array) $kind as $one) {
            if ($token->id === (is_string($one) ? ord($one) : $one)) {
                return true;
            }
        }

        return false;
    }

    public function line(int $index): int
    {
        return $this->tokens[$index]->line;
    }

    /**
     * The index of the bracket closing the one at $index, or null when $index does not open one.
     */
    public function closer(int $index): ?int
    {
        $partner = $this->pairs[$index] ?? null;

        return $partner !== null && $partner > $index ? $partner : null;
    }

    /**
     * The index after the parentheses opening at $index.
     *
     * @throws UnexpectedValueException when no '(' is there
     */
    public function afterParentheses(int $index, string $reading): int
    {
        if (! $this->is($index, '(')) {
            throw $this->unexpected($index, $reading);
        }

        return $this->requireCloser($index, $reading) + 1;
    }

    /**
     * @throws UnexpectedValueException when $index does not open a bracket
     */
    public function requireCloser(int $index, string $reading): int
    {
        return $this->closer($index) ?? throw $this->unexpected($index, $reading);
    }

    public function unexpected(int $index, string $reading): UnexpectedValueException
    {
        $token = $this->tokens[$index] ?? null;

        return new UnexpectedValueException($token === null
            ? 'Unexpected end of file while '.$reading.'.'
            : sprintf('Unexpected %s at line %d while %s.', $token->getTokenName(), $token->line, $reading));
    }

    /**
     * @param  list<PhpToken>  $tokens
     * @return array<int, int>
     */
    private static function pairs(array $tokens): array
    {
        $pairs = [];
        $open = [];

        foreach ($tokens as $index => $token) {
            if (self::matches($token, ['(', '[', '{', T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES, T_ATTRIBUTE])) {
                $open[] = $index;
            } elseif (self::matches($token, [')', ']', '}'])) {
                $start = array_pop($open) ?? throw new UnexpectedValueException('Unbalanced brackets at line '.$token->line.'.');
                $pairs[$start] = $index;
                $pairs[$index] = $start;
            }
        }

        if ($open !== []) {
            throw new UnexpectedValueException('Unbalanced brackets at line '.$tokens[end($open)]->line.'.');
        }

        return $pairs;
    }
}
