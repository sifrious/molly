<?php

namespace Sifrious\Molly\Settings;

/**
 * The home directory of the account that runs Molly. artisan serve drops HOME from the server's
 * environment, so a web request falls back to the account's record.
 */
final class UserHome
{
    public static function path(): string
    {
        return getenv('HOME') ?: (function_exists('posix_getpwuid') ? posix_getpwuid(posix_geteuid())['dir'] ?? '' : '');
    }

    /** Replace a leading ~ as a shell does. */
    public static function expand(string $path): string
    {
        return $path === '~' || str_starts_with($path, '~/') ? self::path().substr($path, 1) : $path;
    }
}
