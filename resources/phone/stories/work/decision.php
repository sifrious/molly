<?php

use Sifrious\Molly\Phone\Work\Decision;

$now = 1798182000000;
$item = fn (string $kind, string $id, array $with = []) => ['key' => "{$kind}:{$id}", 'kind' => $kind, 'id' => $id, 'decision' => null, ...$with];
$evidence = fn (array $with = []) => ['question' => null, 'retry' => null, 'files' => [], 'links' => [['label' => 'Task and attempts', 'href' => '/molly/tasks/12']], ...$with];
$question = ['id' => 'tests', 'title' => 'Tests', 'text' => 'Which test proves that it works?', 'help' => 'Name one test file and what it checks.'];

$stack = fn (string $body) => '<div class="stack">'.$body.'</div>';
$button = fn (string $label, bool $ghost = false, bool $off = false) => '<button type="button" class="button'.($ghost ? ' ghost' : '').'"'.($off ? ' disabled' : '').'>'.$label.'</button>';
$aside = fn (string $label = 'Set aside', bool $off = false) => $button($label, true, $off);
$hint = fn (string $text) => '<p class="hint" style="margin:0">'.$text.'</p>';
$links = '<ul style="margin:0;padding-left:18px"><li><a href="/molly/tasks/12">Task and attempts</a></li></ul>';
$run = fn (string $note) => $stack('<label>Note</label><textarea class="field" rows="4">'.$note.'</textarea>'.$hint('Needed when you reject the change. Say what is wrong with it.').'<div class="row">'.$button('Accept').$button('Reject', true, $note === '').$aside().'</div>'.$hint('Molly saves your decision. It does not apply the change, commit it, or run the loop again.'));
$lock = fn (string $label, bool $off) => $stack('<label>Files the implementation may change</label><textarea class="field" rows="4">app/Status.php</textarea>'.$hint('One path per line. Molly runs the test once before locking it, so this can take a minute.').'<div class="row">'.$button($label, off: $off).$aside(off: $off).'</div>'.$links);
$retry = fn (string $text, bool $off) => $stack('<p style="margin:0">'.$text.'</p><div class="row">'.$button('Retry', off: $off).$aside().'</div>'.$links);
$used = '1 of 3 attempts used.';
$spent = '3 of 3 attempts used. Raise molly.max_attempts to try again.';

return [
    'about' => 'What a person can decide about an item, which depends on its kind.',
    'variants' => [
        'a run' => [
            'web' => $run(''),
            'native' => new Decision($item('run', 'abc-12'), $evidence(), $now),
        ],
        'a run, with a note' => [
            'web' => $run('The test does not cover an open task.'),
            'native' => new Decision($item('run', 'abc-12'), $evidence(), $now, 'The test does not cover an open task.'),
        ],
        'a plan question' => [
            'web' => $stack('<label><strong>'.$question['text'].'</strong></label><textarea class="field" rows="5" required></textarea>'.$hint($question['help']).'<div class="row">'.$button('Save answer').$aside().'</div><ul style="margin:0;padding-left:18px"><li><a href="/molly/plans/7">The whole plan</a></li></ul>'),
            'native' => new Decision($item('plan', '7'), $evidence(['question' => $question, 'links' => [['label' => 'The whole plan', 'href' => '/molly/plans/7']]]), $now),
        ],
        'a task to approve' => [
            'web' => $stack('<p style="margin:0">Approving records that you accept the change. Molly does not commit it or open a pull request.</p><div class="row">'.$button('Approve').$aside().'</div>'.$links),
            'native' => new Decision($item('task', '12', ['action' => 'approve']), $evidence(), $now),
        ],
        'a test to lock' => [
            'web' => $lock('Lock the test', false),
            'native' => new Decision($item('task', '12', ['action' => 'lock']), $evidence(['files' => ['app/Status.php']]), $now),
        ],
        'locking the test' => [
            'web' => $lock('Running the test', true),
            'native' => new Decision($item('task', '12', ['action' => 'lock']), $evidence(['files' => ['app/Status.php']]), $now, busy: true),
        ],
        'a task to retry' => [
            'web' => $retry($used, false),
            'native' => new Decision($item('task', '12', ['action' => 'retry']), $evidence(['retry' => ['allowed' => true, 'text' => $used]]), $now),
        ],
        'no attempts left' => [
            'web' => $retry($spent, true),
            'native' => new Decision($item('task', '12', ['action' => 'retry']), $evidence(['retry' => ['allowed' => false, 'text' => $spent]]), $now),
        ],
        'a ticket in review' => [
            'web' => $stack('<div class="row">'.$aside('I have dealt with it').'</div>'),
            'native' => new Decision($item('ticket', 'ABC-13'), $evidence(['links' => []]), $now),
        ],
        'accepted' => [
            'web' => $stack('<p style="margin:0"><strong>You accepted it</strong> 20 min ago.</p>'.$button('Reopen', true)),
            'native' => new Decision($item('run', 'abc-12', ['decision' => ['choice' => 'accepted', 'note' => null, 'at' => $now - 1200000]]), $evidence(), $now),
        ],
        'rejected, with a note' => [
            'web' => $stack('<p style="margin:0"><strong>You rejected it</strong> 2 h ago.</p><p class="request" style="margin:0">The test does not cover an open task.</p>'.$button('Reopen', true)),
            'native' => new Decision($item('run', 'abc-12', ['decision' => ['choice' => 'rejected', 'note' => 'The test does not cover an open task.', 'at' => $now - 7200000]]), $evidence(), $now),
        ],
        'set aside' => [
            'web' => $stack('<p style="margin:0"><strong>You set it aside</strong> 3 d ago.</p>'.$button('Reopen', true)),
            'native' => new Decision($item('run', 'abc-12', ['decision' => ['choice' => 'set_aside', 'note' => null, 'at' => $now - 3 * 86400000]]), $evidence(), $now),
        ],
    ],
];
