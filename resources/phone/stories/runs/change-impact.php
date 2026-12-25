<?php

use Sifrious\Molly\Phone\Runs\ChangeImpact;

$item = fn (string $id, string $type, string $key, string $change, string $freshness, string $verification, array $fields = [], ?string $path = null, ?string $url = null) => [
    'id' => $id, 'type' => $type, 'key' => $key, 'change' => $change, 'fields' => $fields, 'freshness' => $freshness, 'verification' => $verification, 'source_path' => $path, 'source_url' => $url,
];
$delta = [
    'version' => 'graph-delta-view-1',
    'provenance' => ['pack_hash' => 'abc123def456', 'package' => 'example/tasks', 'exact_version' => '1.4.0', 'repository_revision' => 'a1b2c3d4e5f6', 'documentation_revision' => null],
    'sections' => [
        'changed_directly' => [
            $item('node-status', 'enum', 'App\\Enums\\Status', 'changed', 'current', 'verified', ['cases' => 3, 'before' => ['cases' => ['open', 'closed']], 'after' => ['cases' => ['open', 'closed', 'completed']]], 'app/Enums/Status.php', 'https://example.com/app/Enums/Status.php'),
            $item('node-completed-at', 'migration', 'add_completed_at_to_tasks', 'added', 'current', 'verified', ['columns' => ['completed_at']], 'database/migrations/2026_09_01_000000_add_completed_at_to_tasks.php'),
            $item('node-legacy-badge', 'blade', 'components.legacy-badge', 'removed', 'unavailable', 'blocked'),
        ],
        'affected_context' => [
            $item('node-task-list', 'livewire', 'App\\Livewire\\TaskList', 'changed', 'stale', 'review_required', ['reason' => 'reads Status, which has a new case'], 'app/Livewire/TaskList.php'),
        ],
        'tests_contracts' => [
            $item('node-status-test', 'test', 'tests/StatusTest.php', 'added', 'current', 'verified', ['assertions' => 4], 'tests/StatusTest.php'),
        ],
        'unknown_impact' => [
            $item('node-export', 'service', 'App\\Services\\Export', 'changed', 'unknown', 'unresolved', ['reason' => 'references Task but its relationship to Status is unproven'], 'app/Services/Export.php'),
        ],
        'visual_changes' => [],
    ],
    'before_revision' => 'a1b2c3d4e5f6',
    'after_revision' => 'f6e5d4c3b2a1',
];
$sample = fn (string $section, ?int $selected = null) => [
    'web' => "@include('molly::change-impact', ['delta' => \$delta = \\Sifrious\\Molly\\GraphDelta\\GraphDeltaView::fromArray(".var_export($delta, true)."), 'activeSection' => '{$section}', 'items' => \$delta->sections['{$section}'], 'selected' => \$delta->sections['{$section}'][".var_export($selected, true).'] ?? null])',
    'native' => new ChangeImpact($delta, $section, $delta['sections'][$section][$selected]['id'] ?? null),
];

return [
    'about' => 'What a change touches, one section at a time, with the details of the selected item.',
    'variants' => [
        'changed directly, one item open' => $sample('changed_directly', 0),
        'an item without fields' => $sample('changed_directly', 2),
        'affected context' => $sample('affected_context'),
        'unknown impact' => $sample('unknown_impact', 0),
        'an empty section' => $sample('visual_changes'),
    ],
];
