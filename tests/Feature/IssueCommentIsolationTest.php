<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\PublishGitHubIssueStatus;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-comment-isolation-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/routes');
    File::put($this->workspace.'/routes/web.php', '<?php');
    writeProtectedTest($this->workspace, 'tests/HealthTest.php');
    commitGitWorkspace($this->workspace);
    Process::preventStrayProcesses();
    $this->task = app(CreateTask::class)->handle('Add a health route.', $this->workspace, ['routes/web.php'], 'tests/HealthTest.php', [
        'repository' => 'sifrious/molly',
        'issue_number' => 42,
        'issue_url' => 'https://github.com/sifrious/molly/issues/42',
        'issue_digest' => hash('sha256', "Add a health route\nReturn JSON."),
        'linked_pr' => null,
    ]);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

/** @return list<string> the lines of the comment that Molly posts */
function postedComment(string $task): array
{
    $bodies = [];
    Process::fake(function (PendingProcess $process) use (&$bodies) {
        $bodies[] = json_decode($process->input, true, flags: JSON_THROW_ON_ERROR)['body'];

        return Process::result(output: json_encode(['id' => 99, 'html_url' => 'https://github.com/sifrious/molly/issues/42#issuecomment-99']));
    });
    app(PublishGitHubIssueStatus::class)->handle($task, true);

    return explode("\n", $bodies[0]);
}

it('says how Pest ran, in the sentence of its isolation', function (array $verification, string $sentence) {
    $this->task->runs()->create(['prompt' => $this->task->prompt, 'workspace' => $this->workspace, 'status' => 'completed', 'report' => ['verification' => $verification]]);

    $comment = postedComment($this->task->id);

    expect($comment)->toContain($sentence)
        ->and(implode("\n", $comment))->not->toContain('Landlock', 'container', 'Pest: ');
})->with([
    'without isolation' => [['status' => 'failed', 'isolation' => 'none'], "Pest failed without isolation: the code ran with your user's permissions."],
    'a run from before the isolation was recorded' => [['status' => 'passed'], 'Pest passed. Whether it was isolated is not recorded.'],
]);

it('says that Pest ran in a container', function () {
    $this->task->runs()->create(['prompt' => $this->task->prompt, 'workspace' => $this->workspace, 'status' => 'completed', 'report' => ['verification' => ['status' => 'passed', 'isolation' => 'container']]]);

    expect(postedComment($this->task->id))->toContain('Pest passed in a Linux container, with Landlock inside.');
});

it('says that Pest did not run before a run', function () {
    expect(postedComment($this->task->id))->toContain('Pest did not run.');
});
