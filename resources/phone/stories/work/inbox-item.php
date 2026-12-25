<?php

use Sifrious\Molly\Phone\Work\InboxItem;

$now = 1798182000000;
$nothing = ['request' => null, 'acceptance' => [], 'problems' => [], 'diff' => null, 'diffSource' => null, 'checks' => [], 'facts' => [], 'question' => null, 'retry' => null, 'files' => [], 'links' => []];
$run = ['key' => 'run:abc-12', 'kind' => 'run', 'id' => 'abc-12', 'need' => 'review', 'group' => 'ABC-12', 'ticket' => ['key' => 'ABC-12', 'title' => 'Status page shows completed work', 'url' => '/molly/tickets/ABC-12'], 'title' => 'Show the completed state', 'why' => 'The checks ran, but the loop could not confirm each test.', 'since' => $now - 5400000, 'decision' => null,
    'writer' => ['name' => 'qwen3-coder:30b', 'kind' => 'local', 'label' => 'Local model', 'detail' => 'qwen3-coder:30b in Ollama on this machine.', 'orb' => null]];
$evidence = [...$nothing,
    'request' => 'Show the completed state on the status page.',
    'acceptance' => ['A completed task shows Passed.', 'An open task shows Open.'],
    'problems' => ['test_run_unconfirmed: The test process ended without a result.'],
    'diffSource' => 'The change the checks ran against, from attempt 2. The loop commits nothing, and it does not record whether someone already applied this change.',
    'diff' => "diff --git a/app/Status.php b/app/Status.php\n--- a/app/Status.php\n+++ b/app/Status.php\n@@ -10,1 +10,1 @@\n-        return 'Open';\n+        return \$this->task->label();\n",
    'checks' => [
        ['name' => 'vendor/bin/pint --test', 'passed' => true, 'result' => 'Exit 0', 'output' => ''],
        ['name' => 'vendor/bin/pest tests/StatusTest.php', 'passed' => false, 'result' => 'Timed out', 'output' => "PASS  Tests\\StatusTest\n  it shows an open task"],
    ],
    'facts' => [['name' => 'Files it may change', 'value' => 'app/Status.php'], ['name' => 'Protected tests', 'value' => 'tests/StatusTest.php'], ['name' => 'Attempts', 'value' => '2']],
];
$plan = [...$run, 'key' => 'plan:7:tests', 'kind' => 'plan', 'id' => '7', 'need' => 'answer', 'group' => 'Plans', 'ticket' => null, 'title' => 'Filter tasks by status', 'why' => 'The plan waits for an answer.', 'writer' => null];
$ticket = [...$plan, 'key' => 'ticket:ABC-13', 'kind' => 'ticket', 'id' => 'ABC-13', 'need' => 'review', 'group' => 'In review in Linear', 'why' => 'The ticket is in review in Linear.', 'since' => null];

return [
    'about' => 'One item of the inbox: the decision it waits for, the change and what the checks said.',
    'variants' => [
        'a run to review' => [
            'web' => null,
            'native' => new InboxItem($run, $evidence, '/molly/needs-you', $now, 2, 3, '/molly/needs-you/run/abc-11', '/molly/needs-you/run/abc-13'),
        ],
        'a plan question' => [
            'web' => null,
            'native' => new InboxItem($plan, [...$nothing, 'request' => 'Let people filter the task list by status.', 'question' => ['id' => 'tests', 'title' => 'Tests', 'text' => 'Which test proves that it works?', 'help' => 'Name one test file and what it checks.'], 'facts' => [['name' => 'Answers saved', 'value' => '2']], 'links' => [['label' => 'The whole plan', 'href' => '/molly/plans/7']]], '/molly/needs-you', $now, 1, 1),
        ],
        'a ticket in review' => [
            'web' => null,
            'native' => new InboxItem($ticket, [...$nothing, 'facts' => [['name' => 'Status', 'value' => 'In Review']], 'links' => [['label' => 'Review it in Linear', 'href' => '/molly/tickets/ABC-13']]], '/molly/needs-you', $now, 1, 1),
        ],
        'already rejected' => [
            'web' => null,
            'native' => new InboxItem([...$run, 'decision' => ['choice' => 'rejected', 'note' => 'The test does not cover an open task.', 'at' => $now - 1200000]], $evidence, '/molly/needs-you', $now),
        ],
    ],
];
