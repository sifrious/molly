<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\RecommendTaskNextStep;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * What a retry sends to the model that writes the code, and what the advice sends to Jev, about a
 * saved report. tests/Fixtures/attempt-evidence.json holds both for reports that pass every limit.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-evidence-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

/** A report in which each part is longer than its limit. */
function reportPastEveryLimit(): array
{
    $mixed = str_repeat("x\"\\\né🚀", 3000);
    $plain = str_repeat('y', 5000);
    $finding = fn (string $severity, string $text, mixed $line = 7, string $path = 'app/Greeting.php'): array => [
        'problem' => $text, 'recommendation' => $text, 'code' => $text, 'classification' => $text, 'severity' => $severity, 'path' => $path, 'line' => $line, 'evidence' => 'PRIVATE',
    ];

    return [
        'verification' => [
            'output' => "Expected response status code [403] but received 200.\n".$mixed, 'reason' => $plain, 'status' => $plain,
            'tests' => 9, 'assertions' => 8, 'failures' => 7, 'errors' => 6, 'skipped' => 5, 'environment' => ['token' => 'PRIVATE'],
        ],
        'review' => [
            'checks' => ['A' => ['status' => $plain, 'evidence' => 'PRIVATE'], 'E' => ['status' => 'findings'], 'H' => ['status' => 'PRIVATE']],
            'findings' => ['not a finding', $finding('warning', $plain), $finding('blocking', 'PRIVATE', path: '.env'), $finding('blocking', $mixed), $finding($plain, $plain), $finding('blocking', $plain, '8'), $finding('blocking', 'the fourth')],
        ],
        'error' => 'VERIFICATION_FAILED: '.$mixed,
        'authored_test' => ['classification' => 'bootstrap_error', 'reason' => $plain, 'test_broken' => true, 'causes' => [
            ['cause' => $plain, 'guidance' => $mixed, 'tests' => [$mixed, $plain, 'c', 'd', 'e', 'f']], 'not a cause', ['cause' => 'no guidance'],
            ['cause' => 'short', 'guidance' => 'Short.', 'tests' => []], ['cause' => 'the fifth', 'guidance' => 'Fifth.'],
        ]],
        'source' => 'PRIVATE',
    ];
}

function taskWithReport(array $report): Task
{
    $task = app(CreateTask::class)->handle(str_repeat('Return Hello. ', 400), test()->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    $run = $task->runs()->make(['prompt' => 'Return Hello.', 'workspace' => $task->workspace, 'status' => 'failed', 'report' => $report]);
    $run->forceFill(['id' => '00000000-0000-4000-8000-000000000001'])->save();
    $task->update(['status' => 'failed']);

    return $task->fresh();
}

/** @return array{retry: array<string, mixed>|null, advice: array<string, mixed>} */
function evidenceSentFor(array $report): array
{
    $jev = fakeJev(jevChoice('retry'));
    $task = taskWithReport($report);
    app(RecommendTaskNextStep::class)->handle($task->id);

    return [
        'retry' => (new ReflectionMethod(StartTask::class, 'previousAttempt'))->invoke(app(StartTask::class), $task),
        'advice' => $jev->state(),
    ];
}

it('sends the same evidence byte for byte for a report that passes every limit', function (): void {
    $sent = json_encode(evidenceSentFor(reportPastEveryLimit()), JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n";

    expect($sent)->toBe(File::get(__DIR__.'/../Fixtures/attempt-evidence.json'))->not->toContain('PRIVATE');
});

it('leaves out a negative count and a line that is not above zero', function (): void {
    $sent = evidenceSentFor([
        'verification' => ['status' => 'failed', 'tests' => -1, 'assertions' => 0, 'failures' => 2],
        'review' => ['findings' => [['path' => 'app/Greeting.php', 'line' => 0, 'problem' => 'Line zero.'], ['path' => 'app/Greeting.php', 'line' => -2, 'problem' => 'Below zero.'], ['path' => 'app/Greeting.php', 'line' => 3, 'problem' => 'Line three.']]],
    ]);
    $findings = [['path' => 'app/Greeting.php', 'problem' => 'Line zero.'], ['path' => 'app/Greeting.php', 'problem' => 'Below zero.'], ['path' => 'app/Greeting.php', 'problem' => 'Line three.', 'line' => 3]];

    expect($sent['retry']['verification'])->toBe(['status' => 'failed', 'assertions' => 0, 'failures' => 2])
        ->and($sent['retry']['review_findings'])->toBe($findings)
        ->and($sent['advice']['verification'])->toBe(['status' => 'failed', 'assertions' => 0, 'failures' => 2])
        ->and($sent['advice']['review']['findings'])->toBe($findings);
});
