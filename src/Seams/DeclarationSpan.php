<?php

namespace Sifrious\Molly\Seams;

/**
 * Find the line span of one declaration from PHP tokens. It does not load, include or execute the file.
 * A declaration created at runtime, such as class_alias() or eval(), stays unresolved. Names match
 * case-insensitively, as PHP class names do.
 */
final class DeclarationSpan
{
    public const RULE = 'php-token-declaration-span@1';

    /**
     * Locate one class, interface, trait or enum declaration by fully qualified name from PHP tokens.
     *
     * @return array{resolution: string, start_line: ?int, end_line: ?int}
     */
    public static function find(string $contents, string $symbol): array
    {
        $tokens = \PhpToken::tokenize($contents);
        $namespace = '';
        $matches = [];
        foreach ($tokens as $i => $token) {
            if ($token->is(T_NAMESPACE)) {
                $name = self::significant($tokens, $i, 1);
                $namespace = $name?->is([T_STRING, T_NAME_QUALIFIED]) ? $name->text : '';
            }
            if (! $token->is([T_CLASS, T_INTERFACE, T_TRAIT, T_ENUM]) || self::significant($tokens, $i, -1)?->is([T_DOUBLE_COLON, T_NEW])) {
                continue;
            }
            $name = self::significant($tokens, $i, 1);
            if ($name?->is(T_STRING) && strcasecmp(ltrim($namespace.'\\'.$name->text, '\\'), ltrim($symbol, '\\')) === 0) {
                $matches[] = [$token->line, self::closingLine($tokens, $i)];
            }
        }

        return match (count($matches)) {
            0 => ['resolution' => 'unresolved', 'start_line' => null, 'end_line' => null],
            1 => ['resolution' => $matches[0][1] === null ? 'unterminated' : 'resolved', 'start_line' => $matches[0][0], 'end_line' => $matches[0][1]],
            default => ['resolution' => 'ambiguous', 'start_line' => null, 'end_line' => null],
        };
    }

    /** @param list<\PhpToken> $tokens */
    private static function closingLine(array $tokens, int $start): ?int
    {
        $depth = 0;
        for ($i = $start, $count = count($tokens); $i < $count; $i++) {
            if ($tokens[$i]->text === '{' || $tokens[$i]->is([T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES])) {
                $depth++;
            } elseif ($tokens[$i]->text === '}' && --$depth === 0) {
                return $tokens[$i]->line;
            }
        }

        return null;
    }

    /** @param list<\PhpToken> $tokens */
    private static function significant(array $tokens, int $i, int $direction): ?\PhpToken
    {
        for ($i += $direction; isset($tokens[$i]); $i += $direction) {
            if (! $tokens[$i]->isIgnorable()) {
                return $tokens[$i];
            }
        }

        return null;
    }
}
