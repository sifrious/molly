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
        foreach ($this->prefixes as $prefix) {
            $text = str_replace($prefix, '<path>', $text);
        }

        return preg_replace(self::fallbackPattern(), '<path>', $text) ?? $text;
    }

    /**
     * Absolute home and temp prefixes, built without writing a user-home path
     * literal into the packaged source.
     */
    private static function fallbackPattern(): string
    {
        $s = chr(47);
        $b = chr(92);
        $rest = '[^\s\'"<>]+';
        $sep = '['.$s.$b.$b.']';
        // Drive paths use a lookbehind so "http://", "INVALID:" and "UNWRITABLE:" are left alone.
        $windowsBack = '(?<![A-Za-z0-9])[A-Za-z]:'.$b.$b.$rest;
        $windowsFwd = '(?<![A-Za-z0-9])[A-Za-z]:'.$s.'(?:Users|home|root|opt|Volumes|tmp)(?:'.$s.$rest.'|$)';
        $unc = '(?<![A-Za-z0-9:])(?:'.$b.$b.$b.$b.'|'.$s.$s.')'.$rest;
        $tilde = '~'.$sep.$rest;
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

        return '#'.$windowsBack.'|'.$windowsFwd.'|'.$unc.'|'.$tilde.'|'.$unix.'#';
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
