<?php

/*
 * Run::end() is the only place that ends a run. It saves the finish time and the result of a run on an Orb
 * together with the status, so a second place would leave runs that look as if they still worked on their Orb.
 */

require_once __DIR__.'/../Support/SourceCode.php';

it('ends a run in Run::end only', function (): void {
    // Every write of a status that does not start a run, and every write of columns from a variable that may hold
    // one, whatever the model is called. TransitionTask writes the status of a task.
    $write = '/(?:->|::)(?:update|updateQuietly|updateOrCreate|fill|forceFill|create|forceCreate|firstOrCreate|insert|upsert)\([^;]*\'status\' => (?!\'(?:queued|running)\')'
        .'|->(?:update|updateQuietly|fill|forceFill)\(\$/';

    expect(mollyMethodsMatching($write))->toBe(['Actions/TransitionTask.php' => ['write'], 'Models/Run.php' => ['end']])
        ->and(mollyMethodsMatching('/\'execution_target\'\] = [^;]*\'finished_at\' =>/'))->toBe(['Models/Run.php' => ['end']]);
});
