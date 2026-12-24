<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\HandOffTask;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-handoff-isolation-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    $this->task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

it('tells the next agent how Pest ran, in the sentence of its isolation', function (array $verification, string $sentence) {
    $this->task->runs()->create(['prompt' => $this->task->prompt, 'workspace' => $this->workspace, 'status' => 'failed', 'report' => ['verification' => $verification]]);

    $diagnostics = app(HandOffTask::class)->handle($this->task->id, true, (string) Str::uuid(), (string) Str::uuid(), 'implement', 'Implement the greeting.')['envelope']->priorDiagnostics;

    expect($diagnostics)->toContain('pest:'.$verification['status'], 'isolation:'.$sentence);
})->with([
    'a container' => [['status' => 'failed', 'isolation' => 'container'], 'Pest failed in a Linux container, with Landlock inside.'],
    'without isolation' => [['status' => 'failed', 'isolation' => 'none'], "Pest failed without isolation: the code ran with your user's permissions."],
    'a run from before the isolation was recorded' => [['status' => 'passed'], 'Pest passed. Whether it was isolated is not recorded.'],
]);
