<?php

namespace Sifrious\Molly\Verification;

use PhpToken;
use RuntimeException;
use Sifrious\Molly\Seams\DeclarationSpan;
use Sifrious\Molly\Workspace;

/** Read-only evidence about Laravel's conventional App classes. Never autoload target code. */
final class ScopedApplicationClasses
{
    /** @var array<string, string> */
    public readonly array $hints;

    private readonly bool $conventional;

    /** @param list<string> $paths */
    public function __construct(private readonly Workspace $workspace, array $paths)
    {
        $this->conventional = $this->hasConventionalAppMap();
        $hints = [];
        foreach ($paths as $path) {
            if ($this->conventional && preg_match('~^app/((?:[A-Za-z_][A-Za-z0-9_]*/)*[A-Za-z_][A-Za-z0-9_]*)\.php$~D', $path, $match) === 1
                && $workspace->implementationPathError($path, '') === null) {
                $hints['App\\'.str_replace('/', '\\', $match[1])] = $path;
            }
        }
        ksort($hints);
        $this->hints = $hints;
    }

    /** @param mixed $scope Stored, already-reviewed story scope; it stays separate from authoring write paths.
     * @return list<string>
     */
    public static function storyPaths(mixed $scope): array
    {
        return is_array($scope) ? array_values(array_filter($scope, is_string(...))) : [];
    }

    public function outsideScope(string $symbol): bool
    {
        $symbol = ltrim($symbol, '\\');
        if (! $this->conventional || preg_match('~^App\\\\((?:[A-Za-z_][A-Za-z0-9_]*\\\\)*[A-Za-z_][A-Za-z0-9_]*)$~D', $symbol, $match) !== 1) {
            return false;
        }
        $path = 'app/'.str_replace('\\', '/', $match[1]).'.php';
        if (in_array($path, $this->hints, true)) {
            return false;
        }

        try {
            $content = $this->workspace->read([$path])[$path];
        } catch (RuntimeException) {
            return false; // Unknown is not proof of an impossible class.
        }

        return $content === null || DeclarationSpan::find($content, $symbol)['resolution'] === 'unresolved';
    }

    /** @return list<string> */
    public function unsupportedReferences(string $source): array
    {
        $tokens = array_values(array_filter(PhpToken::tokenize($source), fn (PhpToken $token): bool => ! $token->isIgnorable()));
        $imports = [];
        foreach ($tokens as $i => $token) {
            $name = $tokens[$i + 1] ?? null;
            if (! $token->is(T_USE) || ! $name?->is([T_NAME_QUALIFIED, T_NAME_FULLY_QUALIFIED])) {
                continue;
            }
            $after = $tokens[$i + 2] ?? null;
            if ($after?->is(T_AS) && ($tokens[$i + 4] ?? null)?->is(';')) {
                $imports[strtolower($tokens[$i + 3]->text)] = $name->text;
            } elseif ($after?->is(';')) {
                $imports[strtolower(substr((string) strrchr($name->text, '\\'), 1))] = $name->text;
            }
        }
        $references = [];
        foreach ($tokens as $i => $token) {
            if (! $token->is([T_STRING, T_NAME_QUALIFIED, T_NAME_FULLY_QUALIFIED])
                || (! ($tokens[$i - 1] ?? null)?->is(T_NEW) && ! ($tokens[$i + 1] ?? null)?->is(T_DOUBLE_COLON))) {
                continue;
            }
            $name = ltrim($imports[strtolower($token->text)] ?? $token->text, '\\');
            $references[$name] = true;
        }

        return array_values(array_filter(array_keys($references), $this->outsideScope(...)));
    }

    private function hasConventionalAppMap(): bool
    {
        $path = $this->workspace->path.'/composer.json';
        if (is_link($path)) {
            return false;
        }
        if (! is_file($path)) {
            return true;
        }
        $raw = @file_get_contents($path, length: 65537);
        $document = is_string($raw) && strlen($raw) <= 65536 ? json_decode($raw, true) : null;
        if (! is_array($document)) {
            return false;
        }
        foreach (['autoload', 'autoload-dev'] as $key) {
            $autoload = $document[$key] ?? [];
            if (! is_array($autoload) || ! empty($autoload['classmap']) || ! empty($autoload['files'])) {
                return false;
            }
            $prefixes = $autoload['psr-4'] ?? [];
            if (! is_array($prefixes)) {
                return false;
            }
            foreach ($prefixes as $prefix => $location) {
                if (is_string($prefix) && str_starts_with($prefix, 'App\\')
                    && ($prefix !== 'App\\' || ! in_array($location, ['app/', 'app'], true))) {
                    return false;
                }
            }
        }

        return true;
    }
}
