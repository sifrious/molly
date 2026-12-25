<?php

namespace Sifrious\Molly\Phone;

final class Classes
{
    private const array SPACING = ['0' => 0, 'px' => 1, '0.5' => 2, '1' => 4, '1.5' => 6, '2' => 8, '2.5' => 10, '3' => 12, '4' => 16, '5' => 20, '6' => 24, '8' => 32, '10' => 40, '12' => 48];

    private const array SIDES = [
        'p' => ['padding'], 'px' => ['padding-left', 'padding-right'], 'py' => ['padding-top', 'padding-bottom'],
        'pt' => ['padding-top'], 'pr' => ['padding-right'], 'pb' => ['padding-bottom'], 'pl' => ['padding-left'],
        'mt' => ['margin-top'], 'mb' => ['margin-bottom'], 'ml' => ['margin-left'], 'mr' => ['margin-right'], 'gap' => ['gap'],
    ];

    private const array FIXED = [
        'w-full' => ['width' => '100%', 'min-width' => '0'],
        'h-full' => ['height' => '100%'],
        'flex-1' => ['flex' => '1 1 0%', 'min-width' => '0'],
        'flex-shrink' => ['flex-shrink' => '1', 'min-width' => '0'],
        'flex-shrink-0' => ['flex-shrink' => '0'],
        'flex-wrap' => ['flex-wrap' => 'wrap'],
        'items-start' => ['align-items' => 'flex-start'],
        'items-center' => ['align-items' => 'center'],
        'items-end' => ['align-items' => 'flex-end'],
        'items-stretch' => ['align-items' => 'stretch'],
        'justify-start' => ['justify-content' => 'flex-start'],
        'justify-center' => ['justify-content' => 'center'],
        'justify-end' => ['justify-content' => 'flex-end'],
        'justify-between' => ['justify-content' => 'space-between'],
        'self-start' => ['align-self' => 'flex-start'],
        'self-center' => ['align-self' => 'center'],
        'self-end' => ['align-self' => 'flex-end'],
        'self-stretch' => ['align-self' => 'stretch'],
        'overflow-hidden' => ['overflow' => 'hidden'],
        'border' => ['border-width' => '1px', 'border-style' => 'solid'],
        'border-2' => ['border-width' => '2px', 'border-style' => 'solid'],
        'border-t' => ['border-top-width' => '1px', 'border-top-style' => 'solid'],
        'border-b' => ['border-bottom-width' => '1px', 'border-bottom-style' => 'solid'],
        'border-l-2' => ['border-left-width' => '2px', 'border-left-style' => 'solid'],
        'border-b-2' => ['border-bottom-width' => '2px', 'border-bottom-style' => 'solid'],
        'border-dashed' => ['border-style' => 'dashed'],
        'rounded' => ['border-radius' => '4px'],
        'rounded-md' => ['border-radius' => '6px'],
        'rounded-lg' => ['border-radius' => '8px'],
        'rounded-xl' => ['border-radius' => '12px'],
        'rounded-full' => ['border-radius' => '999px'],
        'text-xs' => ['font-size' => '12px'],
        'text-sm' => ['font-size' => '14px'],
        'text-base' => ['font-size' => '16px'],
        'text-lg' => ['font-size' => '18px'],
        'text-xl' => ['font-size' => '20px'],
        'text-left' => ['text-align' => 'left'],
        'text-center' => ['text-align' => 'center'],
        'text-right' => ['text-align' => 'right'],
        'font-normal' => ['font-weight' => '400'],
        'font-medium' => ['font-weight' => '500'],
        'font-semibold' => ['font-weight' => '600'],
        'font-bold' => ['font-weight' => '700'],
        'font-mono' => ['font-family' => 'var(--font-mono, ui-monospace, monospace)'],
        'font-serif' => ['font-family' => 'var(--font-display, Georgia, serif)'],
        'italic' => ['font-style' => 'italic'],
        'underline' => ['text-decoration' => 'underline'],
        'line-through' => ['text-decoration' => 'line-through'],
        'uppercase' => ['text-transform' => 'uppercase'],
        'capitalize' => ['text-transform' => 'capitalize'],
        'leading-none' => ['line-height' => '1'],
        'leading-tight' => ['line-height' => '1.25'],
        'leading-snug' => ['line-height' => '1.375'],
        'leading-normal' => ['line-height' => '1.5'],
        'whitespace-pre-line' => ['white-space' => 'pre-line'],
        'whitespace-pre-wrap' => ['white-space' => 'pre-wrap'],
        'select-text' => ['user-select' => 'text'],
        'object-contain' => ['object-fit' => 'contain'],
        'object-cover' => ['object-fit' => 'cover'],
        'aspect-video' => ['aspect-ratio' => '16 / 9'],
        'opacity-50' => ['opacity' => '.5'],
    ];

    private const array COLORS = ['bg' => 'background-color', 'text' => 'color', 'border' => 'border-color'];

    private const array ARBITRARY = [
        'w' => 'width', 'h' => 'height', 'min-w' => 'min-width', 'max-w' => 'max-width', 'min-h' => 'min-height', 'max-h' => 'max-height', 'text' => 'font-size',
    ];

    public static function css(string $class): ?array
    {
        if (isset(self::FIXED[$class])) {
            return self::FIXED[$class];
        }
        if (preg_match('/^(bg|text|border)-theme-([a-z0-9-]+)$/', $class, $match) === 1) {
            return in_array($match[2], ThemeTokens::names(), true) ? [self::COLORS[$match[1]] => "var(--n-{$match[2]})"] : null;
        }
        if (preg_match('/^([a-z-]+)-\[(\d+)\]$/', $class, $match) === 1) {
            return isset(self::ARBITRARY[$match[1]]) ? [self::ARBITRARY[$match[1]] => $match[2].'px'] : null;
        }
        if (preg_match('/^([a-z]+)-([0-9.]+|px)$/', $class, $match) === 1 && isset(self::SPACING[$match[2]])) {
            $size = self::SPACING[$match[2]].'px';

            return match (true) {
                isset(self::SIDES[$match[1]]) => array_fill_keys(self::SIDES[$match[1]], $size),
                $match[1] === 'w' => ['width' => $size, 'flex-shrink' => '0'],
                $match[1] === 'h' => ['height' => $size],
                default => null,
            };
        }

        return null;
    }

    public static function split(string $classes): array
    {
        return preg_split('/\s+/', trim($classes), -1, PREG_SPLIT_NO_EMPTY);
    }

    public static function unsupported(string $classes): array
    {
        return array_values(array_filter(self::split($classes), fn (string $class) => self::css($class) === null));
    }

    public static function style(string $classes): string
    {
        $declarations = array_merge(...array_map(fn (string $class) => self::css($class) ?? [], self::split($classes)) ?: [[]]);

        return implode(';', array_map(fn (string $property, string $value) => $property.':'.$value, array_keys($declarations), $declarations));
    }
}
