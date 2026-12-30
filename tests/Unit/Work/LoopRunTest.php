<?php

use Sifrious\Molly\Work\LoopRun;

/** A journal entry the way molly-core writes it. */
function loopEntry(string $phase, ?string $command = null, array $inputs = [], array $result = [], int $at = 1000): array
{
    return array_filter(['phase' => $phase, 'command' => $command, 'inputs' => $inputs, 'result' => $result], fn (mixed $value): bool => $value !== null && $value !== []) + ['at_ms' => $at];
}

function loopRun(array $entries, bool $live = true): array
{
    return LoopRun::describe('mme-9688-run-1', ['id' => 'mme-9688-01-reader', 'title' => 'Read the journal'], $entries, ['acquired_at_ms' => 500], $live);
}

it('takes the ticket from the hand-off before it reads one from the task id', function (string $taskId, ?array $handoff, ?string $ticket) {
    $run = LoopRun::describe('change-run-1', ['id' => $taskId, 'title' => 'Refuse the weight'], [], [], true, null, $handoff);

    expect($run['ticket'])->toBe($ticket);
})->with([
    'the shared lines' => ['change-01kd7', ['shared_task' => ['schema' => 'task.v1', 'ticket' => 'MOB-412'], 'track' => ['ticket' => 'MOB-9']], 'MOB-412'],
    'a hand-off from before them' => ['change-01kd7', ['track' => ['ticket' => 'MOB-412']], 'MOB-412'],
    'a hand-off with no ticket' => ['change-01kd7', ['track' => ['ticket' => null]], null],
    'a hand-off with a damaged ticket' => ['mme-9688-01-reader', ['track' => ['ticket' => 'not a key']], 'MME-9688'],
    'no hand-off' => ['mme-9688-01-reader', null, 'MME-9688'],
]);

it('gives the shared lines of a hand-off only when they are task.v1', function () {
    $shared = json_decode((string) file_get_contents(dirname(__DIR__, 3).'/contracts/wave0/fixtures/handoff/shared-task.json'), true);

    expect(LoopRun::shared($shared))->toMatchArray(['key' => 'ticket:MOB-412', 'ticket' => 'MOB-412', 'links' => ['task:41', 'track:520']])
        ->and(LoopRun::shared(['shared_task' => ['schema' => 'task.v2']]))->toBeNull()
        ->and(LoopRun::shared([]))->toBeNull()
        ->and(LoopRun::shared(null))->toBeNull();
});

it('names the step a live run reached', function (array $entries, string $step, string $doing) {
    expect(loopRun($entries))->toMatchArray(['state' => 'running', 'step' => $step, 'doing' => $doing, 'endedAt' => null]);
})->with([
    'no entry yet' => [[], 'Prepare', 'Preparing the workspace and loading the local model'],
    'only prepared' => [[loopEntry('started'), loopEntry('base_frozen'), loopEntry('warmup')], 'Prepare', 'Preparing the workspace and loading the local model'],
    'writing' => [[loopEntry('intent', 'model_request', ['attempt' => 1, 'stage' => 'implement'])], 'Write', 'Writing the change with the local model'],
    'repairing' => [[loopEntry('intent', 'model_request', ['attempt' => 2, 'stage' => 'repair'])], 'Write', 'Repairing the change with the local model'],
    'answered' => [[loopEntry('result', 'model_request', ['attempt' => 1, 'stage' => 'implement'], ['response' => 'code'])], 'Write', 'Applying the change from the local model'],
    'checking' => [[loopEntry('intent', 'verify', ['attempt' => 1])], 'Check', 'Running the checks'],
    'checked' => [[loopEntry('result', 'verify', ['attempt' => 1], ['verdict' => ['outcome' => 'FAIL']])], 'Check', 'Reading the check results'],
    'finishing' => [[loopEntry('intent', 'conclude')], 'Finish', 'Saving the evidence'],
]);

it('takes the state of a finished run from its conclusion, not from its lease', function (string $verdict, string $state) {
    expect(loopRun([loopEntry('result', 'conclude', [], ['verdict' => $verdict], 9000)], live: true))
        ->toMatchArray(['state' => $state, 'step' => null, 'doing' => null, 'endedAt' => 9000]);
})->with([['PASS', 'passed'], ['FAIL', 'failed'], ['REVIEW_REQUIRED', 'review'], ['NOT_RUN', 'not_run']]);

it('says a run without a conclusion stopped when its process is gone', function () {
    $run = loopRun([loopEntry('intent', 'model_request', ['attempt' => 1, 'stage' => 'implement'], at: 7000)], live: false);

    expect($run)->toMatchArray(['state' => 'stopped', 'step' => 'Write', 'startedAt' => 7000, 'endedAt' => 7000]);
});

it('reports the latest attempt and what its checks found', function () {
    $run = loopRun([
        loopEntry('result', 'verify', ['attempt' => 1], ['verdict' => ['outcome' => 'FAIL', 'blockers' => ['first']]]),
        loopEntry('result', 'verify', ['attempt' => 2], ['verdict' => ['outcome' => 'FAIL', 'blockers' => ['second']]]),
    ]);

    expect($run['attempt'])->toBe(2)->and($run['problems'])->toBe(['second']);
});

it('lists the entries as events and leaves out the reply of the model', function () {
    $run = loopRun([
        loopEntry('started', at: 1),
        loopEntry('intent', 'model_request', ['attempt' => 1, 'stage' => 'implement'], at: 2),
        loopEntry('result', 'model_request', ['attempt' => 1, 'stage' => 'implement'], ['response' => 'secret reply', 'completion_tokens' => 11219, 'request_ms' => 176000], 3),
        loopEntry('result', 'verify', ['attempt' => 1], ['verdict' => ['outcome' => 'FAIL', 'blockers' => ['command_failed: cargo test']]], 4),
        loopEntry('something_new', at: 5),
        loopEntry('result', 'conclude', [], ['verdict' => 'FAIL'], 6),
    ]);

    expect($run['events'])->toBe([
        ['at' => 1, 'text' => 'Run started', 'detail' => null, 'tone' => 'plain'],
        ['at' => 2, 'text' => 'Asked the local model to write the change, attempt 1', 'detail' => null, 'tone' => 'plain'],
        ['at' => 3, 'text' => 'Answer from the local model, attempt 1', 'detail' => '11,219 tokens in 2 min 56 s', 'tone' => 'plain'],
        ['at' => 4, 'text' => 'Checks finished: failed, attempt 1', 'detail' => 'command_failed: cargo test', 'tone' => 'bad'],
        ['at' => 6, 'text' => 'Run finished: failed', 'detail' => null, 'tone' => 'bad'],
    ]);
});

it('names the model of the run in its position and its events', function () {
    $run = LoopRun::describe('run-1', [], [
        loopEntry('warmup', at: 1),
        loopEntry('intent', 'model_request', ['attempt' => 2, 'stage' => 'repair'], at: 2),
        loopEntry('interrupted', 'model_request', ['attempt' => 2, 'stage' => 'repair'], at: 3),
    ], [], true, 'nemotron-3.5-super:120b-a12b-nvfp4');

    expect($run['doing'])->toBe('Repairing the change with nemotron-3.5-super:120b')
        ->and($run['writer'])->toMatchArray(['name' => 'nemotron-3.5-super:120b', 'kind' => 'local', 'orb' => null])
        ->and(array_column($run['events'], 'text'))->toBe([
            'Loaded nemotron-3.5-super:120b',
            'Asked nemotron-3.5-super:120b to repair the change, attempt 2',
            'The request to nemotron-3.5-super:120b was lost when its process ended, attempt 2',
        ]);
});

it('finds the Linear key in a task id', function (string $id, ?string $key) {
    expect(LoopRun::ticket($id))->toBe($key);
})->with([['mme-9688-06d-shorter', 'MME-9688'], ['01-mme-9513-record-ids', 'MME-9513'], ['T-12', null], ['demo-1', 'DEMO-1'], ['hello', null]]);
