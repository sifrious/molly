<?php

use Sifrious\Molly\Journal\JournalRenderer;

it('opens the Pest section with the sentence of the isolation', function (array $verification, string $sentence) {
    $lines = (new JournalRenderer)->verification($verification);

    expect(array_slice($lines, 0, 4))->toBe(['#### Pest verification', '', $sentence, ''])
        ->and($lines)->toContain('- Status: '.($verification['status'] ?? 'Not recorded'));
})->with([
    'a container' => [['status' => 'passed', 'isolation' => 'container'], 'Pest passed in a Linux container, with Landlock inside.'],
    'Landlock' => [['status' => 'failed', 'isolation' => 'landlock'], 'Pest failed in the Landlock sandbox of this computer.'],
    'without isolation' => [['status' => 'passed', 'isolation' => 'none'], "Pest passed without isolation: the code ran with your user's permissions."],
    'a run from before the isolation was recorded' => [['status' => 'passed'], 'Pest passed. Whether it was isolated is not recorded.'],
    'no run' => [[], 'Pest did not run.'],
]);
