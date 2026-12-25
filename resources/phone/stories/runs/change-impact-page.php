<?php

use Sifrious\Molly\Phone\Runs\ChangeImpactPage;

$item = ['id' => 'node-status', 'type' => 'enum', 'key' => 'App\\Enums\\Status', 'change' => 'changed', 'fields' => ['cases' => 3], 'freshness' => 'current', 'verification' => 'verified', 'source_path' => 'app/Enums/Status.php', 'source_url' => null];

return [
    'about' => 'The page for the change impact overlay.',
    'variants' => [
        'one change' => [
            'web' => null,
            'native' => new ChangeImpactPage([
                'version' => 'graph-delta-view-1',
                'provenance' => ['pack_hash' => 'abc123def456', 'package' => 'example/tasks'],
                'sections' => ['changed_directly' => [$item], 'affected_context' => [], 'tests_contracts' => [], 'unknown_impact' => [], 'visual_changes' => []],
            ]),
        ],
    ],
];
