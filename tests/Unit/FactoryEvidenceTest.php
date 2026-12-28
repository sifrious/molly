<?php

use Sifrious\Molly\Factory\FactoryCard;
use Sifrious\Molly\Factory\FactoryEvidence;
use Sifrious\Molly\Factory\FactoryProjector;
use Sifrious\Molly\Factory\FactoryRecord;
use Sifrious\Molly\Factory\FactoryRecordKind as Kind;
use Sifrious\Molly\Factory\FactoryRecords;
use Sifrious\Molly\Factory\FactoryState;
use Sifrious\Molly\Factory\LoopJournal;
use Sifrious\Molly\Factory\LoopSteps;
use Sifrious\Molly\Tests\Support\FactoryFixture;

function evidenceRecords(): FactoryRecords
{
    return FactoryRecords::of(FactoryFixture::records('evidence'));
}

function evidenceCard(string $title): FactoryCard
{
    $snapshot = (new FactoryProjector)->project(evidenceRecords(), new DateTimeImmutable(FactoryFixture::read('evidence')['observed_at']));

    return collect($snapshot->cards)->first(fn (FactoryCard $card): bool => $card->title === $title) ?? throw new RuntimeException('No card is titled '.$title);
}

/** The twelve steps of one fixture run, by step name. */
function loopStepsOf(string $runId, ?Closure $change = null): array
{
    $records = evidenceRecords();
    $documents = array_column(array_filter($records->ofKind(Kind::LoopDocument), fn (array $document): bool => $document['run_id'] === $runId), null, 'name');
    $journal = LoopJournal::read(array_values(array_filter($records->ofKind(Kind::LoopJournalLine), fn (array $line): bool => $line['run_id'] === $runId)));
    $loop = (new LoopSteps)->project($change === null ? $documents : $change($documents), $journal->last('loop_bound'));

    return [...$loop, 'byStep' => array_column($loop['steps'], null, 'step')];
}

/** The evidence of one fixture run, with its pack as the reader would hand it over. */
function loopEvidenceOf(string $title, string $runId, ?array $pack = null): array
{
    $records = evidenceRecords();
    $journal = LoopJournal::read(array_values(array_filter($records->ofKind(Kind::LoopJournalLine), fn (array $line): bool => $line['run_id'] === $runId)));
    $task = collect($records->ofKind(Kind::LoopTask))->firstWhere('run_id', $runId)['task'];
    $frozen = FactoryFixture::read('evidence')['packs'][$runId] ?? null;

    return (new FactoryEvidence)->ofLoop(evidenceCard($title), $task, $journal, $pack ?? ($frozen === null ? null : ['status' => 'frozen', 'reason' => null, 'pack' => $frozen]));
}

function taskEvidenceOf(string $title): array
{
    $card = evidenceCard($title);
    $run = collect(evidenceRecords()->ofKind(Kind::Run))->firstWhere('id', $card->runId);
    $task = collect(evidenceRecords()->ofKind(Kind::Task))->firstWhere('id', $card->taskId);
    $lock = $task['source']['test_lock'] ?? null;

    return (new FactoryEvidence)->ofTask($card, $run['report'], $lock === null ? null : ['after_digest' => $task['test_digest'], ...$lock]);
}

it('shows each of the twelve steps in the state the stored records give it', function () {
    $loop = loopStepsOf('evi-1-accepted');

    expect(array_column($loop['steps'], 'step'))->toBe(LoopSteps::STEPS)
        ->and(array_column($loop['steps'], 'state', 'step'))->toBe([
            'hypothesis' => 'accepted', 'evidence' => 'accepted', 'statement' => 'accepted', 'inventory' => 'accepted', 'fix' => 'accepted',
            'system_check' => 'not_executed', 'plan_comparison' => 'not_executed', 'drafts' => 'not_needed', 'publish' => 'not_executed',
            'monitor' => 'not_executed', 'compare' => 'not_executed', 'follow_up' => 'not_executed',
        ])
        ->and(array_column($loop['steps'], 'group', 'step'))->toMatchArray(['hypothesis' => 'identify', 'statement' => 'identify', 'inventory' => 'act', 'publish' => 'act', 'monitor' => 'maintain', 'follow_up' => 'maintain'])
        ->and($loop['byStep']['drafts']['detail'])->toBe('No documentation names the reply.')
        ->and($loop['source'])->toBe('current')
        ->and($loop['decision'])->toBe('current')
        ->and($loop['next'])->toMatchArray(['action' => 'run', 'step' => 'system_check', 'why' => 'in_order'])
        ->and($loop['mayAct'])->toBeTrue()
        ->and(array_column($loop['openQuestions'], 'id'))->toBe(['q1'])
        ->and($loop['openQuestions'][0])->toMatchArray(['owner' => 'mary', 'affectsPlan' => false, 'from' => 'publish']);
});

it('has no percentage, timer or count of finished work in the steps', function () {
    $loop = loopStepsOf('evi-1-accepted');

    expect(array_keys($loop))->toBe(['source', 'decision', 'note', 'steps', 'next', 'mayAct', 'openQuestions', 'closed', 'messages', 'byStep'])
        ->and(array_keys($loop['steps'][0]))->toBe(['step', 'group', 'state', 'reason', 'detail']);
    foreach ($loop['steps'] as $step) {
        expect($step['state'])->toBeIn(LoopSteps::STATES);
    }
});

it('shows a refused step with what the facilitator says it lacks', function () {
    $loop = loopStepsOf('evi-3-refused');

    expect($loop['byStep']['hypothesis']['state'])->toBe('accepted')
        ->and($loop['byStep']['evidence'])->toMatchArray(['state' => 'refused', 'reason' => 'refused', 'detail' => 'control: The control did not pass every time.'])
        ->and($loop['byStep']['statement']['state'])->toBe('not_executed')
        ->and($loop['next'])->toMatchArray(['action' => 'run', 'step' => 'evidence', 'why' => 'refused'])
        ->and($loop['next']['missing'])->toBe([['field' => 'control', 'why' => 'The control did not pass every time.']])
        ->and($loop['mayAct'])->toBeFalse();
});

it('shows a returned record and puts every later record out of date', function () {
    $loop = loopStepsOf('evi-2-returned');

    expect($loop['byStep']['hypothesis']['state'])->toBe('accepted')
        ->and($loop['byStep']['evidence']['state'])->toBe('accepted')
        ->and($loop['byStep']['statement'])->toMatchArray(['state' => 'returned', 'reason' => 'challenge from fix', 'detail' => 'The statement names two problems.'])
        ->and($loop['byStep']['inventory'])->toMatchArray(['state' => 'stale', 'reason' => 'out_of_date'])
        ->and($loop['byStep']['fix'])->toMatchArray(['state' => 'stopped', 'reason' => 'out_of_budget', 'detail' => 'FAIL after 2 attempts.'])
        ->and($loop['messages'])->toBe([]);
});

it('says so when a message is about a record that is not stored', function () {
    $loop = loopStepsOf('evi-2-returned', function (array $documents): array {
        $documents['loop.json']['document']['run']['entries'][4]['about'] = str_repeat('e', 64);

        return $documents;
    });

    // The stored answer names the statement as the next step, so nothing says it was accepted.
    expect($loop['byStep']['statement']['state'])->toBe('handed_over')
        ->and($loop['byStep']['inventory']['state'])->toBe('handed_over')
        ->and($loop['messages'])->toBe(['Entry 4 sends back a record that is not in loop.json: eeeeeeeeeeee.']);
});

it('shows a handed-over record as handed over when no facilitator answer is stored', function () {
    $loop = loopStepsOf('evi-1-accepted', fn (array $documents): array => array_diff_key($documents, ['loop-result.json' => true]));

    expect(array_count_values(array_column($loop['steps'], 'state')))->toBe(['handed_over' => 4, 'not_executed' => 7, 'not_needed' => 1])
        ->and($loop['decision'])->toBe('missing')
        ->and($loop['next'])->toBeNull()
        ->and($loop['mayAct'])->toBeNull()
        ->and($loop['note'])->toBe('No loop-result.json is in the run folder. A handed-over record is shown as handed over, not as accepted.');
});

it('marks every step stale when loop.json changed after the run was bound to it', function () {
    $loop = loopStepsOf('evi-4-changed');

    expect($loop['source'])->toBe('changed')
        ->and($loop['decision'])->toBe('stale')
        ->and($loop['byStep']['hypothesis'])->toMatchArray(['state' => 'stale', 'reason' => 'loop_document_changed'])
        ->and($loop['byStep']['evidence']['state'])->toBe('stale')
        ->and($loop['byStep']['statement']['state'])->toBe('not_executed')
        ->and($loop['next'])->toBeNull()
        ->and(array_column($loop['steps'], 'state'))->not->toContain('accepted');
});

it('does not use a facilitator answer that was written for other loop records', function () {
    $loop = loopStepsOf('evi-1-accepted', function (array $documents): array {
        $documents['loop-result.json']['document']['loop_sha256'] = str_repeat('1', 64);

        return $documents;
    });

    expect($loop['decision'])->toBe('stale')
        ->and($loop['next'])->toBeNull()
        ->and(array_column($loop['steps'], 'state'))->not->toContain('accepted')
        ->and($loop['byStep']['fix']['state'])->toBe('not_executed');
});

it('shows no step record for a run without loop.json', function () {
    $loop = loopStepsOf('evi-5-bare');

    expect($loop['source'])->toBe('missing')
        ->and(array_unique(array_column($loop['steps'], 'state')))->toBe(['not_executed'])
        ->and($loop['next'])->toBeNull();
});

it('shows all seven Tarpit checks with the status each record holds', function () {
    $tarpit = taskEvidenceOf('evidence-task')['tarpit'];

    expect(array_column($tarpit['checks'], 'status', 'code'))->toBe(['A' => 'passed', 'B' => 'failed', 'C' => 'passed', 'D' => 'skipped', 'E' => 'refused', 'F' => 'missing', 'G' => 'not_executed'])
        ->and($tarpit['counts'])->toBe(['passed' => 2, 'failed' => 1, 'skipped' => 1, 'refused' => 1, 'stale' => 0, 'missing' => 1, 'not_executed' => 1])
        ->and(array_sum($tarpit['counts']))->toBe(7)
        ->and(array_keys($tarpit['counts']))->toBe(FactoryEvidence::TARPIT_STATUSES)
        ->and(array_column($tarpit['checks'], 'label', 'code'))->toBe(FactoryEvidence::TARPIT_CHECKS)
        ->and($tarpit['checks'][5]['evidence'])->toBeNull()
        ->and($tarpit['findings'])->toHaveCount(1)
        ->and($tarpit)->not->toHaveKeys(['score', 'total', 'percent']);
});

it('never shows a skipped check as passed', function (mixed $status, string $shown) {
    $card = evidenceCard('evidence-task');
    $checks = array_fill_keys(array_keys(FactoryEvidence::TARPIT_CHECKS), ['status' => $status, 'evidence' => 'x']);

    $tarpit = (new FactoryEvidence)->ofTask($card, ['review' => ['checks' => $checks, 'findings' => []]], null)['tarpit'];

    expect(array_unique(array_column($tarpit['checks'], 'status')))->toBe([$shown])->and($tarpit['counts']['passed'])->toBe(0);
})->with([['skipped', 'skipped'], ['refused', 'refused'], ['not_run', 'not_executed'], ['passed', 'missing'], ['ok', 'missing'], [true, 'missing'], [null, 'missing']]);

it('shows a review that was skipped as a whole as seven skipped checks', function () {
    $tarpit = (new FactoryEvidence)->ofTask(evidenceCard('evidence-task'), ['review' => ['skipped' => true]], null)['tarpit'];

    expect($tarpit['counts'])->toMatchArray(['skipped' => 7, 'passed' => 0]);
});

it('shows a passing review of stale evidence as stale and keeps what it was', function () {
    $card = evidenceCard('stale-evidence-task');
    $evidence = taskEvidenceOf('stale-evidence-task');

    expect($card->state)->toBe(FactoryState::StaleEvidence)
        ->and($evidence['tarpit']['counts'])->toMatchArray(['stale' => 7, 'passed' => 0])
        ->and(array_unique(array_column($evidence['tarpit']['checks'], 'was')))->toBe(['passed'])
        ->and($evidence['tests']['green'])->toMatchArray(['status' => 'stale', 'was' => 'passed']);
});

it('shows no evidence as not executed, missing and unknown', function () {
    $evidence = taskEvidenceOf('no-evidence-task');

    expect($evidence['tarpit']['counts'])->toMatchArray(['not_executed' => 7, 'passed' => 0])
        ->and($evidence['tarpit']['findings'])->toBe([])
        ->and($evidence['complexity']['before'])->toBe(['status' => 'unknown', 'reason' => 'No measurement is on record.'])
        ->and($evidence['complexity']['after']['status'])->toBe('unknown')
        ->and($evidence['complexity']['probes'])->toBe([])
        ->and($evidence['tests']['red']['status'])->toBe('missing')
        ->and($evidence['tests']['green'])->toMatchArray(['status' => 'missing', 'commands' => []])
        ->and($evidence['tests']['protected'])->toBe([])
        ->and($evidence['retrieval']['status'])->toBe('not_recorded');

    $bare = loopEvidenceOf('No loop records and no pack', 'evi-5-bare');
    expect($bare['tarpit']['counts'])->toMatchArray(['not_executed' => 7, 'passed' => 0])
        ->and($bare['retrieval'])->toMatchArray(['status' => 'missing', 'selectedCount' => 0, 'framework' => null])
        ->and($bare['tests']['green'])->toMatchArray(['status' => 'not_executed', 'commands' => []])
        ->and($bare['tests']['red']['status'])->toBe('missing')
        ->and(array_column($bare['applicability'], 'state'))->toBe(['not_executed', 'not_executed', 'not_executed', 'not_executed']);
});

it('compares the Clever measurements before and after, one metric to a row', function () {
    $complexity = taskEvidenceOf('evidence-task')['complexity'];
    $probes = array_column($complexity['probes'], null, 'key');

    expect($complexity['before']['status'])->toBe('ok')
        ->and(array_keys($probes))->toBe(['c1', 'c2', 'c3'])
        ->and($probes['c1']['rows'])->toBe([
            ['metric' => 'changed_files', 'before' => 2, 'after' => 3, 'unit' => 'files', 'change' => 1],
            ['metric' => 'added_lines', 'before' => 10, 'after' => 42, 'unit' => 'lines', 'change' => 32],
            ['metric' => 'branch', 'before' => 'main', 'after' => 'main', 'unit' => null, 'change' => null],
        ])
        ->and($probes['c1']['limitations'])->toBe(['Counts only the owned paths. Tests and resources/views are left out.'])
        ->and($probes['c2'])->toMatchArray(['before' => 'skipped', 'after' => 'unknown', 'rows' => [], 'skipped' => ['No baseline commit to compare with.']])
        ->and($probes['c3'])->toMatchArray(['before' => 'unknown', 'after' => 'ok'])
        ->and($probes['c3']['rows'])->toBe([['metric' => 'lonely_files', 'before' => null, 'after' => 1, 'unit' => 'files', 'change' => null]])
        ->and($complexity)->not->toHaveKeys(['score', 'total']);
});

it('shows the locked test, the verification command with its exit status, and the protected file by digest', function () {
    $tests = taskEvidenceOf('evidence-task')['tests'];

    expect($tests['red'])->toBe(['status' => 'recorded', 'classification' => 'missing_behavior', 'digest' => str_repeat('a', 64), 'reason' => 'GreetingController does not exist.'])
        ->and($tests['lock'])->toBe(['approvedBy' => 'mary', 'digest' => str_repeat('a', 64)])
        ->and($tests['green']['status'])->toBe('passed')
        ->and($tests['green']['commands'])->toBe([['command' => 'vendor/bin/pest tests/Feature/GreetingTest.php', 'exitStatus' => 0, 'ran' => true]])
        ->and($tests['green']['counts'])->toBe(['tests' => 3, 'assertions' => 7, 'failures' => 0, 'errors' => 0, 'skipped' => 0])
        ->and($tests['protected'])->toBe([['path' => 'tests/Feature/GreetingTest.php', 'digest' => str_repeat('a', 64)]])
        ->and(array_column($tests['citations'], 'kind'))->toBe(['protected_test', 'verification_receipt', 'verification_receipt', 'diff']);

    expect(taskEvidenceOf('evidence-task')['applicability'])->toBe([
        ['check' => 'pest', 'applies' => 'required', 'state' => 'PASS'],
        ['check' => 'tarpit', 'applies' => 'required', 'state' => 'PASS'],
        ['check' => 'false_green', 'applies' => 'advisory', 'state' => 'NOT_RUN'],
    ]);

    $loop = loopEvidenceOf('Statement sent back', 'evi-2-returned')['tests'];
    expect($loop['green']['status'])->toBe('FAIL')
        ->and($loop['green']['commands'])->toBe([['command' => 'vendor/bin/pest tests/Feature/QueueReplyTest.php', 'exitStatus' => 1, 'ran' => true]])
        ->and($loop['protected'])->toBe([['path' => 'tests/Feature/QueueReplyTest.php', 'digest' => str_repeat('7', 64)]])
        ->and($loop['lock'])->toBe(['approvedBy' => 'mary', 'digest' => null]);
});

it('shows the framework documents by version and the retrieval of each graph', function () {
    $evidence = loopEvidenceOf('Say queued: false', 'evi-1-accepted');
    $retrieval = $evidence['retrieval'];

    expect($retrieval['status'])->toBe('frozen')
        ->and($retrieval['framework'])->toMatchArray(['status' => 'available', 'packageVersion' => 'v12.4.0', 'docsRevision' => str_repeat('a', 40), 'compatibility' => 'exact', 'missing' => []])
        ->and($retrieval['framework']['documents'])->toHaveCount(1)
        ->and(array_column($retrieval['graphs'], 'status', 'name'))->toBe(['framework' => 'available', 'application' => 'available', 'work' => 'stale', 'laravel-beyond-crud' => 'available'])
        ->and(array_column($retrieval['graphs'], 'selected', 'name'))->toBe(['framework' => 1, 'application' => 1, 'work' => 0, 'laravel-beyond-crud' => 1])
        ->and(array_column($retrieval['graphs'], 'missing', 'name'))->toMatchArray(['work' => 1])
        ->and($retrieval['budget'])->toBe(['maxTokens' => 6000, 'estimatedTokens' => 4100, 'estimator' => 'chars_div_4.v1', 'providerTokens' => null])
        ->and($retrieval['selectedCount'])->toBe(3)
        ->and($retrieval['selected'][0])->toMatchArray(['namespace' => 'framework', 'mandatory' => true, 'sha256' => str_repeat('5', 64), 'revision' => str_repeat('2', 40)])
        ->and($retrieval['selected'][0])->not->toHaveKey('content')
        ->and($retrieval['missing'])->toBe([['id' => 'work:run:orc-9', 'namespace' => 'work', 'reason' => 'over_budget', 'referent' => 'run:orc-9', 'estimatedTokens' => 900]])
        ->and(array_column($retrieval['reusable'], 'source'))->toBe(['application:App\\Actions\\QueueTask'])
        ->and($evidence['tarpit']['counts'])->toMatchArray(['passed' => 7])
        ->and($evidence['tests']['red'])->toMatchArray(['status' => 'recorded', 'classification' => 'test_locked'])
        ->and(array_column($evidence['applicability'], 'state', 'check'))->toBe(['Verification commands' => 'ran', 'Tarpit baseline' => 'ran', 'Tarpit review of the change' => 'ran', 'Routing' => 'not_executed']);
});

it('names missing framework documents instead of leaving them out', function () {
    $retrieval = loopEvidenceOf('Evidence refused', 'evi-3-refused')['retrieval'];

    expect($retrieval['framework'])->toMatchArray(['status' => 'missing', 'packageVersion' => null, 'docsRevision' => null, 'documents' => []])
        ->and($retrieval['framework']['missing'][0])->toMatchArray(['referent' => 'laravel/framework v12.4.0', 'reason' => 'No documents are indexed for laravel/framework v12.4.0 of composer.lock.'])
        ->and($retrieval['blockers'][0])->toMatchArray(['code' => 'framework_docs_missing', 'status' => 'missing'])
        ->and($retrieval['selectedCount'])->toBe(0);
});

it('shows no item of a pack that changed after the run froze it', function () {
    $stale = ['status' => 'stale', 'reason' => 'The pack file changed after the run froze it. Its contents are not shown.', 'pack' => null];
    $evidence = loopEvidenceOf('Records changed afterwards', 'evi-4-changed', $stale);

    expect($evidence['retrieval'])->toMatchArray(['status' => 'stale', 'selected' => [], 'framework' => null, 'graphs' => [], 'selectedCount' => 2])
        ->and($evidence['retrieval']['pack'])->toMatchArray(['file' => 'work/evidence-pack-e1.v2.json', 'sha256' => str_repeat('3', 64)])
        ->and(evidenceCard('Records changed afterwards')->state)->toBe(FactoryState::StaleEvidence)
        ->and($evidence['tests']['green'])->toMatchArray(['status' => 'stale', 'was' => 'PASS']);
});

it('reads no result past a damaged journal line', function () {
    $records = FactoryFixture::records('evidence');
    $damaged = array_map(fn (FactoryRecord $record): FactoryRecord => $record->kind === Kind::LoopJournalLine && $record->data['run_id'] === 'evi-1-accepted' && $record->data['line'] === 2
        ? new FactoryRecord($record->kind, [...$record->data, 'raw' => '{"phase":'])
        : $record, $records);
    $set = FactoryRecords::of($damaged);
    $journal = LoopJournal::read(array_values(array_filter($set->ofKind(Kind::LoopJournalLine), fn (array $line): bool => $line['run_id'] === 'evi-1-accepted')));
    $card = collect((new FactoryProjector)->project($set, new DateTimeImmutable('2026-12-20T12:00:00Z'))->cards)->first(fn (FactoryCard $card): bool => $card->runId === 'evi-1-accepted');

    $evidence = (new FactoryEvidence)->ofLoop($card, [], $journal, null);

    expect($card->state)->toBe(FactoryState::Unknown)
        ->and($evidence['tests']['green']['status'])->toBe('missing')
        ->and($evidence['tarpit']['counts']['passed'])->toBe(0)
        ->and($evidence['retrieval']['status'])->toBe('missing');
});

it('reads a loop result whose next.missing is not a list without failing', function (mixed $missing) {
    $loop = loopStepsOf('evi-3-refused', function (array $documents) use ($missing): array {
        $documents['loop-result.json']['document']['next']['missing'] = $missing;
        $documents['loop-result.json']['document']['next']['reason']['missing'] = $missing;

        return $documents;
    });

    expect($loop['next']['missing'])->toBe([])
        ->and($loop['byStep']['evidence']['state'])->toBeString();
})->with([
    'a string' => ['control'],
    'a number' => [3],
    'null' => [null],
]);
