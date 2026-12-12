<?php

use Sifrious\Molly\Models\Task;

it('returns the run settings a task overrides', function (?array $snapshot, array $expected) {
    expect((new Task(['context_snapshot' => $snapshot]))->settingsOverrides())->toBe($expected);
})->with([
    'overrides' => [['settings_overrides' => ['loop' => ['max_iterations' => 2]]], ['loop' => ['max_iterations' => 2]]],
    'no snapshot' => [null, []],
    'a snapshot without overrides' => [['seed' => 'creation-snapshot'], []],
    'overrides that are not an array' => [['settings_overrides' => 'fast'], []],
]);
