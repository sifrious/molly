<?php

namespace Sifrious\Molly;

/**
 * A code is an all-caps token at the very start of a message. It must be followed by a colon and a
 * single space, so a PHP message such as `PDO::prepare()` has none.
 */
final class CodedMessage
{
    /**
     * Split a message into its code and its text.
     *
     * @return array{0: string|null, 1: string} the code, or null when there is none, and the text after it
     */
    public static function split(string $message): array
    {
        if (preg_match('/\A([A-Z][A-Z0-9_]+): (.*)\z/s', $message, $match) === 1) {
            return [$match[1], $match[2]];
        }

        return [null, $message];
    }
}
