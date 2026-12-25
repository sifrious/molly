<?php

use Illuminate\Support\Str;
use Sifrious\Molly\Models\Run;

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
});

function runPageWithPest(array $verification): string
{
    $run = Run::create(['prompt' => 'Hello', 'workspace' => sys_get_temp_dir().'/molly-run-page-'.Str::uuid(), 'status' => 'completed', 'report' => $verification === [] ? [] : ['verification' => $verification]]);

    return test()->get('/molly/runs/'.$run->id)->assertOk()->getContent();
}

it('says on the run page how Pest ran, in the summary and in its section', function (array $verification, string $sentence, array $never) {
    $html = runPageWithPest($verification);

    expect(substr_count($html, e($sentence).' Tests: '))->toBe(2);
    foreach ($never as $words) {
        expect($html)->not->toContain($words);
    }
})->with([
    'without isolation' => [['status' => 'passed', 'tests' => 1, 'assertions' => 2, 'isolation' => 'none'], "Pest passed without isolation: the code ran with your user's permissions.", ['Landlock', 'Linux container']],
    'in a container' => [['status' => 'failed', 'tests' => 1, 'assertions' => 1, 'isolation' => 'container'], 'Pest failed in a Linux container, with Landlock inside.', ['without isolation', 'Whether it was isolated']],
    'in the Landlock sandbox' => [['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'isolation' => 'landlock'], 'Pest passed in the Landlock sandbox of this computer.', ['without isolation', 'Linux container']],
    'a run of before the isolation was recorded' => [['status' => 'passed', 'tests' => 1, 'assertions' => 2], 'Pest passed. Whether it was isolated is not recorded.', ['Landlock', 'Linux container', 'without isolation']],
    'no Pest' => [[], 'Pest did not run.', ['Landlock', 'Linux container', 'without isolation']],
]);
