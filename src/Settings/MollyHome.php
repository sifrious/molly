<?php

namespace Sifrious\Molly\Settings;

/**
 * The one rule for the folder where Molly keeps machine-level files:
 * MOLLY_HOME, else .molly in the user's home.
 */
final class MollyHome
{
    public static function path(): string
    {
        return self::resolve(getenv('MOLLY_HOME'), getenv('HOME'), getenv('USERPROFILE'), sys_get_temp_dir());
    }

    /** The same folder in a web request, where HOME can be missing. */
    public static function inWebRequest(): string
    {
        return self::resolve(getenv('MOLLY_HOME'), UserHome::path(), getenv('USERPROFILE'), sys_get_temp_dir());
    }

    public static function resolve(string|false $mollyHome, string|false $home, string|false $userProfile, string $temporaryDirectory): string
    {
        if (is_string($mollyHome) && $mollyHome !== '') {
            return self::normalize($mollyHome);
        }

        return self::normalize($home ?: ($userProfile ?: $temporaryDirectory)).'/.molly';
    }

    private static function normalize(string $path): string
    {
        return rtrim(str_replace('\\', '/', $path), '/');
    }
}
