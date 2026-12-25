<?php

use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\Work\Inbox;

$now = 1798182000000;
$local = ['name' => 'qwen3-coder:30b', 'kind' => 'local', 'label' => 'Local model', 'detail' => 'qwen3-coder:30b in Ollama on this machine.', 'orb' => null];
$ticket = ['key' => 'ABC-12', 'title' => 'Status page shows completed work', 'url' => '/molly/tickets/ABC-12'];
$run = fn (int $number, array $with = []) => [...['key' => "run:abc-12-{$number}", 'kind' => 'run', 'id' => "abc-12-{$number}", 'need' => 'review', 'group' => 'ABC-12', 'ticket' => $ticket, 'title' => "Show state {$number}", 'why' => 'The checks ran, but the loop could not confirm each test.', 'since' => $now - 3600000 * $number, 'writer' => $local, 'url' => "/molly/needs-you/run/abc-12-{$number}", 'decision' => null], ...$with];
$decided = fn (int $number, string $choice, ?string $note) => $run($number, ['decision' => ['choice' => $choice, 'note' => $note, 'at' => $now - 600000 * $number]]);
$open = [
    $run(1),
    $run(2),
    $run(3, ['key' => 'plan:7:tests', 'kind' => 'plan', 'id' => '7', 'need' => 'answer', 'group' => 'Plans', 'ticket' => null, 'title' => 'Filter tasks by status', 'why' => 'The plan waits for an answer.', 'writer' => null, 'url' => '/molly/needs-you/plan/7']),
];
$done = [$decided(4, 'accepted', null), $decided(5, 'rejected', 'The test does not cover an open task.'), $decided(6, 'set_aside', null)];
$nav = [['label' => 'Needs you', 'press' => Press::open('/molly/needs-you'), 'current' => true, 'count' => 3], ['label' => 'Status', 'press' => Press::open('/molly/status'), 'current' => false]];

return [
    'about' => 'Everything that waits for a person, by ticket or kind, and what was decided already.',
    'variants' => [
        'three waiting' => [
            'web' => null,
            'native' => new Inbox(['items' => [...$open, ...$done], 'error' => null], $now, nav: $nav),
        ],
        'only what needs an answer' => [
            'web' => null,
            'native' => new Inbox(['items' => $open, 'error' => null], $now, 'answer', nav: $nav),
        ],
        'before accepting a group' => [
            'web' => null,
            'native' => new Inbox(['items' => $open, 'error' => null], $now, choices: ['ABC-12' => 'accepted'], nav: $nav),
        ],
        'all clear' => [
            'web' => null,
            'native' => new Inbox(['items' => [], 'error' => null], $now, nav: $nav),
        ],
        'the tasks cannot be read' => [
            'web' => null,
            'native' => new Inbox(['items' => [], 'error' => 'Saved tasks and plans could not be read. Run php artisan migrate.'], $now, nav: $nav),
        ],
    ],
];
