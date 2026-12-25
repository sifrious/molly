<?php

use Sifrious\Molly\Phone\Work\EventLog;

$at = 1798182000000;
$first = ['id' => 'abc-12-show-completed-state', 'title' => 'Show the completed state', 'ticket' => ['key' => 'ABC-12', 'title' => null, 'url' => null], 'events' => [
    ['at' => $at - 240000, 'text' => 'Run started', 'detail' => null, 'tone' => 'plain'],
    ['at' => $at - 180000, 'text' => 'Answer from qwen3-coder:30b, attempt 1', 'detail' => '2,140 tokens in 41 s', 'tone' => 'plain'],
    ['at' => $at - 120000, 'text' => 'Checks finished: failed, attempt 1', 'detail' => 'No test ran.', 'tone' => 'bad'],
    ['at' => $at - 60000, 'text' => 'Run finished: passed', 'detail' => null, 'tone' => 'good'],
]];
$second = ['id' => 'task-12', 'title' => 'Sort tasks by date', 'ticket' => null, 'events' => [['at' => $at - 90000, 'text' => 'Retry scheduled', 'detail' => null, 'tone' => 'warn']]];
$busy = ['events' => array_map(fn (int $minute) => ['at' => $at - $minute * 60000, 'text' => 'Checks started, attempt '.(15 - $minute), 'detail' => null, 'tone' => 'plain'], range(1, 14))] + $first;

$head = fn (string $tick, string $one, string $two) => '<div class="epic-head"><h2 class="label">Event log</h2><div class="row"><label class="row"><input type="checkbox"'.$tick.'> Problems only</label><select class="field log-run" aria-label="Run"><option>Latest 2 runs</option><option'.$one.'>ABC-12 · Show the completed state</option><option'.$two.'>Sort tasks by date</option></select></div></div>';
$row = fn (int $before, string $tone, string $text, string $detail = '', ?string $work = null) => '<tr><td class="nowrap">'.date('H:i:s', intdiv($at, 1000) - $before).' <span class="muted">25 Dec</span></td><td><span class="tone-'.$tone.'">'.$text.'</span>'.($detail === '' ? '' : '<small class="soft block detail-text">'.$detail.'</small>').'</td>'.($work === null ? '' : '<td class="soft">'.$work.'</td>').'</tr>';
$table = fn (string $work, string $rows) => '<div class="table-wrap"><table class="ledger"><thead><tr><th>Time</th><th>Event</th>'.$work.'</tr></thead><tbody>'.$rows.'</tbody></table></div>';
$one = 'ABC-12 · Show the completed state';

return [
    'about' => 'What Molly recorded about the latest runs, the newest event first.',
    'variants' => [
        'every run' => [
            'web' => '<section>'.$head('', '', '').$table('<th>Work</th>', $row(60, 'good', 'Run finished: passed', work: $one).$row(90, 'warn', 'Retry scheduled', work: 'Sort tasks by date').$row(120, 'bad', 'Checks finished: failed, attempt 1', 'No test ran.', $one).$row(180, 'plain', 'Answer from qwen3-coder:30b, attempt 1', '2,140 tokens in 41 s', $one).$row(240, 'plain', 'Run started', work: $one)).'</section>',
            'native' => new EventLog([$first, $second]),
        ],
        'problems of one run' => [
            'web' => '<section>'.$head(' checked', ' selected', '').$table('', $row(120, 'bad', 'Checks finished: failed, attempt 1', 'No test ran.')).'</section>',
            'native' => new EventLog([$first, $second], $first['id'], true),
        ],
        'nothing matches' => [
            'web' => '<section>'.$head(' checked', '', ' selected').$table('', '<tr><td colspan="3" class="muted">No events match.</td></tr>').'</section>',
            'native' => new EventLog([$first, ['events' => []] + $second], $second['id'], true),
        ],
        'more than 12' => [
            'web' => null,
            'native' => new EventLog([$busy, $second], $busy['id']),
        ],
        'all of them' => [
            'web' => null,
            'native' => new EventLog([$busy, $second], $busy['id'], all: true),
        ],
    ],
];
