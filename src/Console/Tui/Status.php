<?php

namespace Sifrious\Molly\Console\Tui;

/** The state a status row, callout or summary reports. */
enum Status: string
{
    case Pass = 'pass';
    case Warn = 'warn';
    case Fail = 'fail';
    case Skip = 'skip';
    case Info = 'info';

    /** Map a CheckEnvironment status: passed, failed or unknown. Unknown is a warning, never a pass. */
    public static function fromCheck(string $status): self
    {
        return match ($status) {
            'passed' => self::Pass,
            'failed' => self::Fail,
            default => self::Warn,
        };
    }

    public function glyph(): string
    {
        return match ($this) {
            self::Pass => '✓',
            self::Warn => '!',
            self::Fail => '✗',
            self::Skip => '–',
            self::Info => '•',
        };
    }

    public function style(Palette $palette, string $text): string
    {
        return match ($this) {
            self::Pass => $palette->pass($text),
            self::Warn => $palette->warn($text),
            self::Fail => $palette->fail($text),
            self::Skip => $palette->dim($text),
            self::Info => $palette->accent($text),
        };
    }
}
