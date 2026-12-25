<?php

use Sifrious\Molly\Phone\Work\InboxGroup;

$now = 1798182000000;
$local = ['name' => 'qwen3-coder:30b', 'kind' => 'local', 'label' => 'Local model', 'detail' => 'qwen3-coder:30b in Ollama on this machine.', 'orb' => null];
$ticket = ['key' => 'ABC-12', 'title' => 'Status page shows completed work', 'url' => '/molly/tickets/ABC-12'];
$run = fn (int $number, array $with = []) => [...['key' => "run:abc-12-{$number}", 'kind' => 'run', 'id' => "abc-12-{$number}", 'need' => 'review', 'title' => "Show state {$number}", 'why' => 'The checks ran, but the loop could not confirm each test.', 'since' => $now - 45 * 60000 * $number, 'writer' => $local, 'url' => "/molly/needs-you/run/abc-12-{$number}"], ...$with];
$runs = array_map($run, range(1, 6));

$head = fn (string $title, string $count, string $actions = '') => '<div class="epic-head"><div><h2 class="epic-title">'.$title.'</h2><span class="muted">'.$count.'</span></div>'.$actions.'</div>';
$table = fn (string $rows) => '<div class="table-wrap"><table class="ledger inbox"><thead><tr><th>Needs</th><th>Work</th><th>Written by</th><th>Waiting</th></tr></thead><tbody>'.$rows.'</tbody></table></div>';
$row = fn (string $need, string $label, string $url, string $title, string $why, string $writer, string $waiting) => '<tr><td><span class="chip need-'.$need.'">'.$label.'</span></td><td><a class="key" style="white-space:normal" href="'.$url.'">'.$title.'</a><small class="block soft">'.$why.'</small></td><td>'.$writer.'</td><td class="nowrap">'.$waiting.'</td></tr>';
$written = '<span title="qwen3-coder:30b in Ollama on this machine."><span class="chip writer-local">Local model</span> qwen3-coder:30b</span>';
$rows = fn (int $count) => implode('', array_map(fn (int $number, string $waiting) => $row('review', 'Review', "/molly/needs-you/run/abc-12-{$number}", "Show state {$number}", 'The checks ran, but the loop could not confirm each test.', $written, $waiting), range(1, $count), array_slice(['45 min', '1 h', '2 h', '3 h', '3 h', '4 h'], 0, $count)));
$linked = '<a href="/molly/tickets/ABC-12">ABC-12</a> Status page shows completed work';
$both = '<div class="row"><button type="button" class="button ghost">Accept all %1$d</button><button type="button" class="button ghost">Set all aside</button></div>';
$sure = fn (string $question) => '<div class="row" role="alert"><span>'.$question.'</span><button type="button" class="button">Yes</button><button type="button" class="button ghost">No</button></div>';

return [
    'about' => 'The items of one ticket or one kind that wait for a decision.',
    'variants' => [
        'more than five runs of a ticket' => [
            'web' => '<section>'.$head($linked, '6 items', sprintf($both, 6)).$table($rows(5)).'<button type="button" class="button ghost more">Show all 6</button></section>',
            'native' => new InboxGroup('ABC-12', $runs, $now, $ticket),
        ],
        'all of them' => [
            'web' => '<section>'.$head($linked, '6 items', sprintf($both, 6)).$table($rows(6)).'<button type="button" class="button ghost more">Show latest 5</button></section>',
            'native' => new InboxGroup('ABC-12', $runs, $now, $ticket, true),
        ],
        'before accepting together' => [
            'web' => '<section>'.$head($linked, '2 items', $sure('Accept 2 changes without opening them?')).$table($rows(2)).'</section>',
            'native' => new InboxGroup('ABC-12', array_slice($runs, 0, 2), $now, $ticket, choice: 'accepted'),
        ],
        'before setting aside together' => [
            'web' => '<section>'.$head($linked, '2 items', $sure('Set aside 2 changes without opening them?')).$table($rows(2)).'</section>',
            'native' => new InboxGroup('ABC-12', array_slice($runs, 0, 2), $now, $ticket, choice: 'set_aside'),
        ],
        'a failed task and one to approve' => [
            'web' => '<section>'.$head('Saved tasks', '2 items').$table($row('fix', 'Fix or retry', '/molly/needs-you/task/12', 'Sort tasks by date', 'The last attempt failed.', $written, '45 min').$row('approve', 'Approve', '/molly/needs-you/task/11', 'Show the completed state', 'The required checks passed. Molly waits for your approval before a pull request.', $written, '2 h')).'</section>',
            'native' => new InboxGroup('Saved tasks', [
                $run(1, ['key' => 'task:12:1', 'kind' => 'task', 'id' => '12', 'need' => 'fix', 'title' => 'Sort tasks by date', 'why' => 'The last attempt failed.', 'url' => '/molly/needs-you/task/12']),
                $run(3, ['key' => 'task:11:1', 'kind' => 'task', 'id' => '11', 'need' => 'approve', 'title' => 'Show the completed state', 'why' => 'The required checks passed. Molly waits for your approval before a pull request.', 'url' => '/molly/needs-you/task/11']),
            ], $now),
        ],
        'a ticket with no writer' => [
            'web' => '<section>'.$head('In review in Linear', '1 item').$table($row('review', 'Review', '/molly/needs-you/ticket/ABC-13', 'ABC-13 Filter tasks by status', 'The ticket is in review in Linear.', '—', '—')).'</section>',
            'native' => new InboxGroup('In review in Linear', [$run(1, ['key' => 'ticket:ABC-13', 'kind' => 'ticket', 'id' => 'ABC-13', 'title' => 'Filter tasks by status', 'why' => 'The ticket is in review in Linear.', 'since' => null, 'writer' => null, 'url' => '/molly/needs-you/ticket/ABC-13'])], $now),
        ],
    ],
];
