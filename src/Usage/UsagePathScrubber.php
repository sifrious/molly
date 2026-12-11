<?php

namespace Sifrious\Molly\Usage;

/**
 * Removes absolute local paths from usage output and saved snapshots, including
 * exception text a collector might have copied by mistake.
 */
final class UsagePathScrubber
{
    /** @param  list<string>  $prefixes  Absolute paths, longest first. */
    public function __construct(private array $prefixes) {}

    public static function fromEnvironment(?string $home, ?string $mollyHome): self
    {
        $prefixes = [];
        foreach ([$mollyHome, $home, sys_get_temp_dir()] as $path) {
            if (! is_string($path) || $path === '' || $path === '/') {
                continue;
            }
            $prefixes[] = rtrim(str_replace('\\', '/', $path), '/');
            $real = realpath($path);
            if (is_string($real) && $real !== '/' && $real !== '') {
                $prefixes[] = rtrim(str_replace('\\', '/', $real), '/');
            }
        }
        $prefixes = array_values(array_unique(array_filter($prefixes, fn (string $path): bool => strlen($path) > 1)));
        usort($prefixes, fn (string $a, string $b): int => strlen($b) <=> strlen($a));

        return new self($prefixes);
    }

    public function text(string $text): string
    {
        // Hold http(s) URLs so a user-home path segment inside them is not rewritten.
        $held = [];
        $text = preg_replace_callback(
            self::httpUrlPattern(),
            static function (array $match) use (&$held): string {
                $held[] = $match[0];

                return "\x1e".'HTTPURL'.(count($held) - 1)."\x1e";
            },
            $text,
        ) ?? $text;

        // File URLs first, so a file URL whose path is under HOME becomes
        // file://<path> with no leftover suffix, instead of file://<path>/….
        $text = preg_replace(self::fileUrlPattern(), 'file://<path>', $text) ?? $text;

        foreach ($this->prefixes as $prefix) {
            $text = str_replace($prefix, '<path>', $text);
        }

        $text = preg_replace(self::fallbackPattern(), '<path>', $text) ?? $text;

        foreach ($held as $index => $url) {
            $text = str_replace("\x1e".'HTTPURL'.$index."\x1e", $url, $text);
        }

        return $text;
    }

    /**
     * Like text(), and also redacts ~/… home-shorthand paths. Use this for
     * exception and other dynamic error strings, not for fixed help text
     * that documents ~/.claude or similar locations.
     */
    public function errorText(string $text): string
    {
        $text = $this->text($text);

        return preg_replace(self::homeShorthandPattern(), '<path>', $text) ?? $text;
    }

    /**
     * Well-formed http(s) URLs. The run stops at whitespace, quotes, brackets,
     * braces, comma and semicolon, so a path that follows a terminator is still
     * scrubbed. A host is required: an empty host is left in place so path
     * rules can scrub it.
     *
     * Patterns are built without writing a user-home path literal into the packaged source.
     */
    private static function httpUrlPattern(): string
    {
        return '#https?://(?!/)[^\s\'"<>()\[\]{},;]+#i';
    }

    private static function fileUrlPattern(): string
    {
        $s = chr(47);
        $rest = '[^\s\'"<>]+';
        $roots = '(?:Users|home|root|opt|Volumes|tmp|private'.$s.'var'.$s.'folders|var'.$s.'folders|private'.$s.'tmp)';

        return '#file:'.$s.'+'.$roots.'(?:'.$s.$rest.'|$)#';
    }

    private static function homeShorthandPattern(): string
    {
        $s = chr(47);
        $b = chr(92);

        return '#~['.$s.$b.$b.'][^\s\'"<>]+#';
    }

    private static function fallbackPattern(): string
    {
        $s = chr(47);
        $b = chr(92);
        $rest = '[^\s\'"<>]+';
        // Drive paths use a lookbehind so "http://", "INVALID:" and "UNWRITABLE:" are left alone.
        // A second slash after the colon is a URL (http://); D:/data is a path.
        $windowsBack = '(?<![A-Za-z0-9])[A-Za-z]:'.$b.$b.$rest;
        $windowsFwd = '(?<![A-Za-z0-9])[A-Za-z]:'.$s.'(?!'.$s.')'.$rest;
        $unc = '(?<![A-Za-z0-9:])(?:'.$b.$b.$b.$b.'|'.$s.$s.')'.$rest;
        $unix = '(?<![A-Za-z]:)(?:'
            .$s.'Users'.$s
            .'|'.$s.'home'.$s
            .'|'.$s.'root'.$s
            .'|'.$s.'opt'.$s
            .'|'.$s.'Volumes'.$s
            .'|'.$s.'private'.$s.'var'.$s.'folders'.$s
            .'|'.$s.'var'.$s.'folders'.$s
            .'|'.$s.'private'.$s.'tmp'.$s
            .'|'.$s.'tmp'.$s
            .')'.$rest;

        return '#'.$windowsBack.'|'.$windowsFwd.'|'.$unc.'|'.$unix.'#';
    }

    public function walk(mixed $value): mixed
    {
        if (is_string($value)) {
            return $this->text($value);
        }
        if (! is_array($value)) {
            return $value;
        }
        $out = [];
        foreach ($value as $key => $item) {
            $out[$key] = $this->walk($item);
        }

        return $out;
    }
}
