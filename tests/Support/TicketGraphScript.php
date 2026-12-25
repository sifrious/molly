<?php

use Illuminate\Contracts\Process\ProcessResult;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;

/** Puts ticket-graph.php and the two classes it loads into an empty directory, without vendor/. */
function ticketGraphScriptRoot(): string
{
    $root = sys_get_temp_dir().'/molly-ticket-graph-'.Str::uuid();
    foreach (['scripts/linear/ticket-graph.php', 'src/Tickets/LinearSnapshot.php', 'src/Tickets/TicketGraph.php'] as $file) {
        File::ensureDirectoryExists(dirname($root.'/'.$file));
        File::copy(dirname(__DIR__, 2).'/'.$file, $root.'/'.$file);
    }
    File::ensureDirectoryExists($root.'/docs/rust');
    File::ensureDirectoryExists($root.'/home');

    return $root;
}

/** @param  list<string>  $arguments */
function runTicketGraphScript(string $root, array $arguments, string $scrub = ''): ProcessResult
{
    return Process::path($root)
        ->env(['HOME' => $root.'/home', 'MOLLY_LINEAR_SCRUB' => $scrub])
        ->run([PHP_BINARY, 'scripts/linear/ticket-graph.php', ...$arguments]);
}
