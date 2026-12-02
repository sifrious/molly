<?php

namespace Sifrious\Molly\Console;

use Sifrious\Molly\Console\Tui\Profile;
use Sifrious\Molly\Console\Tui\Tui;

/**
 * Gives a command the Molly terminal components when stdout is a color terminal, and null in
 * every other case. A command prints its original output when this returns null, so plain,
 * piped, --json, --no-ansi and NO_COLOR runs do not change.
 */
trait UsesTui
{
    protected function tui(): ?Tui
    {
        $json = $this->input->hasOption('json') && (bool) $this->option('json');
        $profile = app()->bound(Profile::class) ? app(Profile::class) : Profile::detect($this->output, $json);

        return $profile->pretty && ! $json ? new Tui($profile, $this->output) : null;
    }
}
