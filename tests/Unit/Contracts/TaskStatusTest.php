<?php

use Sifrious\Molly\Contracts\TaskStatus;

it('keeps the five words a saved task uses', function (): void {
    expect(array_column(TaskStatus::cases(), 'value'))->toBe(['pending', 'running', 'completed', 'failed', 'stopped']);
});

it('gives a finished attempt one word', function (bool $stopRequested, ?string $runStatus, TaskStatus $expected): void {
    expect(TaskStatus::ofAttempt($stopRequested, $runStatus))->toBe($expected);
})->with(fn (): array => [
    'the run completed' => [false, 'completed', TaskStatus::Completed],
    'the run failed' => [false, 'failed', TaskStatus::Failed],
    'the run stopped without a saved request' => [false, 'stopped', TaskStatus::Stopped],
    'the run never settled' => [false, 'running', TaskStatus::Failed],
    'no run was saved' => [false, null, TaskStatus::Failed],
    'a stop was requested and the run completed' => [true, 'completed', TaskStatus::Stopped],
    'a stop was requested and the run failed' => [true, 'failed', TaskStatus::Stopped],
    'a stop was requested before a run was saved' => [true, null, TaskStatus::Stopped],
]);

it('holds an Orb in every status except completed', function (): void {
    expect(TaskStatus::holdingOrb())->toBe(['pending', 'running', 'failed', 'stopped']);
});
