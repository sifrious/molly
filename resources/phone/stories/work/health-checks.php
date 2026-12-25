<?php

use Sifrious\Molly\Phone\Work\HealthChecks;

$health = [
    ['name' => 'Git', 'status' => 'passed', 'message' => 'The workspace is a Git repository.'],
    ['name' => 'Model', 'status' => 'unknown', 'message' => 'Molly did not load the model to check it.'],
    ['name' => 'Queue worker', 'status' => 'failed', 'message' => 'No worker has taken a task in the last hour.'],
];
$row = fn (string $status, string $label, string $name, string $message) => "<li><span class=\"name\">{$name}</span><span class=\"value\"><span class=\"chip check-{$status}\">{$label}</span></span><span class=\"more-text\">{$message}</span></li>";
$plate = fn (string $button, string $body) => '<section class="plate"><div class="plate-head"><h2 class="label">Health checks</h2>'.$button.'</div><div class="plate-body">'.$body.'</div></section>';
$rows = '<ul class="records">'.$row('failed', 'Failed', 'Queue worker', 'No worker has taken a task in the last hour.').$row('unknown', 'Unknown', 'Model', 'Molly did not load the model to check it.').'</ul><details><summary>1 passed</summary><ul class="records">'.$row('passed', 'Passed', 'Git', 'The workspace is a Git repository.').'</ul></details>';
$foot = '<p class="muted" style="margin-bottom:0">Unknown means Molly did not measure it. <a href="/molly/readiness">Check another workspace</a></p>';

return [
    'about' => 'Whether this machine is ready for more work. What failed or was not measured comes first.',
    'variants' => [
        'the first reading' => [
            'web' => $plate('<button type="button" class="button ghost" disabled>Check again</button>', '<p class="muted">Running the checks.</p><ul class="records"></ul>'),
            'native' => new HealthChecks(null, '/molly/readiness'),
        ],
        'one of each' => [
            'web' => $plate('<button type="button" class="button ghost">Check again</button>', $rows.$foot),
            'native' => new HealthChecks($health, '/molly/readiness'),
        ],
        'checking again' => [
            'web' => $plate('<button type="button" class="button ghost" disabled>Checking</button>', $rows.$foot),
            'native' => new HealthChecks($health, '/molly/readiness', true),
        ],
    ],
];
