<?php

namespace Sifrious\Molly\Phone;

final class ThemeTokens
{
    public const array WEB = [
        'bg' => 'background', 'plate' => 'surface', 'plate-2' => 'surface-variant', 'line' => 'outline', 'hair' => 'outline-variant', 'ink' => 'on-surface', 'soft' => 'on-surface-soft', 'muted' => 'on-surface-variant',
        'accent' => 'accent', 'accent-2' => 'accent-2', 'pop' => 'pop', 'pop-tint' => 'pop-tint', 'pop-ink' => 'pop-ink', 'code-bg' => 'code', 'code-text' => 'on-code', 'code-comment' => 'on-code-variant',
        'ink-900' => 'on-tint', 'aqua' => 'aqua', 'teal-mid' => 'aqua-edge', 'blue' => 'blue', 'blue-deep' => 'blue-edge', 'peri' => 'peri', 'peri-deep' => 'peri-edge', 'gold' => 'gold', 'gold-deep' => 'gold-edge',
    ];

    private const array SAME_AS = [
        'primary' => 'accent', 'on-primary' => 'surface', 'on-background' => 'on-surface', 'secondary' => 'surface-variant', 'on-secondary' => 'on-surface', 'destructive' => 'pop-ink', 'on-destructive' => 'surface', 'on-accent' => 'surface',
    ];

    /** @return array{light: array<string, string>, dark: array<string, string>} */
    public static function theme(): array
    {
        static $theme = null;

        return $theme ??= self::read(file_get_contents(dirname(__DIR__, 2).'/resources/css/tokens.css'));
    }

    /** @return list<string> */
    public static function names(): array
    {
        return array_keys(self::theme()['light']);
    }

    public static function css(string $mode): string
    {
        return implode('', array_map(fn (string $name, string $hex) => "--n-{$name}:{$hex};", array_keys(self::theme()[$mode]), self::theme()[$mode]));
    }

    private static function read(string $css): array
    {
        $dark = strpos($css, '[data-theme="dark"]');
        $light = self::roles(substr($css, 0, $dark));

        return ['light' => self::named($light), 'dark' => self::named([...$light, ...self::roles(substr($css, $dark))])];
    }

    private static function roles(string $css): array
    {
        preg_match_all('/--([a-z0-9-]+):\s*(#[0-9a-f]{6})\b/i', $css, $found);

        return array_combine($found[1], array_map(strtolower(...), $found[2]));
    }

    private static function named(array $roles): array
    {
        $named = [];
        foreach (self::WEB as $web => $native) {
            $named[$native] = $roles[$web];
        }
        foreach (self::SAME_AS as $native => $other) {
            $named[$native] = $named[$other];
        }

        return $named;
    }
}
