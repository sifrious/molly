<?php

use Sifrious\Molly\Phone\Work\WorkNow;

$local = ['name' => 'qwen3-coder:30b', 'kind' => 'local', 'label' => 'Local model', 'detail' => 'qwen3-coder:30b in Ollama on this machine.', 'orb' => null];
$now = 1798182000000;

return [
    'about' => 'One run in progress: its step, what Molly does in it, who writes the change and what the last checks found.',
    'variants' => [
        'writing a second attempt' => [
            'web' => '<section><h3 class="epic-title"><a href="/molly/tickets/ABC-12" title="Status page shows completed work">ABC-12</a> Show the completed state</h3><p class="soft" style="margin:4px 0 0">Status page shows completed work</p><ol class="steps"><li class="done">Prepare</li><li class="current" aria-current="step">Write</li><li>Check</li><li>Finish</li></ol><p style="margin:0 0 6px"><strong>Repairing the change with qwen3-coder:30b</strong><span class="muted"> · attempt 2 · running for 7 min</span></p><span title="qwen3-coder:30b in Ollama on this machine."><span class="chip writer-local">Local model</span> qwen3-coder:30b</span><details class="problem"><summary>Test run unconfirmed</summary>test_run_unconfirmed: The test process ended without a result.</details></section>',
            'native' => new WorkNow(['title' => 'Show the completed state', 'url' => null, 'ticket' => ['key' => 'ABC-12', 'title' => 'Status page shows completed work', 'url' => '/molly/tickets/ABC-12'], 'step' => 'Write', 'doing' => 'Repairing the change with qwen3-coder:30b', 'attempt' => 2, 'startedAt' => $now - 7 * 60000, 'writer' => $local, 'problems' => ['test_run_unconfirmed: The test process ended without a result.']], $now),
        ],
        'a saved task that just started' => [
            'web' => '<section><h3 class="epic-title"><a href="/molly/tasks/12">Sort tasks by date</a></h3><p style="margin:0 0 6px"><strong>Starting</strong><span class="muted"> · running for under 1 min</span></p><span title="Runs in the cloud through the Amp command-line tool. Amp picks the model."><span class="chip writer-cloud">Cloud model</span> Amp<small class="muted block">On the Orb review</small></span></section>',
            'native' => new WorkNow(['title' => 'Sort tasks by date', 'url' => '/molly/tasks/12', 'ticket' => null, 'step' => null, 'doing' => 'Starting', 'attempt' => null, 'startedAt' => $now - 20000, 'writer' => ['name' => 'Amp', 'kind' => 'cloud', 'label' => 'Cloud model', 'detail' => 'Runs in the cloud through the Amp command-line tool. Amp picks the model.', 'orb' => 'review'], 'problems' => []], $now),
        ],
    ],
];
