<?php

use Sifrious\Molly\Phone\Tickets\Selected;

['graph' => $graph, 'byKey' => $byKey] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'One ticket: why it is in its state and what stands around it.',
    'variants' => [
        'blocked, on the critical path' => [
            'web' => '<section class="plate"><div class="plate-head rainbow"><h2 class="label">Selected ticket</h2><span class="chip state-blocked">Blocked</span></div><div class="plate-body"><div class="stack"><div><p class="kicker">ABC-12 · STATUS-03 · critical path</p><h2>Show the failed state</h2></div><p style="margin:0">Linear says it is blocked by ABC-11 (In Progress).</p><p class="soft" style="margin:0">Use the same layout as the completed state.</p><dl><dt>Linear</dt><dd>Backlog</dd><dt>Milestone</dt><dd>M1</dd><dt>Order</dt><dd>3</dd><dt>Blocked by</dt><dd><span><a href="/molly/tickets/ABC-11">ABC-11 STATUS-02</a></span></dd><dt>After</dt><dd>—</dd><dt>Blocks</dt><dd><span><a href="/molly/tickets/ABC-13">ABC-13 STATUS-04</a></span></dd><dt>Before</dt><dd>—</dd></dl><div class="row"><a class="button" href="/molly/tickets/ABC-12">Open record</a><a class="button ghost" href="https://linear.app/example/issue/ABC-12" target="_blank" rel="noreferrer">Linear</a></div></div></div></section>',
            'native' => new Selected($byKey['ABC-12'], $byKey, $graph['critical'], '/molly/tickets'),
        ],
        'waiting on the curated order' => [
            'web' => '<section class="plate"><div class="plate-head rainbow"><h2 class="label">Selected ticket</h2><span class="chip state-waiting">Waiting</span></div><div class="plate-body"><div class="stack"><div><p class="kicker">ABC-14</p><h2>Write the guide to the status page</h2></div><p style="margin:0">Nothing in Linear blocks it, but the curated order puts it after ABC-11 (In Progress).</p><dl><dt>Linear</dt><dd>Todo</dd><dt>Milestone</dt><dd>M2</dd><dt>Order</dt><dd>4</dd><dt>Blocked by</dt><dd>—</dd><dt>After</dt><dd><span><a href="/molly/tickets/ABC-11">ABC-11 STATUS-02</a></span></dd><dt>Blocks</dt><dd>—</dd><dt>Before</dt><dd>—</dd></dl><div class="row"><a class="button" href="/molly/tickets/ABC-14">Open record</a><a class="button ghost" href="https://linear.app/example/issue/ABC-14" target="_blank" rel="noreferrer">Linear</a></div></div></div></section>',
            'native' => new Selected($byKey['ABC-14'], $byKey, $graph['critical'], '/molly/tickets'),
        ],
        'no Linear link' => [
            'web' => null,
            'native' => new Selected(['url' => ''] + $byKey['ABC-11'], $byKey, $graph['critical'], '/molly/tickets'),
        ],
    ],
];
