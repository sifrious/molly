<?php

namespace Sifrious\Molly\Console\Tui;

use Symfony\Component\Console\Output\OutputInterface;
use Symfony\Component\Console\Terminal;

/**
 * What the terminal can show. The Molly components draw only when `pretty` is true, which
 * means stdout is a color terminal. Every other run (a pipe, a file, --json, --no-ansi,
 * NO_COLOR, TERM=dumb, MOLLY_TUI=plain) keeps the plain output a command printed before
 * the components existed.
 */
final readonly class Profile
{
    /** The narrowest layout the components promise to draw without breaking a word. */
    public const MIN_WIDTH = 38;

    /** Wider terminals keep the same measure, so lines stay readable. */
    public const MAX_WIDTH = 96;

    public function __construct(
        public bool $pretty = false,
        public int $width = 78,
        public bool $color = false,
        public bool $truecolor = false,
    ) {}

    public static function plain(): self
    {
        return new self(pretty: false);
    }

    /** A pretty profile for tests and previews. `width` is the content width, not the terminal width. */
    public static function pretty(int $width = 78, bool $color = true, bool $truecolor = false): self
    {
        return new self(true, self::clamp($width), $color, $truecolor);
    }

    public static function detect(OutputInterface $output, bool $json = false): self
    {
        if ($json || ! $output->isDecorated() || self::disabledByEnvironment() || ! self::stdoutIsTerminal()) {
            return self::plain();
        }

        // One column for the left margin and one so a full line never wraps in the last column.
        $width = self::clamp((new Terminal)->getWidth() - 2);
        $truecolor = in_array(strtolower((string) getenv('COLORTERM')), ['truecolor', '24bit'], true);

        return new self(true, $width, true, $truecolor);
    }

    public function palette(): Palette
    {
        return new Palette($this->color, $this->truecolor);
    }

    private static function clamp(int $width): int
    {
        return max(self::MIN_WIDTH, min(self::MAX_WIDTH, $width));
    }

    private static function disabledByEnvironment(): bool
    {
        if (getenv('NO_COLOR') !== false || isset($_SERVER['NO_COLOR'])) {
            return true;
        }

        if (getenv('TERM') === 'dumb') {
            return true;
        }

        return in_array(strtolower((string) getenv('MOLLY_TUI')), ['plain', 'off', '0', 'false'], true);
    }

    private static function stdoutIsTerminal(): bool
    {
        return defined('STDOUT') && function_exists('stream_isatty') && @stream_isatty(STDOUT);
    }
}
