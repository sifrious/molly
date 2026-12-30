<?php

namespace Sifrious\Molly\Workspace;

use RuntimeException;

/** Checks the PHP extensions Molly requires, so a missing one is named before Molly writes anything. */
class PhpExtensions
{
    /** The extensions composer.json requires. Molly's stores are SQLite databases read through PDO. */
    public const REQUIRED = ['dom', 'pdo', 'pdo_sqlite'];

    public function loaded(string $extension): bool
    {
        return extension_loaded($extension);
    }

    /** @return list<string> */
    public function missing(): array
    {
        return array_values(array_filter(self::REQUIRED, fn (string $extension): bool => ! $this->loaded($extension)));
    }

    public function require(): void
    {
        $missing = $this->missing();
        if ($missing === []) {
            return;
        }

        throw new RuntimeException('EXTENSION_MISSING: Molly needs the PHP '.(count($missing) === 1 ? 'extension ' : 'extensions ').implode(', ', $missing).', and '.PHP_BINARY.' has not loaded '.(count($missing) === 1 ? 'it' : 'them').'. Enable '.(count($missing) === 1 ? 'the extension' : 'each extension').' in '.(php_ini_loaded_file() ?: 'php.ini').', confirm with php -m, then run the command again.');
    }
}
