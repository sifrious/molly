<?php

use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Sifrious\Molly\Models\Run;

it('knows whether a run has ended', function (string $status, bool $ended): void {
    expect((new Run(['status' => $status]))->hasEnded())->toBe($ended);
})->with([
    'queued' => ['queued', false],
    'running' => ['running', false],
    'completed' => ['completed', true],
    'failed' => ['failed', true],
    'stopped' => ['stopped', true],
]);

/** @param  array<string, mixed>  $report */
function workingRun(array $report = []): Run
{
    return Run::create(['prompt' => 'Return Hello.', 'workspace' => base_path(), 'status' => 'running', 'report' => ['phase' => 'Measuring complexity', ...$report]]);
}

it('saves the status and the report of a run that ends in one write', function (): void {
    $run = workingRun();
    $saved = [];
    Run::updated(function (Run $written) use (&$saved): void {
        $saved[] = $written->getChanges()['status'] ?? null;
    });

    $run->end('completed', ['summary' => 'Done.']);

    expect($saved)->toBe(['completed'])
        ->and($run->fresh()->only(['status', 'report']))->toBe(['status' => 'completed', 'report' => ['summary' => 'Done.']]);
});

it('saves when a run on an Orb ended and with which result', function (?string $at, string $finishedAt): void {
    $this->travelTo('2026-12-13 10:05:00');
    $target = ['kind' => 'orb', 'target_id' => 'big', 'started_at' => '2026-12-13T10:00:00+00:00', 'diff' => ['status' => 'captured']];
    $run = workingRun(['execution_target' => $target]);

    $run->end('failed', ['execution_target' => $target, 'error' => 'The model did not answer.'], $at === null ? null : Carbon::parse($at));

    expect($run->fresh()->only(['status', 'report']))->toBe(['status' => 'failed', 'report' => [
        'execution_target' => [...$target, 'finished_at' => $finishedAt, 'result' => 'failed'],
        'error' => 'The model did not answer.',
    ]]);
})->with([
    'now' => [null, '2026-12-13T10:05:00+00:00'],
    'at the time that the caller gives' => ['2026-12-13 10:03:00', '2026-12-13T10:03:00+00:00'],
]);

it('keeps the last ending of a run that is ended twice', function (): void {
    $this->travelTo('2026-12-13 10:03:00');
    $run = workingRun(['execution_target' => ['kind' => 'orb']]);
    $worker = Run::findOrFail($run->id);
    $run->end('failed', [...$run->report, 'error' => 'RUN_ABANDONED: The lease expired.', 'recovery' => ['reason' => 'lease_expired']]);

    $this->travel(2)->minutes();
    $worker->end('completed', [...$worker->report, 'summary' => 'Done.']);
    $completed = ['phase' => 'Measuring complexity', 'execution_target' => ['kind' => 'orb', 'finished_at' => '2026-12-13T10:05:00+00:00', 'result' => 'completed'], 'summary' => 'Done.'];
    expect($run->fresh()->only(['status', 'report']))->toBe(['status' => 'completed', 'report' => $completed]);

    // A stop request that came after the last step is settled a moment later, from the report as it is saved.
    $this->travel(1)->minute();
    $worker->end('stopped', $worker->fresh()->report);
    expect($run->fresh()->status)->toBe('stopped')
        ->and($run->fresh()->report['execution_target'])->toBe(['kind' => 'orb', 'finished_at' => '2026-12-13T10:06:00+00:00', 'result' => 'stopped']);
});

it('knows which run has to hold the run lock of a checkout', function (array $columns, bool $must): void {
    $run = new Run(['task_id' => null, 'status' => 'running', 'workspace' => '/apps/Shop', 'checkout_id' => 'one', ...$columns]);

    expect($run->mustHoldRunLockOf('/apps/Shop', 'one'))->toBe($must);
})->with([
    'a running run without a task' => [[], true],
    'a run of a task' => [['task_id' => 'some-task'], false],
    'a queued run' => [['status' => 'queued'], false],
    'a run that has ended' => [['status' => 'failed'], false],
    'a run in a copy with the same ID' => [['workspace' => '/apps/Shop copy'], false],
    'a run at a path that differs in case' => [['workspace' => '/apps/shop'], false],
    'a run of another checkout at this path' => [['checkout_id' => 'two'], false],
    'a run from before runs had a checkout' => [['checkout_id' => null], false],
]);

it('ends a run whose process was killed and keeps what it had saved', function (string $status): void {
    $run = workingRun(['summary' => 'Return a greeting.', 'error' => 'An earlier error.']);

    $run->endInterrupted($status);

    expect($run->fresh()->only(['status', 'report']))->toBe(['status' => $status, 'report' => [
        'phase' => 'Measuring complexity',
        'summary' => 'Return a greeting.',
        'error' => 'RUN_INTERRUPTED: The original process no longer holds the workspace lock. Saved evidence remains available.',
    ]]);
})->with(['failed', 'stopped']);

it('ends a run whose process was killed when its report cannot be read', function (): void {
    $run = workingRun();
    DB::table('molly_runs')->update(['report' => 'null']);

    $run->fresh()->endInterrupted('failed');

    expect($run->fresh()->status)->toBe('failed')
        ->and(array_keys($run->fresh()->report))->toBe(['error']);
});
