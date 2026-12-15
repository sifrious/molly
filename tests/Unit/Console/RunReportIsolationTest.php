<?php

use Laravel\Prompts\Prompt;
use Sifrious\Molly\Console\RunReport;
use Sifrious\Molly\Models\Run;

function showRunWithPest(array $verification): void
{
    Prompt::fake();
    $run = new Run;
    $run->forceFill(['id' => 'run-isolation', 'workspace' => '/tmp/molly-workspace', 'status' => 'completed', 'report' => ['verification' => $verification]]);

    app(RunReport::class)->show($run);
}

it('says how Pest ran in the table and in the line of the tests', function (array $verification, string $table, string $line, array $never) {
    showRunWithPest($verification);

    Prompt::assertOutputContains('│ Pest                             │ '.$table);
    Prompt::assertOutputContains($line);
    foreach ($never as $words) {
        Prompt::assertOutputDoesntContain($words);
    }
})->with([
    'without isolation' => [
        ['status' => 'passed', 'tests' => 1, 'assertions' => 2, 'isolation' => 'none'],
        "Pest passed without isolation: the code ran with your user's permissions.",
        "Pest passed without isolation: the code ran with your user's permissions. 1 test passed, 2 assertions.",
        ['Landlock', 'container'],
    ],
    'in a container' => [
        ['status' => 'passed', 'tests' => 2, 'assertions' => 3, 'isolation' => 'container'],
        'Pest passed in a Linux container, with Landlock inside.',
        'Pest passed in a Linux container, with Landlock inside. 2 tests passed, 3 assertions.',
        ['without isolation', 'Whether it was isolated'],
    ],
    'in the Landlock sandbox' => [
        ['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'isolation' => 'landlock'],
        'Pest passed in the Landlock sandbox of this computer.',
        'Pest passed in the Landlock sandbox of this computer. 1 test passed, 1 assertion.',
        ['without isolation', 'container'],
    ],
    'a run of before the isolation was recorded' => [
        ['status' => 'passed', 'tests' => 1, 'assertions' => 2],
        'Pest passed. Whether it was isolated is not recorded.',
        'Pest passed. Whether it was isolated is not recorded. 1 test passed, 2 assertions.',
        ['Landlock', 'container', 'without isolation'],
    ],
]);

it('says how a failed Pest ran, and that a Pest that never ran did not run', function (array $verification, string $table) {
    showRunWithPest($verification);

    Prompt::assertOutputContains('│ Pest                             │ '.$table);
    Prompt::assertOutputDoesntContain('tests passed');
})->with([
    'failed in a container' => [['status' => 'failed', 'tests' => 1, 'failures' => 1, 'isolation' => 'container'], 'Pest failed in a Linux container, with Landlock inside.'],
    'skipped' => [['status' => 'skipped', 'reason' => 'Pest was not requested for this run.'], 'Pest did not run.'],
    'missing' => [[], 'Pest did not run.'],
]);
