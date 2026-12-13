<?php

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
