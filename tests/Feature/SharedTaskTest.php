<?php

use Illuminate\Support\Facades\File;
use Opis\JsonSchema\Errors\ErrorFormatter;
use Opis\JsonSchema\Validator;
use Sifrious\Molly\Actions\DescribeSharedTask;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\Task;

/*
 * The nine lines Molly, Merry and a Linear ticket share (contracts/wave0/schemas/task.schema.json).
 */

require_once __DIR__.'/../Support/LifecycleRecords.php';

const SHARED_LINES = ['schema', 'key', 'title', 'text', 'state', 'needs', 'ticket', 'project', 'files', 'checks', 'links'];

beforeEach(function (): void {
    $this->workspace = statusWorkspace();
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

/** @return array<string, mixed> the shared lines of a task, once they fit the contract */
function sharedLines(Task $task): array
{
    $shared = app(DescribeSharedTask::class)->handle($task->load('runs'));
    $validator = new Validator;
    $validator->resolver()->registerPrefix('https://github.com/sifrious/molly/contracts/wave0/schemas/', dirname(__DIR__, 2).'/contracts/wave0/schemas/');
    $result = $validator->validate(json_decode(json_encode($shared)), 'https://github.com/sifrious/molly/contracts/wave0/schemas/task.schema.json');

    expect($result->isValid())->toBeTrue($result->isValid() ? '' : json_encode((new ErrorFormatter)->format($result->error())))
        ->and(array_keys($shared))->toBe(SHARED_LINES);

    return $shared;
}

it('prints a saved task in the nine shared lines', function (): void {
    $task = savedTask($this->workspace, ['nickname' => 'export-pages', 'ticket' => 'MOB-9012', 'repository_remote_identity' => 'github:sample/reports']);
    $run = endAttempt($task);
    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);

    expect(sharedLines($task))->toBe([
        'schema' => 'task.v1',
        'key' => 'molly:'.$task->id,
        'title' => 'export-pages',
        'text' => 'Return Hello.',
        'state' => 'needs_you',
        'needs' => 'approve change',
        'ticket' => 'MOB-9012',
        'project' => 'sample/reports',
        'files' => ['app/Greeting.php'],
        'checks' => ['tests/GreetingTest.php'],
        'links' => ['molly_run:'.$run],
    ]);

    [$exit, $printed] = mollyJson('molly:task', ['task' => 'export-pages']);
    expect($exit)->toBe(0)->and($printed['shared_task'])->toBe(sharedLines($task->fresh()));
});

it('stops asking once the change is approved, and says when it is merged', function (): void {
    $task = savedTask($this->workspace, ['status' => 'completed']);
    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);
    expect(sharedLines($task))->toMatchArray(['state' => 'needs_you', 'needs' => 'approve change']);

    saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, approvalOf($task));
    expect(sharedLines($task))->toMatchArray(['state' => 'approved', 'needs' => null]);

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed";');
    expect(sharedLines($task))->toMatchArray(['state' => 'needs_you', 'needs' => 'approve change']);

    saveLifecycleRow($task, LifecycleEventType::Merged);
    expect(sharedLines($task))->toMatchArray(['state' => 'done', 'needs' => null]);
});

it('gives a task without a name the start of its prompt on one line', function (): void {
    $task = savedTask($this->workspace, ['prompt' => "Return Hello.\n\n".str_repeat('Say it again. ', 40)]);

    expect(sharedLines($task))->toMatchArray(['ticket' => null, 'project' => basename($this->workspace), 'state' => 'open', 'links' => []])
        ->and(sharedLines($task)['title'])->toStartWith('Return Hello. Say it again.')
        ->and(mb_strlen(sharedLines($task)['title']))->toBeLessThanOrEqual(203);
});

it('gives every display status the state the shared contract gives it', function (): void {
    $table = json_decode((string) file_get_contents(dirname(__DIR__, 2).'/contracts/wave0/task-states.json'), true)['molly_display'];

    expect(array_keys($table))->toEqualCanonicalizing(array_column(DisplayStatus::cases(), 'value'));
    foreach (DisplayStatus::cases() as $status) {
        expect(DescribeSharedTask::state($status))->toBe($table[$status->value]);
    }
});
