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

        return preg_replace(
            '#(?=/Users/|/home/|/private/var/folders/|/var/folders/|/private/tmp/|/tmp/)[^\s\'"<>]+#',
            '<path>',
            $text,
        ) ?? $text;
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
