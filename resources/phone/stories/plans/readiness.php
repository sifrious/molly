<?php

use Sifrious\Molly\Phone\Plans\Readiness;

$checks = [
    ['name' => 'Run history', 'status' => 'unknown', 'code' => 'database_write_not_probed', 'message' => 'The readiness page checked that the task and run tables exist and did not write a row. Run php artisan molly:doctor to insert and roll back one plan row.'],
    ['name' => 'Git', 'status' => 'passed', 'code' => 'git_ready', 'message' => 'Git is available at /usr/bin/git.'],
];

return [
    'about' => 'The checks of one workspace, failed first.',
    'variants' => [
        'a failed check' => [
            'web' => null,
            'native' => new Readiness('/srv/status-app', false, [['name' => 'Pest', 'status' => 'failed', 'code' => 'pest_missing', 'message' => 'Install Pest in the workspace before running a task.'], ...$checks]),
        ],
        'no failed checks' => [
            'web' => null,
            'native' => new Readiness('/srv/status-app', true, $checks),
        ],
        'workspace not found' => [
            'web' => null,
            'native' => new Readiness('/srv/missing', error: 'WORKSPACE_INVALID: /srv/missing is not an existing directory. Choose the Laravel project root.'),
        ],
    ],
];
