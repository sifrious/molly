<?php

use Illuminate\Support\Facades\File;

/**
 * Writes the files that make a folder a Laravel application: an artisan file and a composer.json
 * that requires laravel/framework. Tests that need a Laravel workspace call this instead of
 * writing a bare composer.json.
 */
function writeLaravelApplicationFiles(string $workspace, ?string $composer = null): void
{
    File::ensureDirectoryExists($workspace);
    File::put($workspace.'/artisan', "#!/usr/bin/env php\n<?php\n");
    File::put($workspace.'/composer.json', $composer ?? json_encode(['name' => 'example/app', 'require' => ['laravel/framework' => '^13.0']], JSON_THROW_ON_ERROR));
}
