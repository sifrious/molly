<?php

use Sifrious\Molly\Phone\Runs\Probe;

$before = [
    'key' => 'c1',
    'name' => 'The owned diff',
    'prints' => 'Counts code, comment, and blank lines in the configured application paths. The report includes file totals and breakdowns by path and extension.',
    'status' => 'ok',
    'skip_reason' => null,
    'metrics' => ['code_lines' => 412, 'comment_lines' => 30, 'files' => 14, 'by_extension' => ['php' => 412]],
    'headline' => 'owned diff: 412 lines across 14 files',
    'hand_verify' => 'find app -name "*.php" | xargs wc -l',
    'caveats' => ['Line counts do not establish design quality.'],
    'notes' => ['A line that holds only a brace counts as code.'],
    'warnings' => [],
];
$after = [...$before, 'metrics' => ['code_lines' => 420, 'comment_lines' => 30, 'files' => 14, 'by_extension' => ['php' => 420]], 'headline' => 'owned diff: 420 lines across 14 files', 'warnings' => ['One configured path does not exist: app/Domain.']];
$skipped = [
    'key' => 'c4',
    'name' => 'The hotspots',
    'prints' => 'Lists commit counts alongside current code lines for frequently changed PHP files in the configured application paths.',
    'status' => 'skipped',
    'skip_reason' => 'Git history is not available in the measured workspace.',
    'metrics' => null,
    'headline' => null,
    'hand_verify' => 'git log --name-only -- app',
    'caveats' => ['Churn counts commits that touch a path, not the number of changed lines.'],
    'notes' => [],
    'warnings' => [],
];
$failed = [...$skipped, 'status' => 'error', 'skip_reason' => 'git log ended with exit code 128.'];
$sample = fn (string $key, array $before, array $after) => [
    'web' => "@include('molly::probe', ".var_export(['probeKey' => $key, 'before' => $before, 'after' => $after], true).')',
    'native' => new Probe($key, $before, $after),
];

return [
    'about' => 'One Clever measurement before and after the change, with its warnings and limitations.',
    'variants' => [
        'measured' => $sample('c1', $before, $after),
        'skipped before, error after' => $sample('c4', $skipped, $failed),
        'only before' => $sample('c1', $before, []),
    ],
];
