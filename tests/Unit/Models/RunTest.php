<?php

use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Database\Query\Builder;
use Illuminate\Database\Query\Grammars\SQLiteGrammar;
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

it('saves the status, the report and the moment of a run that ends in one write', function (): void {
    $this->travelTo('2026-12-13 10:04:00');
    [$run, $working] = [workingRun(), workingRun()];
    $untouched = $working->fresh()->getAttributes();
    $this->travel(1)->minute();
    $saved = [];
    Run::updated(function (Run $written) use (&$saved): void {
        $saved[] = $written->getChanges()['status'] ?? null;
    });

    $run->end('completed', ['summary' => 'Done.']);

    expect($saved)->toBe(['completed'])
        ->and($run->fresh()->only(['status', 'report']))->toBe(['status' => 'completed', 'report' => ['summary' => 'Done.']])
        ->and($run->fresh()->ended_at->toIso8601String())->toBe('2026-12-13T10:05:00+00:00')
        ->and($run->ended_at->toIso8601String())->toBe('2026-12-13T10:05:00+00:00')
        ->and($working->fresh()->getAttributes())->toBe($untouched);
});

it('saves nothing of an end that fails half way', function (): void {
    $run = workingRun();
    Run::updating(fn () => throw new RuntimeException('The disk is full.'));

    expect(fn () => $run->end('completed', ['summary' => 'Done.']))->toThrow(RuntimeException::class, 'The disk is full.')
        ->and($run->fresh()->only(['status', 'report', 'ended_at']))->toBe(['status' => 'running', 'report' => ['phase' => 'Measuring complexity'], 'ended_at' => null]);
});

it('saves when a run ended, also in the report of a run on an Orb', function (?array $target, ?string $at, string $endedAt): void {
    $this->travelTo('2026-12-13 10:05:00');
    $report = $target === null ? [] : ['execution_target' => $target];
    $run = workingRun($report);

    $run->end('failed', [...$report, 'error' => 'The model did not answer.'], $at === null ? null : Carbon::parse($at));

    expect($run->fresh()->ended_at->toIso8601String())->toBe($endedAt)
        ->and($run->fresh()->only(['status', 'report']))->toBe(['status' => 'failed', 'report' => [
            ...($target === null ? [] : ['execution_target' => [...$target, 'finished_at' => $endedAt, 'result' => 'failed']]),
            'error' => 'The model did not answer.',
        ]]);
})->with([
    'on this machine' => [null],
    'on an Orb' => [['kind' => 'orb', 'target_id' => 'big', 'started_at' => '2026-12-13T10:00:00+00:00', 'diff' => ['status' => 'captured']]],
])->with([
    'now' => [null, '2026-12-13T10:05:00+00:00'],
    'at the time that the caller gives' => ['2026-12-13 10:03:00', '2026-12-13T10:03:00+00:00'],
]);

it('keeps the first moment and the last result of a run that is ended twice', function (): void {
    $this->travelTo('2026-12-13 10:03:00');
    $run = workingRun(['execution_target' => ['kind' => 'orb']]);
    $worker = Run::findOrFail($run->id);
    $run->end('failed', [...$run->report, 'error' => 'RUN_ABANDONED: The lease expired.', 'recovery' => ['reason' => 'lease_expired']]);

    $this->travel(2)->minutes();
    $worker->end('completed', [...$worker->report, 'summary' => 'Done.']);
    $completed = ['phase' => 'Measuring complexity', 'execution_target' => ['kind' => 'orb', 'finished_at' => '2026-12-13T10:03:00+00:00', 'result' => 'completed'], 'summary' => 'Done.'];
    expect($run->fresh()->only(['status', 'report']))->toBe(['status' => 'completed', 'report' => $completed])
        ->and($run->fresh()->ended_at->toIso8601String())->toBe('2026-12-13T10:03:00+00:00')
        ->and($worker->ended_at->toIso8601String())->toBe('2026-12-13T10:03:00+00:00');

    // A stop request that came after the last step is settled a moment later, from the report as it is saved.
    $this->travel(1)->minute();
    $worker->end('stopped', $worker->fresh()->report, now());
    expect($run->fresh()->status)->toBe('stopped')
        ->and($run->fresh()->report['execution_target'])->toBe(['kind' => 'orb', 'finished_at' => '2026-12-13T10:03:00+00:00', 'result' => 'stopped'])
        ->and($run->fresh()->ended_at->toIso8601String())->toBe('2026-12-13T10:03:00+00:00');
});

it('keeps the first moment when two processes end a run at once', function (): void {
    $this->travelTo('2026-12-13 10:03:00');
    $run = workingRun(['execution_target' => ['kind' => 'orb']]);
    $worker = Run::findOrFail($run->id);
    $recovered = false;
    // The recovery gets its turn when the worker is about to write for the first time.
    DB::connection()->beforeExecuting(function (string $query) use ($run, &$recovered): void {
        if (! $recovered && str_starts_with($query, 'update "molly_runs"')) {
            $recovered = true;
            $run->end('failed', $run->report, Carbon::parse('2026-12-13 10:02:00'));
        }
    });

    $worker->end('completed', $worker->report);

    expect($recovered)->toBeTrue()
        ->and($run->fresh()->status)->toBe('completed')
        ->and($run->fresh()->ended_at->toIso8601String())->toBe('2026-12-13T10:02:00+00:00')
        ->and($run->fresh()->report['execution_target'])->toBe(['kind' => 'orb', 'finished_at' => '2026-12-13T10:02:00+00:00', 'result' => 'completed']);
});

it('writes before it reads when a run ends, and reads with a lock', function (): void {
    $run = workingRun();
    // SQLite has no locks in its queries. This shows where Molly asks for one.
    DB::connection()->setQueryGrammar(new class(DB::connection()) extends SQLiteGrammar
    {
        protected function compileLock(Builder $query, $value): string
        {
            return $value === true ? '/* for update */' : '';
        }
    });
    $queries = [];
    DB::listen(function (QueryExecuted $query) use (&$queries): void {
        $queries[] = $query->sql;
    });

    $run->end('completed', []);

    // SQLite lets a second process wait only for a transaction that writes first. MySQL answers a read without a
    // lock from what the transaction read before, and that may be older than the end that another process saved.
    expect($queries[0])->toStartWith('update "molly_runs" set "ended_at"')
        ->and($queries[1])->toMatch('~^select "ended_at" from "molly_runs" .* /\* for update \*/$~');
});

it('ignores an end that a caller passes to create or update', function (): void {
    $ended = ['status' => 'completed', 'ended_at' => '2026-12-13 10:00:00', 'report' => ['ended_at' => '2026-12-13 10:00:00']];
    $run = Run::create(['prompt' => 'Return Hello.', 'workspace' => base_path(), ...$ended]);
    $run->update($ended);

    expect($run->fresh()->ended_at)->toBeNull();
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
