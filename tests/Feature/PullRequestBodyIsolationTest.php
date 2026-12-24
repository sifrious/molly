<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\ComposePullRequestBody;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\DigestTaskFiles;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-pr-body-isolation-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/routes');
    File::put($this->workspace.'/routes/web.php', '<?php');
    writeProtectedTest($this->workspace, 'tests/HealthTest.php');
    commitGitWorkspace($this->workspace);
    $this->task = app(CreateTask::class)->handle('Add a health route.', $this->workspace, ['routes/web.php'], 'tests/HealthTest.php');
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

function approvedBody(object $test, array $verification): string
{
    $run = $test->task->runs()->create(['prompt' => $test->task->prompt, 'workspace' => $test->workspace, 'status' => 'completed', 'report' => ['verification' => $verification, 'completion_blockers' => []]]);
    app(RecordLifecycleEvent::class)->handle($test->workspace, LifecycleEventType::ApprovalRequested, $test->task->id, $run->id);
    app(RecordLifecycleEvent::class)->handle($test->workspace, LifecycleEventType::ApprovalResolved, $test->task->id, $run->id, ['approved_digest' => app(DigestTaskFiles::class)->handle($test->task)]);

    return app(ComposePullRequestBody::class)->handle($test->task->id)['body'];
}

it('says how Pest ran, in the sentence of its isolation', function (array $verification, string $sentence) {
    $body = approvedBody($this, $verification);

    expect(explode("\n", $body))->toContain($sentence)
        ->and($body)->not->toContain('Landlock', 'container', $this->workspace);
})->with([
    'without isolation' => [['status' => 'passed', 'isolation' => 'none'], "Pest passed without isolation: the code ran with your user's permissions."],
    'a run from before the isolation was recorded' => [['status' => 'passed'], 'Pest passed. Whether it was isolated is not recorded.'],
]);

it('says that Pest ran in a container', function () {
    expect(explode("\n", approvedBody($this, ['status' => 'passed', 'isolation' => 'container'])))
        ->toContain('Pest passed in a Linux container, with Landlock inside.');
});
