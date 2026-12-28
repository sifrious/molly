<?php

/*
 * Run::end() is the only place that ends a run. It saves the moment together with the status, once, and the same
 * moment and the result in the report of a run on an Orb. A second place would leave runs without an end.
 */

require_once __DIR__.'/../Support/SourceCode.php';

it('ends a run in Run::end only', function (): void {
    // Every write of a status that does not start a run, and every write of columns from a variable that may hold
    // one, whatever the model is called. TransitionTask writes the status of a task.
    $write = '/(?:->|::)(?:update|updateQuietly|updateOrCreate|fill|forceFill|create|forceCreate|firstOrCreate|insert|upsert)\([^;]*\'status\' => (?!\'(?:queued|running)\')'
        .'|->(?:update|updateQuietly|fill|forceFill)\(\$/';

    expect(mollyMethodsMatching($write))->toBe(['Actions/TransitionTask.php' => ['write'], 'Models/Run.php' => ['end']])
        ->and(mollyMethodsMatching('/\'execution_target\'\] = [^;]*\'finished_at\' =>/'))->toBe(['Models/Run.php' => ['end']])
        // The cast names the column too.
        ->and(mollyMethodsMatching('/\'ended_at\' => (?!\'datetime\')|->ended_at = /'))->toBe(['Models/Run.php' => ['end']]);
});

it('says in one place that a run was interrupted', function (): void {
    // FactoryProjector::abandoned only reads the code to show a run whose worker was gone as interrupted.
    expect(mollyMethodsMatching('/RUN_INTERRUPTED/'))->toBe(['Factory/FactoryProjector.php' => ['abandoned'], 'Models/Run.php' => ['endInterrupted']])
        ->and(array_map(count(...), mollySourceMatches('/no longer holds the workspace lock/')))->toBe(['Models/Run.php' => 1])
        // The runs of a task end with their task. Nothing else ends a run as interrupted.
        ->and(mollyMethodsMatching('/->endInterrupted\(/'))->toBe(['Actions/EndInterruptedRuns.php' => ['handle'], 'Actions/StopTask.php' => ['settleInterrupted']]);
});
