<?php

use Sifrious\Molly\Factory\FactoryCard;
use Sifrious\Molly\Factory\FactoryProjector;
use Sifrious\Molly\Factory\FactoryRecord;
use Sifrious\Molly\Factory\FactoryRecordKind;
use Sifrious\Molly\Factory\FactoryRecords;
use Sifrious\Molly\Factory\FactorySnapshot;
use Sifrious\Molly\Factory\FactoryState;
use Sifrious\Molly\Factory\LoopJournal;
use Sifrious\Molly\Tests\Support\FactoryFixture;

const ORCHARD = '018f3c2a-0000-7000-8000-00000000aaaa';
const VINEYARD = '018f3c2a-0000-7000-8000-00000000bbbb';

function replayMoment(): DateTimeImmutable
{
    return new DateTimeImmutable(FactoryFixture::read('replay')['observed_at']);
}

/** @param  list<FactoryRecord>|null  $records */
function replaySnapshot(?array $records = null, ?string $workspace = null): FactorySnapshot
{
    return (new FactoryProjector)->project(FactoryRecords::of($records ?? FactoryFixture::records('replay')), replayMoment(), $workspace);
}

function replayCard(string $title, ?FactorySnapshot $snapshot = null): FactoryCard
{
    $cards = array_values(array_filter(($snapshot ?? replaySnapshot())->cards, fn (FactoryCard $card): bool => $card->title === $title));
    expect($cards)->toHaveCount(1, 'One card is titled '.$title);

    return $cards[0];
}

/** @return list<string> */
function problemCodes(FactoryCard $card): array
{
    return array_column($card->problems, 'code');
}

it('gives each card the state its records show', function (string $title, FactoryState $state, string $reason) {
    $card = replayCard($title);

    expect($card->state)->toBe($state)->and($card->reason)->toBe($reason);
})->with([
    'a pending task' => ['queued-task', FactoryState::Queued, 'pending'],
    'a claimed task with a live lease' => ['executing-task', FactoryState::Executing, 'claimed'],
    'a claimed task whose lease expired' => ['abandoned-task', FactoryState::Interrupted, 'lease_expired'],
    'a completed task nobody approved' => ['verified-unapproved', FactoryState::Verified, 'receipts_passed'],
    'a merge without an approval' => ['merged-unapproved', FactoryState::Delivered, 'merged'],
    'an approved and merged task' => ['delivered-task', FactoryState::Delivered, 'merged'],
    'a completed task without a receipt' => ['no-receipt', FactoryState::Unknown, 'verification_receipt_missing'],
    'a receipt for another test digest' => ['stale-receipt', FactoryState::StaleEvidence, 'receipt_test_changed'],
    'a failed attempt and a passing retry' => ['retried-task', FactoryState::Verified, 'receipts_passed'],
    'a stopped task' => ['stopped-task', FactoryState::Interrupted, 'stopped'],
    'a refused start' => ['refused-task', FactoryState::TechnicallyBlocked, 'start_refused'],
    'an authored test that waits for a lock' => ['authoring-task', FactoryState::NeedsYou, 'test_waits_for_lock'],
    'a failed task' => ['failed-task', FactoryState::Failed, 'attempt_failed'],
    'a task whose worker was gone' => ['recovered-task', FactoryState::Interrupted, 'worker_gone'],
    'a loop run that failed and then passed' => ['Say queued: false', FactoryState::Verified, 'verdict_pass'],
    'the same loop task ID in another workspace' => ['Say queued: false in the vineyard', FactoryState::Executing, 'lease_live'],
    'a loop run without a conclusion or a live lease' => ['Stopped half way', FactoryState::Interrupted, 'lease_ended'],
    'a loop run that waits for consent' => ['Waits for consent', FactoryState::NeedsYou, 'awaiting_approval'],
    'a passing loop run a person rejected' => ['Rejected by a person', FactoryState::Failed, 'rejected_by_person'],
    'a journal with a broken chain' => ['Damaged journal', FactoryState::Unknown, 'journal_corrupt'],
    'a cut-off line on a live run' => ['Cut-off line while running', FactoryState::Executing, 'lease_live'],
    'a cut-off line after a conclusion' => ['Cut-off line after PASS', FactoryState::Unknown, 'journal_torn_tail'],
    'a loop document that changed after the run' => ['Checked against older loop records', FactoryState::StaleEvidence, 'loop_document_changed'],
    'checks that did not run' => ['Checks did not run', FactoryState::TechnicallyBlocked, 'verdict_not_run'],
    'checks that could not confirm the change' => ['Checks could not confirm each test', FactoryState::NeedsYou, 'review_required'],
]);

it('covers every state in the fixture', function () {
    $counts = replaySnapshot()->counts;

    expect(array_keys(array_filter($counts)))->toBe(array_column(FactoryState::cases(), 'value'));
});

it('rebuilds the same snapshot from the same records', function () {
    $first = replaySnapshot();
    $second = replaySnapshot();

    expect(json_encode($second->toArray()))->toBe(json_encode($first->toArray()));
});

it('reaches the cold snapshot when the records arrive one at a time, in any order and twice', function (int $seed) {
    $records = FactoryFixture::records('replay');
    $cold = replaySnapshot($records);

    $arrivals = [...$records, ...$records];
    mt_srand($seed);
    shuffle($arrivals);

    $projector = new FactoryProjector;
    $set = FactoryRecords::empty();
    foreach ($arrivals as $record) {
        $set = $set->with($record);
        $step = $projector->project($set, replayMoment());

        expect(array_sum($step->counts))->toBe(count($step->cards));
    }

    expect($projector->project($set, replayMoment())->toArray())->toBe($cold->toArray())
        ->and($set->digest())->toBe(FactoryRecords::of($records)->digest());
})->with([1, 7, 10111]);

it('replays after a restart without a second card or a second attempt', function () {
    $records = FactoryFixture::records('replay');
    $before = replaySnapshot($records);

    // A new process reads every record again and gets a few of them twice.
    $after = replaySnapshot([...array_slice($records, 0, 40), ...$records, ...array_slice($records, 20, 30)]);

    expect($after->toArray())->toBe($before->toArray());
});

it('keeps one card for a task across its attempts', function () {
    $snapshot = replaySnapshot();
    $keys = array_map(fn (FactoryCard $card): string => $card->key, $snapshot->cards);

    expect($keys)->toBe(array_values(array_unique($keys)));

    $retried = replayCard('retried-task', $snapshot);
    expect($retried->runs)->toHaveCount(2)
        ->and(array_column($retried->runs, 'status'))->toBe(['failed', 'completed'])
        ->and(array_column($retried->runs, 'number'))->toBe([1, 2])
        ->and($retried->runId)->toBe($retried->runs[1]['id'])
        ->and($retried->attempt)->toBe(2);

    $loop = replayCard('Say queued: false', $snapshot);
    expect(array_column($loop->runs, 'id'))->toBe(['orc-14-reply-shape-1', 'orc-14-reply-shape-2'])
        ->and(array_column($loop->runs, 'status'))->toBe(['FAIL', 'PASS'])
        ->and($loop->runId)->toBe('orc-14-reply-shape-2');
});

it('keeps the same task ID of two workspaces on two cards', function () {
    $snapshot = replaySnapshot();
    $cards = array_values(array_filter($snapshot->cards, fn (FactoryCard $card): bool => $card->taskId === 'orc-14-reply-shape'));

    expect($cards)->toHaveCount(2)
        ->and(array_map(fn (FactoryCard $card): string => $card->key, $cards))->toEqualCanonicalizing([
            'loop:../../orchard:orc-14-reply-shape',
            'loop:../../vineyard:orc-14-reply-shape',
        ]);
});

it('counts only the cards of the workspace in scope', function (?string $workspace, int $cards) {
    $snapshot = replaySnapshot(workspace: $workspace);

    expect($snapshot->cards)->toHaveCount($cards)
        ->and(array_sum($snapshot->counts))->toBe($cards)
        ->and($snapshot->scope)->toBe($workspace);

    foreach (FactoryState::cases() as $state) {
        expect($snapshot->counts[$state->value])->toBe(count($snapshot->inState($state)));
    }
    foreach ($snapshot->cards as $card) {
        expect($workspace === null || $card->workspace === $workspace)->toBeTrue();
    }
    expect(array_sum(array_column($snapshot->workspaces, 'cards')))->toBe(25);
})->with([
    'every workspace' => [null, 25],
    'the orchard tasks' => [ORCHARD, 11],
    'the vineyard tasks' => [VINEYARD, 3],
    'the orchard loop runs' => ['../../orchard', 6],
    'the vineyard loop runs' => ['../../vineyard', 5],
    'a workspace with no card' => ['/nowhere', 0],
]);

it('orders the cards by state, then newest first, then key', function () {
    $snapshot = replaySnapshot();
    $order = array_flip(array_column(FactoryState::cases(), 'value'));
    $sorted = $snapshot->cards;
    usort($sorted, fn (FactoryCard $a, FactoryCard $b): int => [$order[$a->state->value], $b->updatedAt, $a->key] <=> [$order[$b->state->value], $a->updatedAt, $b->key]);

    expect(array_map(fn (FactoryCard $card): string => $card->key, $snapshot->cards))
        ->toBe(array_map(fn (FactoryCard $card): string => $card->key, $sorted));
});

it('tells approval from delivery', function () {
    $snapshot = replaySnapshot();

    $unapproved = replayCard('verified-unapproved', $snapshot);
    expect($unapproved->approval)->toBe('awaiting')->and($unapproved->delivery)->toBe([]);

    $merged = replayCard('merged-unapproved', $snapshot);
    expect($merged->approval)->toBe('awaiting')
        ->and(array_column($merged->delivery, 'kind'))->toBe(['merge'])
        ->and(problemCodes($merged))->toContain('delivered_without_approval');

    $delivered = replayCard('delivered-task', $snapshot);
    expect($delivered->approval)->toBe('approved')
        ->and(array_column($delivered->delivery, 'kind'))->toBe(['hub_report', 'pull_request', 'merge'])
        ->and(array_column($delivered->delivery, 'ref')[2])->toBe(str_repeat('6', 40))
        ->and($delivered->problems)->toBe([]);

    $accepted = replayCard('Say queued: false', $snapshot);
    expect($accepted->approval)->toBe('approved')->and($accepted->delivery)->toBe([]);

    $rejected = replayCard('Rejected by a person', $snapshot);
    expect($rejected->approval)->toBe('rejected')->and($rejected->decision['note'])->toBe('The reply shape is wrong.');
});

it('does not count an approval that ReadDisplayStatus no longer counts', function () {
    // The files changed after the approval, so the saved status is awaiting approval again.
    $records = array_map(function (FactoryRecord $record): FactoryRecord {
        return $record->kind === FactoryRecordKind::Task && $record->data['nickname'] === 'delivered-task'
            ? new FactoryRecord($record->kind, [...$record->data, 'display_status' => 'awaiting_approval'])
            : $record;
    }, FactoryFixture::records('replay'));

    $card = replayCard('delivered-task', replaySnapshot($records));

    expect($card->approval)->toBe('awaiting')->and(problemCodes($card))->toContain('approval_stale', 'delivered_without_approval');
});

it('shows no approval when no status says one was asked for', function () {
    $records = array_map(function (FactoryRecord $record): FactoryRecord {
        return $record->kind === FactoryRecordKind::Task ? new FactoryRecord($record->kind, array_diff_key($record->data, ['display_status' => true])) : $record;
    }, FactoryFixture::records('replay'));

    expect(replayCard('verified-unapproved', replaySnapshot($records))->approval)->toBeNull();
});

it('keeps the ticket status beside the state and never in it', function () {
    $card = replayCard('delivered-task');
    expect($card->ticket)->toBe('ORC-6')->and($card->ticketStatus)->toBe('In Progress')->and($card->state)->toBe(FactoryState::Delivered);

    $done = array_map(fn (FactoryRecord $record): FactoryRecord => $record->kind === FactoryRecordKind::Ticket
        ? new FactoryRecord($record->kind, [...$record->data, 'key' => 'MME-24', 'status' => 'Done'])
        : $record, FactoryFixture::records('replay'));
    $review = replayCard('Checks could not confirm each test', replaySnapshot($done));

    expect($review->ticket)->toBe('MME-24')->and($review->ticketStatus)->toBe('Done')->and($review->state)->toBe(FactoryState::NeedsYou);
});

it('says which tasks a worker may claim', function (string $title, ?string $claimable) {
    expect(replayCard($title)->claimable)->toBe($claimable);
})->with([
    ['queued-task', 'start'],
    ['failed-task', 'retry'],
    ['stopped-task', 'retry'],
    ['executing-task', null],
    ['verified-unapproved', null],
    ['refused-task', null],
    ['authoring-task', null],
    ['Say queued: false', null],
]);

it('shows damaged and missing records and never counts them as verified', function () {
    $snapshot = replaySnapshot();

    expect(problemCodes(replayCard('Damaged journal', $snapshot)))->toBe(['journal_corrupt'])
        ->and(replayCard('Damaged journal', $snapshot)->problems[0]['text'])->toBe('Line 7 does not follow the line before it.')
        ->and(problemCodes(replayCard('Cut-off line after PASS', $snapshot)))->toBe(['journal_torn_tail'])
        ->and(problemCodes(replayCard('Cut-off line while running', $snapshot)))->toBe(['journal_torn_tail'])
        ->and(problemCodes(replayCard('no-receipt', $snapshot)))->toBe(['verification_receipt_missing'])
        ->and(problemCodes(replayCard('stale-receipt', $snapshot)))->toBe(['receipt_test_changed'])
        ->and(problemCodes(replayCard('abandoned-task', $snapshot)))->toBe(['lease_expired'])
        ->and(array_column($snapshot->problems, 'code'))->toBe(['runs_without_task', 'events_without_task', 'lease_without_run']);

    foreach ([...$snapshot->inState(FactoryState::Verified), ...$snapshot->inState(FactoryState::Delivered)] as $card) {
        expect(array_intersect(problemCodes($card), ['journal_corrupt', 'journal_torn_tail', 'verification_receipt_missing', 'receipt_test_changed']))->toBe([]);
    }
});

it('fails closed however a journal is damaged', function (Closure $damage, string $integrity) {
    $lines = [];
    foreach (FactoryFixture::records('replay') as $record) {
        if ($record->kind === FactoryRecordKind::LoopJournalLine && $record->data['run_id'] === 'orc-14-reply-shape-2') {
            $lines[] = $record->data;
        }
    }
    expect(LoopJournal::read($lines)->integrity)->toBe(LoopJournal::INTACT)->and(LoopJournal::read($lines)->verdict())->toBe('PASS');

    $damaged = $damage($lines);
    $journal = LoopJournal::read($damaged);
    expect($journal->integrity)->toBe($integrity);

    $others = array_filter(FactoryFixture::records('replay'), fn (FactoryRecord $record): bool => ! ($record->kind === FactoryRecordKind::LoopJournalLine && $record->data['run_id'] === 'orc-14-reply-shape-2'));
    $card = replayCard('Say queued: false', replaySnapshot([...$others, ...array_map(fn (array $line): FactoryRecord => new FactoryRecord(FactoryRecordKind::LoopJournalLine, $line), $damaged)]));

    expect($card->state)->toBe(FactoryState::Unknown)->and($card->approval)->toBeNull();
})->with([
    'a line that is not JSON' => [function (array $lines): array {
        $lines[3]['raw'] = '{"phase":';

        return $lines;
    }, LoopJournal::CORRUPT],
    'an edited result' => [function (array $lines): array {
        $lines[6]['raw'] = str_replace('"outcome":"PASS"', '"outcome":"FAIL"', $lines[6]['raw']);

        return $lines;
    }, LoopJournal::CORRUPT],
    'a missing line' => [fn (array $lines): array => [...array_slice($lines, 0, 4), ...array_slice($lines, 5)], LoopJournal::CORRUPT],
    'two lines in each other\'s place' => [function (array $lines): array {
        [$lines[4]['raw'], $lines[5]['raw']] = [$lines[5]['raw'], $lines[4]['raw']];

        return $lines;
    }, LoopJournal::CORRUPT],
    'a list in place of an entry' => [function (array $lines): array {
        $lines[2]['raw'] = '[1,2]';

        return $lines;
    }, LoopJournal::CORRUPT],
    'a conclusion that was cut off and one that follows' => [function (array $lines): array {
        $lines[] = ['run_id' => 'orc-14-reply-shape-2', 'line' => count($lines), 'raw' => '{"phase":"tracker', 'complete' => false];

        return $lines;
    }, LoopJournal::TORN],
]);

it('never reads a verdict past the first damaged line', function () {
    $lines = [];
    foreach (FactoryFixture::records('replay') as $record) {
        if ($record->kind === FactoryRecordKind::LoopJournalLine && $record->data['run_id'] === 'vin-4-corrupt') {
            $lines[] = $record->data;
        }
    }
    $journal = LoopJournal::read($lines);

    expect($journal->integrity)->toBe(LoopJournal::CORRUPT)
        ->and($journal->entries)->toHaveCount(7)
        ->and($journal->verdict())->toBeNull();
});

it('names two runs of one task that hold a live lease at once', function () {
    $records = FactoryFixture::records('replay');
    $twin = [];
    foreach ($records as $record) {
        if (($record->data['run_id'] ?? null) === 'vin-orc-14-reply-shape') {
            $twin[] = new FactoryRecord($record->kind, [...$record->data, 'run_id' => 'vin-orc-14-reply-shape-twin']);
        }
    }

    $card = replayCard('Say queued: false in the vineyard', replaySnapshot([...$records, ...$twin]));

    expect($card->runs)->toHaveCount(2)->and(problemCodes($card))->toContain('concurrent_runs');
});

it('shows the worker, the lease generation and the artifacts by digest', function () {
    $snapshot = replaySnapshot();

    expect(replayCard('executing-task', $snapshot)->worker)->toMatchArray(['id' => 'mac-studio:5150', 'generation' => null, 'live' => true])
        ->and(replayCard('abandoned-task', $snapshot)->worker)->toMatchArray(['id' => 'mac-studio:6001', 'live' => false])
        ->and(replayCard('Say queued: false in the vineyard', $snapshot)->worker)->toMatchArray(['id' => 'mac-studio:4242', 'leaseId' => 'lease:vin-orc-14-reply-shape:1', 'generation' => 1, 'live' => true]);

    $artifacts = replayCard('verified-unapproved', $snapshot)->artifacts;
    expect(array_column($artifacts, 'kind'))->toBe(['protected_test', 'verification_receipt', 'verification_receipt', 'diff'])
        ->and($artifacts[1])->toBe(['kind' => 'verification_receipt', 'ref' => 'pest PASS', 'digest' => str_repeat('b', 64), 'revision' => str_repeat('1', 40)]);

    $loop = replayCard('Checked against older loop records', $snapshot)->artifacts;
    expect(array_column($loop, 'kind'))->toBe(['diff', 'verification_receipt', 'loop_document'])
        ->and($loop[2]['digest'])->toBe(str_repeat('8', 64))
        ->and($loop[0]['revision'])->toBe(str_repeat('2', 40));
});

it('reads the cursor from the saved sequence numbers', function () {
    $snapshot = replaySnapshot();

    expect($snapshot->cursor['lifecycle_sequence'])->toBe(20)
        ->and($snapshot->cursor['records'])->toBe(count(FactoryFixture::records('replay')))
        ->and(replayCard('queued-task', $snapshot)->cursor)->toBe(1)
        ->and(replayCard('Say queued: false', $snapshot)->cursor)->toBe(7)
        ->and(replayCard('executing-task', $snapshot)->cursor)->toBeNull();
});
