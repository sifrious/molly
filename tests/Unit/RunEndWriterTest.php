<?php

/*
 * Run::end() is the only place that ends a run. It saves the finish time and the result of a run on an Orb
 * together with the status, so a second place would leave runs that look as if they still worked on their Orb.
 */

require_once __DIR__.'/../Support/SourceCode.php';

it('ends a run in Run::end only', function (): void {
    expect(mollyMethodsMatching('/\$(?:this|\w*[rR]un)->(?:update|fill|forceFill|updateQuietly)\([^;]*\'status\' =>/'))->toBe(['Models/Run.php' => ['end']])
        ->and(mollyMethodsMatching('/\'execution_target\'\] = [^;]*\'finished_at\' =>/'))->toBe(['Models/Run.php' => ['end']]);
});
