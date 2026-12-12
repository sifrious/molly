<?php

use Sifrious\Molly\Seams\SeamProgress;

/** One attempt as it is saved. Without a state it has no result. */
function progressAttempt(string $id, string $step, ?string $state, ?string $status = null, array $observed = []): array
{
    $report = ['seam' => ['step_id' => $step, 'request_key' => $id, 'artifacts' => [['path' => $id.'/result.json', 'sha256' => 'digest']]]];
    if ($state !== null) {
        $report['step_result'] = ['state' => $state, 'observed' => $observed, 'error' => null];
    }

    return ['id' => $id, 'status' => $status ?? ($state === 'PASS' ? 'completed' : 'failed'), 'report' => $report];
}

/** The progress of a written plan with the steps harness, pre and handoff. */
function progressOf(array $attempts, bool $written = true, bool $cancelRequested = false, bool $superseded = false, ?array $acknowledgement = null, array $steps = ['harness', 'pre', 'handoff']): SeamProgress
{
    return SeamProgress::of(array_map(fn (string $id): array => ['id' => $id], $steps), $attempts, $written, $cancelRequested, $superseded, $acknowledgement);
}

/** Three attempts that passed every step. */
function progressPassed(): array
{
    return [progressAttempt('a', 'harness', 'PASS'), progressAttempt('b', 'pre', 'PASS'), progressAttempt('c', 'handoff', 'PASS')];
}

it('gives the status of a plan from its attempts and from what people did', function (string $expected, array $attempts, array $facts = []) {
    expect(progressOf($attempts, ...$facts)->status)->toBe($expected);
})->with([
    'the tests are not written' => ['preview', [], ['written' => false]],
    'no step ran' => ['ready', []],
    'the first step waits' => ['ready', [progressAttempt('a', 'harness', null, 'queued')]],
    'a step passed' => ['ready', [progressAttempt('a', 'harness', 'PASS')]],
    'a step failed' => ['blocked', [progressAttempt('a', 'harness', 'PASS'), progressAttempt('b', 'pre', 'FAIL')]],
    'a step had no outcome' => ['blocked', [progressAttempt('a', 'harness', 'NOT_RUN')]],
    'a failed step runs again' => ['blocked', [progressAttempt('a', 'harness', 'FAIL'), progressAttempt('b', 'harness', null, 'running')]],
    'a failed step passed later' => ['ready', [progressAttempt('a', 'harness', 'FAIL'), progressAttempt('b', 'harness', 'PASS')]],
    'every step passed' => ['completed', progressPassed()],
    'cancelled before the tests were written' => ['cancelled', [], ['written' => false, 'cancelRequested' => true]],
    'cancelled while no step ran' => ['cancelled', [progressAttempt('a', 'harness', 'PASS')], ['cancelRequested' => true]],
    'cancelled while a step waits' => ['cancelling', [progressAttempt('a', 'harness', null, 'queued')], ['cancelRequested' => true]],
    'cancelled while a step runs' => ['cancelling', [progressAttempt('a', 'harness', null, 'running')], ['cancelRequested' => true]],
    'cancelled while the last step finished' => ['cancelled', progressPassed(), ['cancelRequested' => true]],
    'superseded' => ['superseded', [progressAttempt('a', 'harness', 'PASS')], ['superseded' => true]],
    'superseded before the tests were written' => ['superseded', [], ['written' => false, 'superseded' => true]],
    'completed, then superseded' => ['superseded', progressPassed(), ['superseded' => true]],
    'cancelled, then followed by a newer revision' => ['cancelled', [], ['cancelRequested' => true, 'superseded' => true]],
    'a plan whose steps are unknown' => ['ready', progressPassed(), ['steps' => []]],
]);

it('counts the first steps that passed', function (int $expected, array $attempts) {
    expect(progressOf($attempts)->cursor)->toBe($expected);
})->with([
    'nothing ran' => [0, []],
    'one passed' => [1, [progressAttempt('a', 'harness', 'PASS')]],
    'the second failed' => [1, [progressAttempt('a', 'harness', 'PASS'), progressAttempt('b', 'pre', 'FAIL')]],
    'the second failed and passed later' => [2, [progressAttempt('a', 'harness', 'PASS'), progressAttempt('b', 'pre', 'FAIL'), progressAttempt('c', 'pre', 'PASS')]],
    'every step passed' => [3, progressPassed()],
]);

it('takes the latest finished attempt of a step as its result', function () {
    $progress = progressOf([progressAttempt('a', 'harness', 'PASS'), progressAttempt('b', 'pre', 'FAIL'), progressAttempt('c', 'pre', 'PASS'), progressAttempt('d', 'handoff', null, 'running')]);

    expect($progress->results)->toBe([
        'harness' => ['state' => 'PASS', 'observed' => [], 'error' => null, 'attempt_id' => 'a', 'artifacts' => [['path' => 'a/result.json', 'sha256' => 'digest']]],
        'pre' => ['state' => 'PASS', 'observed' => [], 'error' => null, 'attempt_id' => 'c', 'artifacts' => [['path' => 'c/result.json', 'sha256' => 'digest']]],
    ])->and($progress->activeRunId)->toBe('d');
});

it('has no active attempt after each attempt ended', function (string $status) {
    $progress = progressOf([progressAttempt('a', 'harness', 'PASS'), progressAttempt('b', 'pre', null, $status)]);

    expect($progress->activeRunId)->toBeNull()
        ->and($progress->cursor)->toBe(1)
        ->and(array_keys($progress->results))->toBe(['harness'])
        ->and($progress->status)->toBe('ready');
})->with(['stopped', 'failed', 'completed']);

it('lists the acknowledgement where the plan received it', function (array $attempts, array $expected) {
    $progress = progressOf($attempts, acknowledgement: ['recipient' => 'verifier']);

    expect(array_keys($progress->results))->toBe($expected)
        ->and($progress->results['handoff_acknowledgement'])->toBe(['recipient' => 'verifier']);
})->with([
    'before the handoff step' => [[progressAttempt('a', 'pre', 'PASS')], ['pre', 'handoff_acknowledgement']],
    'read by the handoff step' => [[progressAttempt('a', 'pre', 'PASS'), progressAttempt('b', 'handoff', 'PASS', observed: ['acknowledgement' => ['recipient' => 'verifier']])], ['pre', 'handoff_acknowledgement', 'handoff']],
    'after a handoff step that was refused' => [[progressAttempt('a', 'handoff', 'REVIEW_REQUIRED', observed: ['acknowledgement' => null]), progressAttempt('b', 'handoff', 'PASS', observed: ['acknowledgement' => ['recipient' => 'verifier']])], ['handoff', 'handoff_acknowledgement']],
]);

it('lists no acknowledgement when there is none', function () {
    expect(progressOf([progressAttempt('a', 'handoff', 'REVIEW_REQUIRED', observed: ['acknowledgement' => null])])->results)->toHaveKeys(['handoff'])->not->toHaveKey('handoff_acknowledgement');
});
