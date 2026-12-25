<?php

use Sifrious\Molly\Contracts\DisplayStatus;

/*
 * Tasks from a version before the events were saved have no event in the database. Their status comes
 * from the task itself.
 */

it('gives a task without events the status that the task itself has', function (string $taskStatus, DisplayStatus $expected): void {
    expect(DisplayStatus::withoutEvents($taskStatus, null))->toBe($expected)
        ->and(DisplayStatus::withoutEvents($taskStatus, []))->toBe($expected)
        ->and(DisplayStatus::withoutEvents($taskStatus, ['url' => null, 'merge_sha' => null]))->toBe($expected);
})->with([
    'pending' => ['pending', DisplayStatus::Pending],
    'running' => ['running', DisplayStatus::Running],
    'completed, because nobody can show an approval' => ['completed', DisplayStatus::AwaitingApproval],
    'failed' => ['failed', DisplayStatus::Failed],
    'stopped' => ['stopped', DisplayStatus::Stopped],
    'no status that Molly writes' => ['approved', DisplayStatus::Pending],
]);

it('keeps a recorded pull request and a recorded merge, whatever the task did after them', function (string $taskStatus): void {
    $opened = ['url' => 'https://github.com/sifrious/molly/pull/12', 'number' => 12];

    expect(DisplayStatus::withoutEvents($taskStatus, $opened))->toBe(DisplayStatus::Approved)
        ->and(DisplayStatus::withoutEvents($taskStatus, [...$opened, 'merge_sha' => str_repeat('a', 40)]))->toBe(DisplayStatus::Merged);
})->with(['pending', 'running', 'completed', 'failed', 'stopped']);
