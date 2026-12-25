<?php

use Sifrious\Molly\Phone\Runs\Run;

$id = '51c0e2b4-7d18-4f6d-a3a5-90b7c6d5e4f3';
$task = '9b1f7a52-0c3e-4a6e-8d21-5f0f3c7e1a10';
$old = str_repeat('0a', 32);
$new = str_repeat('1b', 32);
$measured = fn (int $lines) => ['status' => 'ok', 'probes' => [[
    'key' => 'c1', 'name' => 'The owned diff', 'prints' => 'Counts code, comment, and blank lines in the configured application paths.', 'status' => 'ok', 'skip_reason' => null,
    'metrics' => ['code_lines' => $lines, 'files' => 14], 'headline' => "owned diff: {$lines} lines across 14 files", 'hand_verify' => 'find app -name "*.php" | xargs wc -l',
    'caveats' => ['Line counts do not establish design quality.'], 'notes' => [], 'warnings' => [],
]]];
$captured = fn (string $hash) => [
    'status' => 'captured', 'captured_at' => '2026-09-03T10:15:00+00:00', 'preview' => ['status' => 'unavailable', 'reason' => 'No local preview renderer is configured.'],
    'files' => [
        ['path' => 'app/Enums/Status.php', 'sha256' => $hash, 'component' => null],
        ['path' => 'resources/views/components/status.blade.php', 'sha256' => null, 'component' => ['id' => 'blade:status', 'kind' => 'blade_component']],
    ],
];
$pass = fn (string $evidence) => ['status' => 'pass', 'evidence' => $evidence];
$completed = [
    'summary' => 'Added the completed case and showed it on the task page.',
    'mode' => 'parallel',
    'review' => [
        'checks' => ['A' => $pass('The label is read from the enum.'), 'B' => $pass('No file reads or writes changed.'), 'C' => $pass('No route or command changed.'), 'D' => $pass('No call depends on another running first.'), 'E' => $pass('No interface was added.'), 'F' => ['status' => 'finding', 'evidence' => 'The match in Status repeats a label.'], 'G' => $pass('No package or cache was added.')],
        'findings' => [['path' => 'app/Enums/Status.php', 'line' => 18, 'severity' => 'advisory', 'classification' => 'duplication', 'problem' => 'Two cases repeat the same label.', 'recommendation' => 'Return the label from one match arm.']],
    ],
    'complexity_before' => $measured(412),
    'complexity_after' => $measured(420),
    'verification' => ['status' => 'passed', 'isolation' => 'landlock', 'tests' => 3, 'assertions' => 7, 'output' => "PASS  tests/StatusTest.php\n  it shows the completed state\n\nTests: 3 passed (7 assertions)"],
    'changes' => [['path' => 'app/Enums/Status.php', 'status' => 'modified', 'before_hash' => $old, 'after_hash' => $new], ['path' => 'resources/views/components/status.blade.php', 'status' => 'added', 'before_hash' => null, 'after_hash' => $new]],
    'components' => ['status' => 'compared', 'changes' => [['id' => 'blade:status', 'kind' => 'blade_component', 'status' => 'added']]],
    'snapshots' => ['before' => $captured($old), 'after' => $captured($new)],
    'execution_target' => [
        'kind' => 'orb', 'target_id' => 'orb-1', 'orb' => ['name' => 'blue-1', 'runtime' => 'ollama', 'model' => 'qwen3-coder:30b'], 'starting_revision' => 'a1b2c3d4e5f6',
        'diff' => ['status' => 'captured', 'sha256' => $new, 'bytes' => 1204], 'result' => 'completed',
    ],
    'branches' => [
        ['kind' => 'verification', 'branch_id' => 'branch-1', 'status' => 'passed', 'execution_target' => 'local', 'provider' => null, 'model' => null, 'started_at' => '2026-09-03T10:14:00Z', 'finished_at' => '2026-09-03T10:14:20Z', 'failure_classification' => null],
        ['kind' => 'review', 'branch_id' => 'branch-2', 'status' => 'passed', 'execution_target' => 'local', 'provider' => 'ollama', 'model' => 'qwen3-coder:30b', 'started_at' => '2026-09-03T10:14:00Z', 'finished_at' => '2026-09-03T10:15:00Z', 'failure_classification' => null],
    ],
];
$failed = [
    'summary' => 'Added the completed case and a completed flag on the task.',
    'error' => 'REVIEW_BLOCKED: One Tarpit finding is blocking.',
    'review' => ['checks' => ['A' => $pass('The label is read from the enum.')], 'findings' => [['path' => 'app/Models/Task.php', 'line' => 40, 'severity' => 'blocking', 'classification' => 'derived_state', 'problem' => 'The completed flag is stored and also worked out from completed_at.', 'recommendation' => 'Read it from completed_at.']]],
    'complexity_before' => ['status' => 'skipped', 'reason' => 'The configured paths do not exist.', 'detail' => ['paths' => ['app']]],
    'verification' => ['status' => 'not_run'],
    'changes_unavailable' => true,
    'components' => ['status' => 'unavailable', 'reason' => 'The final workspace could not be read. Component changes are unknown.'],
    'snapshots' => ['task_creation' => $captured($old), 'before' => $captured($old), 'after' => ['status' => 'unavailable', 'reason' => 'SNAPSHOT_CAPTURE_FAILED: The workspace could not be read.']],
    'advice' => ['reason' => 'This task failed. Inspect its test and Tarpit evidence before choosing whether to retry.', 'recorded_at' => '2026-09-03T10:20:00+00:00'],
];
$stages = fn (array $stages) => array_map(fn (string $label, array $stage) => ['label' => $label, 'status' => $stage[0], 'detail' => $stage[1]], array_keys($stages), array_values($stages));
$asked = ['provider' => 'ollama', 'model' => 'qwen3-coder:30b', 'step' => 'verify', 'question' => 'Why did verification fail?'];
$writer = ['name' => 'qwen3-coder:30b', 'kind' => 'local'];

return [
    'about' => 'Everything one run recorded: its checks, its measurements, its test, its changed files and a way to ask a model about it.',
    'variants' => [
        'completed' => [
            'web' => null,
            'native' => new Run($id, 'completed', '/home/dev/example-app', $completed, $writer, $task, $stages([
                '1. Task & Scope' => ['pass', 'Task '.$task],
                '2. Graph & Context' => ['pass', 'Context assembled'],
                '3. Agentic Loop' => ['pass', 'Status: completed'],
                '4. Verification' => ['pass', '7 checks · 0 blocking'],
                '5. Verdict' => ['pass', 'COMPLETED'],
            ]), [
                ['role' => 'input', 'label' => 'Attempt 1 · patch (Prompt Input)', 'content' => 'Show the completed state. '.str_repeat('Change only the selected files. ', 16)],
                ['role' => 'output', 'label' => 'Model Summary', 'content' => 'Added the completed case and showed it on the task page.'],
            ], ['qwen3-coder:30b', 'qwen3-vl:2b-instruct'], [...$asked, 'question' => 'What changed in the patch?', 'status' => 'ok', 'answer' => 'The patch adds a completed case to app/Enums/Status.php.']),
        ],
        'failed, asking another endpoint' => [
            'web' => null,
            'native' => new Run($id, 'failed', '/home/dev/example-app', $failed, $writer, $task, $stages([
                '1. Task & Scope' => ['pass', 'Task '.$task],
                '2. Graph & Context' => ['pass', 'Context assembled'],
                '3. Agentic Loop' => ['pass', 'Status: failed'],
                '4. Verification' => ['fail', '1 checks · 1 blocking'],
                '5. Verdict' => ['fail', 'FAILED'],
            ]), [
                ['role' => 'error', 'label' => 'Error Output', 'content' => 'REVIEW_BLOCKED: One Tarpit finding is blocking.'],
            ], asked: [...$asked, 'provider' => 'openai_compatible', 'status' => 'unconfigured', 'answer' => 'No model was called. Enter an OpenAI-compatible endpoint URL.'], question: ['provider' => 'openai_compatible', 'step' => 'verify', 'model' => 'gpt-4o-mini', 'question' => 'Why did verification fail?']),
        ],
        'just started' => [
            'web' => null,
            'native' => new Run($id, 'running', '/home/dev/example-app', ['phase' => 'Preparing the workspace.'], ['name' => 'Not recorded', 'kind' => 'unknown'], asked: [...$asked, 'status' => 'error', 'answer' => 'Could not reach local Ollama at http://127.0.0.1:11434.']),
        ],
    ],
];
