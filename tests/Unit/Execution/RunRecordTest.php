<?php

use Sifrious\Molly\Execution\RunRecord;
use Sifrious\Molly\Settings\RunSettings;

/*
 * RunRecord works out what a run writes about itself. It takes values and returns values, so nothing here starts a
 * run, opens a workspace or reads the database.
 */

it('starts the report of a run with what is known before the run', function (): void {
    $report = RunRecord::initialReport(
        ['app/Greeting.php'], 'tests/GreetingTest.php', 'the-digest', false,
        ['classification' => 'missing_behavior'], ['files' => ['at the creation']], ['files' => ['before the run']],
        new RunSettings('ollama', 'chosen-model', 60, 30, 3),
    );

    expect($report)->toBe([
        'scope' => ['app/Greeting.php'],
        'protected_test' => ['path' => 'tests/GreetingTest.php', 'digest' => 'the-digest', 'writable' => false],
        'red_baseline' => ['classification' => 'missing_behavior'],
        'provider' => 'ollama',
        'model' => 'chosen-model',
        'snapshots' => [
            'task_creation' => ['files' => ['at the creation']],
            'before' => ['files' => ['before the run']],
            'after' => ['status' => 'not_captured', 'reason' => 'The run has not captured the final workspace.'],
        ],
        'components' => ['status' => 'not_compared', 'reason' => 'The run has not captured the final workspace.'],
    ]);
});

it('starts the report of a run without a task, and of a run that may write its test', function (): void {
    $report = RunRecord::initialReport(['tests/GreetingTest.php'], 'tests/GreetingTest.php', null, true, null, null, [], new RunSettings('amp', 'chosen-model', 60, 30, 3));

    expect($report['protected_test'])->toBe(['path' => 'tests/GreetingTest.php', 'digest' => null, 'writable' => true])
        ->and($report)->toHaveKey('red_baseline', null)
        ->and($report['snapshots'])->toHaveKey('task_creation', null)
        ->and([$report['provider'], $report['model']])->toBe(['amp', null]);
});

it('says that a run was dispatched to this machine', function (?array $target): void {
    expect(RunRecord::dispatchPayload($target))->toBe(['target' => 'local']);
})->with([
    'no target' => [null],
    'a local target' => [['kind' => 'local', 'target_id' => 'local', 'orb' => ['name' => 'big'], 'worktree' => '/orbs/ready']],
    'a target without a kind' => [['target_id' => 'the-orb']],
]);

it('says to which Orb a run was dispatched', function (): void {
    expect(RunRecord::dispatchPayload([
        'kind' => 'orb', 'target_id' => 'the-orb', 'capabilities' => ['git_worktree'], 'selection_reason' => 'Asked for by name.',
        'orb' => ['id' => 'the-orb', 'name' => 'big', 'device' => 'studio', 'runtime' => 'ollama', 'model' => 'gpt-oss:120b-code'],
        'repository' => ['path' => '/code/app', 'remote_identity' => 'github:example/app'],
        'worktree' => '/orbs/ready', 'starting_revision' => 'the-revision', 'prompt_sha256' => 'the-prompt',
    ]))->toBe([
        'target' => 'orb',
        'orb_id' => 'the-orb',
        'orb_name' => 'big',
        'device' => 'studio',
        'runtime' => 'ollama',
        'model' => 'gpt-oss:120b-code',
        'capabilities' => ['git_worktree'],
        'repository' => '/code/app',
        'worktree' => '/orbs/ready',
        'starting_revision' => 'the-revision',
        'prompt_sha256' => 'the-prompt',
        'selection_reason' => 'Asked for by name.',
    ]);
});

it('keeps every key of the dispatch when the Orb says little', function (): void {
    expect(RunRecord::dispatchPayload(['kind' => 'orb']))->toBe([
        'target' => 'orb', 'orb_id' => null, 'orb_name' => null, 'device' => null, 'runtime' => null, 'model' => null, 'capabilities' => [],
        'repository' => null, 'worktree' => null, 'starting_revision' => null, 'prompt_sha256' => null, 'selection_reason' => null,
    ]);
});

it('records Pest as not run when the run has no verification', function (array $report, string $reason): void {
    expect(RunRecord::trace($report, 'the-run', 'the-task')['verification'])->toBe(['status' => 'not_run', 'reason' => $reason]);
})->with([
    'an error with a code' => [['error' => 'OLLAMA_TIMEOUT: The model did not answer.'], 'OLLAMA_TIMEOUT'],
    'an error without a code' => [['error' => 'The model went away.'], 'VERIFICATION_NOT_RUN'],
    'an error that is not text' => [['error' => ['OLLAMA_TIMEOUT: No.']], 'VERIFICATION_NOT_RUN'],
    'no error' => [[], 'VERIFICATION_NOT_RUN'],
    'a verification without a result' => [['error' => 'RUN_STOPPED: Molly stopped.', 'verification' => null], 'RUN_STOPPED'],
]);

it('leaves the verification of a run as it is', function (array $verification): void {
    expect(RunRecord::trace(['error' => 'RUN_STOPPED: Molly stopped.', 'verification' => $verification], 'the-run', 'the-task'))->not->toHaveKey('verification');
})->with(['a result' => [['status' => 'passed', 'tests' => 1]], 'an empty result' => [[]]]);

it('records what became of the diff', function (array $report, string $id, string $status, ?string $reason): void {
    expect(RunRecord::trace($report, 'the-run', 'the-task')['diff'])->toBe([
        'id' => $id, 'task_id' => 'the-task', 'run_id' => 'the-run', 'status' => $status,
        ...($reason === null ? [] : ['reason' => $reason]),
    ]);
})->with([
    'a stop before any change' => [['error' => 'RUN_STOPPED: Molly stopped.'], 'the-run', 'not_produced', 'RUN_STOPPED'],
    'no changes' => [['error' => 'The agent returned nothing.', 'changes' => []], 'the-run', 'not_produced', 'VERIFICATION_NOT_RUN'],
    'changes' => [['changes' => [['path' => 'app/Greeting.php']]], 'the-run', 'edits_recorded', null],
    'changes of a run that failed' => [['error' => 'RUN_STOPPED: Molly stopped.', 'changes' => [['path' => 'app/Greeting.php']]], 'the-run', 'edits_recorded', null],
    'a captured patch' => [['changes' => [['path' => 'app/Greeting.php']], 'execution_target' => ['diff' => ['status' => 'captured', 'sha256' => 'the-digest']]], 'the-digest', 'captured', null],
    'a captured patch without a digest' => [['changes' => [['path' => 'app/Greeting.php']], 'execution_target' => ['diff' => ['status' => 'captured']]], 'the-run', 'captured', null],
    'a patch that could not be saved' => [['changes' => [['path' => 'app/Greeting.php']], 'execution_target' => ['diff' => ['status' => 'unavailable', 'reason' => 'WORKTREE_DIFF_UNAVAILABLE: No.']]], 'the-run', 'edits_recorded', null],
]);

it('records the Pest receipt of the run', function (array $report, string $id, string $state): void {
    expect(RunRecord::trace($report, 'the-run', 'the-task')['receipt'])->toBe([
        'id' => $id, 'task_id' => 'the-task', 'run_id' => 'the-run', 'verifier' => 'pest', 'state' => $state,
    ]);
})->with([
    'no receipts and no outcome' => [[], 'the-run', 'not_run'],
    'no receipts' => [['verification_receipts' => [], 'verification_outcomes' => ['pest' => ['state' => 'FAIL']]], 'the-run', 'FAIL'],
    'a Pest receipt' => [['verification_receipts' => [['verifier' => 'pest', 'state' => 'PASS', 'evidence_digest' => 'the-digest']]], 'the-digest', 'PASS'],
    'a Pest receipt without a digest' => [['verification_receipts' => [['verifier' => 'pest', 'state' => 'PASS']]], 'the-run', 'PASS'],
    'a Pest receipt without a state' => [['verification_receipts' => [['verifier' => 'pest', 'evidence_digest' => 'the-digest']], 'verification_outcomes' => ['pest' => ['state' => 'PASS']]], 'the-digest', 'not_run'],
    'the receipt of another verifier first' => [['verification_receipts' => [['verifier' => 'tarpit', 'state' => 'FAIL', 'evidence_digest' => 'another-digest'], ['verifier' => 'pest', 'state' => 'PASS', 'evidence_digest' => 'the-digest']]], 'the-digest', 'PASS'],
    'only the receipt of another verifier' => [['verification_receipts' => [['verifier' => 'tarpit', 'state' => 'FAIL', 'evidence_digest' => 'another-digest']], 'verification_outcomes' => ['pest' => ['state' => 'NOT_RUN']]], 'the-run', 'NOT_RUN'],
]);

it('names the run in the trace of a run without a task', function (): void {
    expect(RunRecord::trace(['error' => 'RUN_STOPPED: Molly stopped.'], 'the-run', null))->toBe([
        'verification' => ['status' => 'not_run', 'reason' => 'RUN_STOPPED'],
        'diff' => ['id' => 'the-run', 'task_id' => null, 'run_id' => 'the-run', 'status' => 'not_produced', 'reason' => 'RUN_STOPPED'],
        'receipt' => ['id' => 'the-run', 'task_id' => null, 'run_id' => 'the-run', 'verifier' => 'pest', 'state' => 'not_run'],
    ]);
});

it('keeps the diff and the receipt of a run that is ended a second time', function (): void {
    $report = ['changes' => [['path' => 'app/Greeting.php']], 'verification' => ['status' => 'passed']];
    $first = RunRecord::trace($report, 'the-run', 'the-task');

    expect($first)->toHaveKeys(['diff', 'receipt'])
        ->and(RunRecord::trace([...$report, ...$first, 'error' => 'The end could not be saved.', 'changes' => []], 'the-run', 'the-task'))->toBe([]);
});
