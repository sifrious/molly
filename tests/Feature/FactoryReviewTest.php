<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Facades\Queue;
use Sifrious\Molly\Actions\ApproveReviewCandidates;
use Sifrious\Molly\Actions\ApproveTask;
use Sifrious\Molly\Actions\DigestTaskFiles;
use Sifrious\Molly\Actions\ReadDisplayStatus;
use Sifrious\Molly\Actions\ReadFactory;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\NeedsYou\Decisions;

uses(RefreshDatabase::class);

require_once __DIR__.'/../Support/LifecycleRecords.php';

/*
 * MME-10117. The Factory shows what a person approves, by digest, and approves each candidate on
 * its own through the authority that already exists. The gate of molly-gate is only read.
 */

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('inertia.testing.ensure_pages_exist', false);
    $this->runs = sys_get_temp_dir().'/molly-factory-review-'.bin2hex(random_bytes(6));
    $this->gate = $this->runs.'-gate';
    File::ensureDirectoryExists($this->runs);
    config()->set('molly.runs.paths', $this->runs);
    config()->set('molly.gate.home', $this->gate);
});

afterEach(function () {
    File::deleteDirectory($this->runs);
    File::deleteDirectory($this->gate);
    foreach (reviewWorkspaces() as $workspace) {
        File::deleteDirectory($workspace);
    }
    reviewWorkspaces(clear: true);
});

/** @return list<string> the workspaces the tasks of this test live in */
function reviewWorkspaces(?string $add = null, bool $clear = false): array
{
    static $workspaces = [];
    if ($add !== null) {
        $workspaces[] = $add;
    }
    if ($clear) {
        $workspaces = [];
    }

    return $workspaces;
}

/** A saved task whose required check passed, which waits for a person's approval. */
function verifiedTask(string $nickname, bool $receipts = true): Task
{
    $workspace = reviewWorkspaces(statusWorkspace())[array_key_last(reviewWorkspaces())];
    $task = savedTask($workspace, ['nickname' => $nickname, 'status' => 'completed', 'attempt_number' => 1, 'base_sha' => str_repeat('1', 40)]);
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'completed', 'base_sha' => str_repeat('1', 40), 'report' => [
        'verification_receipts' => $receipts ? [['verifier' => 'pest', 'policy' => 'required', 'state' => 'PASS', 'evidence_digest' => str_repeat('e', 64)]] : [],
        'diff' => ['status' => 'captured', 'id' => str_repeat('d', 64)],
        'verification' => ['status' => 'passed', 'command' => 'vendor/bin/pest tests/GreetingTest.php', 'exit_code' => 0, 'output' => 'Tests: 1 passed'],
    ]]);
    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);

    return $task;
}

/**
 * A molly-core run folder with a chained journal that concluded with $verdict, and the run.json the
 * inbox reads.
 */
function loopRunFolder(string $root, string $id, string $verdict, string $diff, bool $runJson = true): string
{
    $directory = $root.'/'.$id;
    File::ensureDirectoryExists($directory);
    File::put($directory.'/task.json', json_encode(['id' => 'orc-21-'.$id, 'title' => 'Loop '.$id, 'repo' => '/srv/apps/orchard', 'authorized_files' => ['app/Row.php'], 'protected' => ['tests/RowTest.php']]));
    if ($runJson) {
        File::put($directory.'/run.json', json_encode(['created_at_ms' => 1797757200000, 'updated_at_ms' => 1797757260000, 'result' => ['verdict' => $verdict, 'attempts' => 1]]));
    }
    $entries = [
        ['phase' => 'started'],
        ['phase' => 'base_frozen', 'base' => str_repeat('2', 40)],
        ['phase' => 'intent', 'command' => 'verify', 'inputs' => ['attempt' => 1]],
        ['phase' => 'result', 'command' => 'verify', 'inputs' => ['attempt' => 1, 'diff_sha256' => $diff], 'result' => ['verdict' => ['outcome' => $verdict === 'PASS' ? 'PASS' : 'REVIEW_REQUIRED', 'commands' => [['cmd' => ['pest', 'tests/RowTest.php'], 'exit_code' => 0]]]], 'result_sha256' => str_repeat('f', 64)],
        ['phase' => 'result', 'command' => 'conclude', 'result' => ['verdict' => $verdict]],
    ];
    $text = '';
    $previous = '';
    foreach ($entries as $seq => $entry) {
        $raw = json_encode([...$entry, 'at_ms' => 1797757200000 + $seq * 1000, 'seq' => $seq, 'epoch' => 1, 'prev_sha256' => $previous], JSON_UNESCAPED_SLASHES);
        $text .= $raw."\n";
        $previous = hash('sha256', $raw);
    }
    File::put($directory.'/journal.jsonl', $text);

    return $directory;
}

/** The decisions log of molly-gate, as molly-gate approve leaves it, with a chain and a head. */
function writeGateLog(string $home, array $bodies): void
{
    File::ensureDirectoryExists($home);
    chmod($home, 0700);
    $prev = str_repeat('0', 64);
    $text = '';
    foreach ($bodies as $index => $body) {
        $seq = $index + 1;
        $line = json_encode(['schema_version' => 'molly-gate.decision.v1', 'seq' => $seq, 'id' => sprintf('dec-%06d-approval', $seq), 'prev' => $prev, 'at' => '2026-12-20T11:00:00Z', 'at_ms' => 1797764400000 + $seq, 'kind' => 'approval', 'by' => ['name' => 'mary', 'user' => 'mary', 'tty' => '/dev/ttys001', 'ancestry' => [], 'confirmation' => 'code'], 'body' => $body], JSON_UNESCAPED_SLASHES);
        $text .= $line."\n";
        $prev = hash('sha256', $line);
    }
    File::put($home.'/decisions.jsonl', $text);
    File::put($home.'/head', json_encode(['seq' => count($bodies), 'sha256' => $prev]));
    chmod($home.'/decisions.jsonl', 0600);
    chmod($home.'/head', 0600);
}

/** @return array<string, mixed> the card titled $title on the board */
function reviewCard(string $title): array
{
    $cards = array_merge(...array_column(app(ReadFactory::class)->handle()['states'], 'cards'));

    return collect($cards)->firstWhere('title', $title) ?? throw new RuntimeException('No card is titled '.$title);
}

/** What the board sends for a candidate a person read. */
function approvalOfCard(array $card): array
{
    return ['candidate' => $card['review']['candidate'], 'run' => $card['review']['runId'], 'digest' => $card['review']['digest'], 'workspace' => $card['review']['workspace']];
}

function approvalEvents(): int
{
    return DB::table('molly_lifecycle_events')->where('type', 'approval_resolved')->count();
}

it('shows the candidate, its run, attempt, revision and the digest an approval is bound to', function () {
    $task = verifiedTask('greeting');
    $card = reviewCard('greeting');

    expect($card['state'])->toBe('verified')
        ->and($card['approval'])->toBe('awaiting')
        ->and($card['review'])->toMatchArray([
            'candidate' => 'task:'.$task->id.':1',
            'kind' => 'task',
            'workspace' => $task->workspace,
            'runId' => $task->runs()->value('id'),
            'attempt' => 1,
            'revision' => str_repeat('1', 40),
            'digest' => app(DigestTaskFiles::class)->handle($task),
            'diffDigest' => str_repeat('d', 64),
            'scope' => ['app/Greeting.php', 'tests/GreetingTest.php'],
            'authority' => 'web',
            'inboxUrl' => route('molly.needs-you.show', ['task', $task->id]),
            'terminal' => 'php artisan molly:approve '.$task->id.' --approve',
        ]);

    // Without JavaScript the card page names the candidate, the digest and the inbox item.
    $this->get($card['url'])->assertOk()
        ->assertSee('task:'.$task->id.':1')
        ->assertSee($card['review']['digest'])
        ->assertSee('href="'.route('molly.needs-you.show', ['task', $task->id]).'"', false);
    $this->getJson($card['url'])->assertOk()
        ->assertJsonPath('review.candidate', 'task:'.$task->id.':1')
        ->assertJsonPath('evidence.tests.green.commands.0.command', 'vendor/bin/pest tests/GreetingTest.php')
        ->assertJsonPath('evidence.tests.green.commands.0.exitStatus', 0)
        ->assertJsonPath('evidence.tarpit.checks.0.code', 'A');
});

it('approves a candidate through ApproveTask with the digest the person read, and delivers nothing', function () {
    Queue::fake();
    Process::fake();
    $task = verifiedTask('greeting');
    $item = approvalOfCard(reviewCard('greeting'));

    $this->postJson(route('molly.needs-you.approvals'), ['request' => 'request-0001', 'items' => [$item]])->assertOk()
        ->assertHeader('Cache-Control', 'no-store, private')
        ->assertJsonPath('request', 'request-0001')
        ->assertJsonPath('results.0.outcome', 'accepted')
        ->assertJsonPath('results.0.receipt.kind', 'approval_resolved')
        ->assertJsonPath('results.0.receipt.digest', $item['digest'])
        ->assertJsonPath('results.0.receipt.displayStatus', 'approved');

    $event = DB::table('molly_lifecycle_events')->where('type', 'approval_resolved')->first();
    expect(json_decode($event->payload, true)['approved_digest'])->toBe($item['digest'])
        ->and(app(ReadDisplayStatus::class)->handle($task->fresh()))->toBe(DisplayStatus::Approved)
        ->and(reviewCard('greeting'))->toMatchArray(['approval' => 'approved', 'review' => null, 'delivered' => []])
        ->and(DB::table('molly_lifecycle_events')->whereIn('type', ['pull_request_opened', 'merged'])->count())->toBe(0);
    Queue::assertNothingPushed();
    Process::assertNothingRan();
});

it('approves each candidate of a batch on its own and leaves a stale one unapproved', function () {
    $first = verifiedTask('first');
    $second = verifiedTask('second');
    $third = verifiedTask('third');
    $items = [approvalOfCard(reviewCard('first')), approvalOfCard(reviewCard('second')), approvalOfCard(reviewCard('third'))];

    // The second change is edited after the person read it.
    File::put($second->workspace.'/app/Greeting.php', '<?php return "Edited";');
    $results = $this->postJson(route('molly.needs-you.approvals'), ['request' => 'batch-0001', 'items' => $items])->assertOk()->json('results');

    expect(array_column($results, 'outcome'))->toBe(['accepted', 'stale', 'accepted'])
        ->and(array_column($results, 'candidate'))->toBe(array_column($items, 'candidate'))
        ->and($results[1]['code'])->toBe('DIGEST_CHANGED')
        ->and($results[1]['receipt'])->toBeNull()
        ->and(app(ReadDisplayStatus::class)->handle($first->fresh()))->toBe(DisplayStatus::Approved)
        ->and(app(ReadDisplayStatus::class)->handle($second->fresh()))->toBe(DisplayStatus::AwaitingApproval)
        ->and(app(ReadDisplayStatus::class)->handle($third->fresh()))->toBe(DisplayStatus::Approved)
        ->and(approvalEvents())->toBe(2)
        ->and(reviewCard('second')['review']['digest'])->toBe(app(DigestTaskFiles::class)->handle($second->fresh()));
});

it('records nothing when the files change between the reading and the approval', function () {
    $task = verifiedTask('greeting');
    $digest = app(DigestTaskFiles::class)->handle($task);
    File::put($task->workspace.'/app/Greeting.php', '<?php return "Edited";');

    expect(fn () => app(ApproveTask::class)->handle($task->id, true, $digest))->toThrow(RuntimeException::class, 'APPROVAL_DIGEST_STALE')
        ->and(approvalEvents())->toBe(0);
});

it('records one approval for a double click and a retry of the same request', function () {
    verifiedTask('greeting');
    $request = ['request' => 'click-0001', 'items' => [approvalOfCard(reviewCard('greeting'))]];

    $first = $this->postJson(route('molly.needs-you.approvals'), $request)->json('results.0');
    $second = $this->postJson(route('molly.needs-you.approvals'), $request)->json('results.0');
    $retry = $this->postJson(route('molly.needs-you.approvals'), [...$request, 'request' => 'click-0002'])->json('results.0');

    expect([$first['outcome'], $second['outcome'], $retry['outcome']])->toBe(['accepted', 'already_accepted', 'already_accepted'])
        ->and($second['receipt']['digest'])->toBe($first['receipt']['digest'])
        ->and(approvalEvents())->toBe(1);
    $this->postJson(route('molly.needs-you.approvals'), ['request' => 'click-0003', 'items' => [$request['items'][0], $request['items'][0]]])
        ->assertUnprocessable()->assertJsonValidationErrors('items.0.candidate');
});

it('refuses to replay an approval for an attempt that a newer one replaced', function () {
    $task = verifiedTask('greeting');
    $old = approvalOfCard(reviewCard('greeting'));
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'completed', 'report' => [
        'verification_receipts' => [['verifier' => 'pest', 'policy' => 'required', 'state' => 'PASS', 'evidence_digest' => str_repeat('a', 64)]],
    ]]);

    $result = $this->postJson(route('molly.needs-you.approvals'), ['request' => 'replay-0001', 'items' => [$old]])->json('results.0');

    expect($result['outcome'])->toBe('stale')
        ->and($result['code'])->toBe('CANDIDATE_REPLACED')
        ->and(approvalEvents())->toBe(0)
        ->and(reviewCard('greeting')['review']['candidate'])->toBe('task:'.$task->id.':2');
});

it('refuses a candidate approved in another workspace than its own', function () {
    verifiedTask('greeting');
    $item = [...approvalOfCard(reviewCard('greeting')), 'workspace' => '/srv/apps/vineyard'];

    $result = $this->postJson(route('molly.needs-you.approvals'), ['request' => 'where-0001', 'items' => [$item]])->json('results.0');

    expect($result)->toMatchArray(['outcome' => 'refused', 'code' => 'WORKSPACE_MISMATCH', 'receipt' => null])
        ->and(approvalEvents())->toBe(0);
});

it('refuses a candidate a person rejected in the inbox', function () {
    $task = verifiedTask('greeting');
    $item = approvalOfCard(reviewCard('greeting'));
    app(Decisions::class)->record(['task:'.$task->id.':1'], 'rejected', 'The greeting is rude.');

    $result = $this->postJson(route('molly.needs-you.approvals'), ['request' => 'rejected-0001', 'items' => [$item]])->json('results.0');

    expect($result)->toMatchArray(['outcome' => 'refused', 'code' => 'ALREADY_DECIDED'])
        ->and(reviewCard('greeting'))->toMatchArray(['state' => 'failed', 'reason' => 'rejected_by_person'])
        ->and(approvalEvents())->toBe(0);
});

it('refuses a change whose required checks left no passing receipt, although the inbox asks', function () {
    $task = verifiedTask('unchecked', receipts: false);
    $item = ['candidate' => 'task:'.$task->id.':1', 'run' => $task->runs()->value('id'), 'digest' => app(DigestTaskFiles::class)->handle($task), 'workspace' => $task->workspace];

    $result = $this->postJson(route('molly.needs-you.approvals'), ['request' => 'unchecked-01', 'items' => [$item]])->json('results.0');

    expect(reviewCard('unchecked'))->toMatchArray(['state' => 'unknown', 'review' => null])
        ->and($result)->toMatchArray(['outcome' => 'refused', 'code' => 'VERIFICATION_NOT_EXECUTED'])
        ->and(app(ReadDisplayStatus::class)->handle($task->fresh()))->toBe(DisplayStatus::AwaitingApproval)
        ->and(approvalEvents())->toBe(0);
});

it('accepts a molly-core run the inbox asks about, and says that landing it needs molly-gate', function () {
    loopRunFolder($this->runs, 'loop-review', 'REVIEW_REQUIRED', str_repeat('7', 64));
    $card = reviewCard('Loop loop-review');

    expect($card['state'])->toBe('needs_you')
        ->and($card['review'])->toMatchArray([
            'candidate' => 'run:loop-review', 'kind' => 'run', 'runId' => 'loop-review', 'attempt' => 1, 'revision' => str_repeat('2', 40),
            'digest' => str_repeat('7', 64), 'scope' => ['app/Row.php'], 'authority' => 'web',
            'inboxUrl' => route('molly.needs-you.show', ['run', 'loop-review']),
        ])
        ->and($card['review']['gate']['command'])->toBe('molly-gate approve --task <task.json> --run-id loop-review --verdict <evidence>/loop-review/verdict.json --evidence <evidence>');

    $result = $this->postJson(route('molly.needs-you.approvals'), ['request' => 'loop-0001', 'items' => [approvalOfCard($card)]])->json('results.0');

    expect($result['outcome'])->toBe('accepted')
        ->and($result['message'])->toContain('molly-gate approve')
        ->and(app(Decisions::class)->latest()['run:loop-review'])->toMatchArray(['choice' => 'accepted', 'note' => 'Accepted on the Factory board for diff sha256 '.str_repeat('7', 64).'.'])
        ->and($this->postJson(route('molly.needs-you.approvals'), ['request' => 'loop-0002', 'items' => [approvalOfCard($card)]])->json('results.0.outcome'))->toBe('already_accepted');
});

it('sends a molly-core run the inbox does not list to the terminal, and says why', function () {
    loopRunFolder($this->runs, 'loop-journal-only', 'REVIEW_REQUIRED', str_repeat('6', 64), runJson: false);
    $card = reviewCard('Loop loop-journal-only');
    $forged = ['candidate' => 'run:loop-journal-only', 'run' => 'loop-journal-only', 'digest' => str_repeat('6', 64), 'workspace' => $card['review']['workspace']];

    expect($card['state'])->toBe('needs_you')
        ->and($card['review'])->toMatchArray(['candidate' => null, 'authority' => 'terminal', 'inboxUrl' => null])
        ->and($card['review']['why'])->toContain('run.json')
        ->and($this->postJson(route('molly.needs-you.approvals'), ['request' => 'journal-01', 'items' => [$forged]])->json('results.0.code'))->toBe('WEB_AUTHORITY_UNAVAILABLE')
        ->and(is_file(Decisions::path()))->toBeFalse();
});

it('shows the terminal command for a passing molly-core run and the approval once the gate log records it', function () {
    loopRunFolder($this->runs, 'loop-pass', 'PASS', str_repeat('8', 64));
    $card = reviewCard('Loop loop-pass');
    $forged = ['candidate' => 'run:loop-pass', 'run' => 'loop-pass', 'digest' => str_repeat('8', 64), 'workspace' => $card['review']['workspace']];

    expect($card['state'])->toBe('verified')
        ->and($card['review'])->toMatchArray(['candidate' => null, 'authority' => 'terminal', 'inboxUrl' => null])
        ->and($card['review']['terminal'])->toBe('molly-gate approve --task <task.json> --run-id loop-pass --verdict <evidence>/loop-pass/verdict.json --evidence <evidence>')
        ->and($card['review']['gate']['receipt'])->toBeNull();
    $this->postJson(route('molly.needs-you.approvals'), ['request' => 'gate-00001', 'items' => [$forged]])
        ->assertJsonPath('results.0.outcome', 'refused')
        ->assertJsonPath('results.0.code', 'WEB_AUTHORITY_UNAVAILABLE');
    expect(is_file(Decisions::path()))->toBeFalse();
    $this->get($card['url'])->assertOk()->assertSee('molly-gate approve --task &lt;task.json&gt; --run-id loop-pass', false);

    writeGateLog($this->gate, [
        ['task_id' => 'orc-21-loop-other', 'run_id' => 'loop-other', 'digest' => str_repeat('3', 64)],
        ['task_id' => 'orc-21-loop-pass', 'run_id' => 'loop-pass', 'digest' => str_repeat('4', 64), 'diff_sha256' => str_repeat('8', 64), 'verdict_sha256' => str_repeat('5', 64), 'without_pass' => false],
    ]);

    expect(reviewCard('Loop loop-pass')['review']['gate']['receipt'])->toBe([
        'id' => 'dec-000002-approval', 'runId' => 'loop-pass', 'taskId' => 'orc-21-loop-pass', 'at' => 1797764400002, 'by' => 'mary',
        'digest' => str_repeat('4', 64), 'diffSha256' => str_repeat('8', 64), 'verdictSha256' => str_repeat('5', 64), 'withoutPass' => false,
    ]);
});

it('shows no gate approval from a log that fails its checks', function (Closure $damage, string $reason) {
    loopRunFolder($this->runs, 'loop-pass', 'PASS', str_repeat('8', 64));
    writeGateLog($this->gate, [['task_id' => 't', 'run_id' => 'loop-pass', 'digest' => str_repeat('4', 64)], ['task_id' => 't', 'run_id' => 'loop-other', 'digest' => str_repeat('4', 64)]]);
    $damage($this->gate);

    $board = app(ReadFactory::class)->handle();

    expect(reviewCard('Loop loop-pass')['review']['gate']['receipt'])->toBeNull()
        ->and(collect($board['problems'])->firstWhere('code', 'gate_log_unverified')['text'])->toContain($reason);
})->with([
    'an edited line' => [fn (string $gate) => File::put($gate.'/decisions.jsonl', str_replace('"loop-pass"', '"loop-paSS"', File::get($gate.'/decisions.jsonl'))), 'Line 2 of the decisions log does not follow'],
    'a line cut off the end' => [fn (string $gate) => File::put($gate.'/decisions.jsonl', explode("\n", File::get($gate.'/decisions.jsonl'))[0]."\n"), 'The head names decision 2, and the log ends at 1.'],
    'a folder others can enter' => [fn (string $gate) => chmod($gate, 0755), 'open to group or others'],
    'a log others can write' => [fn (string $gate) => chmod($gate.'/decisions.jsonl', 0666), 'others can write it'],
    'a log behind a link' => [function (string $gate) {
        rename($gate.'/decisions.jsonl', $gate.'/elsewhere.jsonl');
        symlink($gate.'/elsewhere.jsonl', $gate.'/decisions.jsonl');
    }, 'is a link'],
]);

it('refuses approvals from outside this machine, without CSRF, or with the interface off', function () {
    $task = verifiedTask('greeting');
    $request = ['request' => 'actor-0001', 'items' => [approvalOfCard(reviewCard('greeting'))]];

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.1'])->postJson(route('molly.needs-you.approvals'), $request)->assertForbidden();
    $this->withServerVariables(['REMOTE_ADDR' => '127.0.0.1'])->postJson('http://molly.example.test/molly/needs-you/approvals', $request)->assertForbidden();
    config(['molly.ui.enabled' => false]);
    $this->postJson(route('molly.needs-you.approvals'), $request)->assertNotFound();
    config(['molly.ui.enabled' => true]);

    $this->app->detectEnvironment(fn () => 'local');
    try {
        $this->postJson(route('molly.needs-you.approvals'), $request)->assertStatus(419);
    } finally {
        $this->app->detectEnvironment(fn () => 'testing');
    }

    expect(approvalEvents())->toBe(0)
        ->and(app(ReadDisplayStatus::class)->handle($task->fresh()))->toBe(DisplayStatus::AwaitingApproval);
});

it('refuses a request without an ID, a digest that is not SHA-256, or more candidates than the limit', function () {
    verifiedTask('greeting');
    $item = approvalOfCard(reviewCard('greeting'));

    $this->postJson(route('molly.needs-you.approvals'), ['items' => [$item]])->assertUnprocessable()->assertJsonValidationErrors('request');
    $this->postJson(route('molly.needs-you.approvals'), ['request' => 'shape-0001', 'items' => [[...$item, 'digest' => 'abc']]])->assertUnprocessable()->assertJsonValidationErrors('items.0.digest');
    $this->postJson(route('molly.needs-you.approvals'), ['request' => 'shape-0002', 'items' => [[...$item, 'candidate' => 'plan:1']]])->assertUnprocessable()->assertJsonValidationErrors('items.0.candidate');
    $many = array_map(fn (int $n): array => [...$item, 'candidate' => 'task:'.$n.':1'], range(1, ApproveReviewCandidates::ITEMS + 1));
    $this->postJson(route('molly.needs-you.approvals'), ['request' => 'shape-0003', 'items' => $many])->assertUnprocessable()->assertJsonValidationErrors('items');

    expect(approvalEvents())->toBe(0);
});

it('leaves the inbox decision of a task to its own page', function () {
    $task = verifiedTask('greeting');

    // The approvals take no choice: reject, send back and answer stay on the inbox page of the item.
    $this->postJson(route('molly.needs-you.approvals'), ['request' => 'choice-0001', 'choice' => 'rejected', 'items' => [approvalOfCard(reviewCard('greeting'))]])
        ->assertOk()->assertJsonPath('results.0.outcome', 'accepted');
    $this->get(route('molly.needs-you.show', ['task', $task->id]))->assertNotFound();
    expect(app(Decisions::class)->latest())->toBe([]);
});
