<?php

/*
 * TransitionTask is the only writer of a task's status. It saves the lifecycle event in the same
 * transaction, so a second writer would change a task without a word in its history.
 */

require_once __DIR__.'/../Support/SourceCode.php';

it('writes the status of a task in TransitionTask only', function (): void {
    // A statement that writes a status, or writes columns from a variable that may hold one.
    // It is named by the variable or the class it starts from.
    $write = '/(\$(?!this\b)\w+|\b[A-Z]\w+)(?:->|::)[^;{}]*\b(?:'
        .'(?:update|updateQuietly|updateOrCreate|fill|forceFill|create|forceCreate|firstOrCreate|insert|upsert)\([^;{}]*\'status\' =>'
        .'|(?:update|updateQuietly|fill|forceFill)\(\$)/';
    $writers = [];
    foreach (mollySourceCode() as $file => $code) {
        preg_match_all($write, $code, $found);
        // Runs and seam revisions have a status of their own.
        if (($tasks = array_diff($found[1], ['Run', '$run', '$attempt', 'SeamRevision', '$revision'])) !== []) {
            $writers[$file] = array_values($tasks);
        }
    }

    expect($writers)->toBe(['Actions/TransitionTask.php' => ['$task', '$unchanged']])
        ->and(mollySourceMatches('/\$(?!this->)[\w>-]+->status = [^;]*;/'))->toBe([]);
});
