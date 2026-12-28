<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Facades\Queue;
use Sifrious\Molly\Actions\ReadFactory;
use Sifrious\Molly\Http\UiAssets;
use Sifrious\Molly\Tests\Support\FactoryFixture;

uses(RefreshDatabase::class);

/*
 * MME-10115. An open Factory page reads a snapshot once, then sends the cursor of its revision and
 * the revisions of the cards it holds. The server keeps nothing between two requests.
 */

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('inertia.testing.ensure_pages_exist', false);
    $this->runs = sys_get_temp_dir().'/molly-factory-live-'.bin2hex(random_bytes(6));
    config()->set('molly.runs.paths', $this->runs);
    $this->travelTo(FactoryFixture::read('replay')['observed_at']);
    FactoryFixture::seed('replay');
    FactoryFixture::writeRuns('replay', $this->runs);
    FactoryFixture::writeDecisions('replay');
});

afterEach(function () {
    File::deleteDirectory($this->runs);
});

/** @return list<array<string, mixed>> every card of a board, in the order of its states */
function liveCards(array $board): array
{
    return array_merge(...array_column($board['states'], 'cards'));
}

/** The query an open board sends: its cursor and the revisions of the cards it holds. */
function heldQuery(array $board, array $extra = []): string
{
    return http_build_query([...$extra, 'cursor' => $board['revision']['cursor'], 'held' => implode(',', array_column(liveCards($board), 'rev'))]);
}

/** What the page does with a changes answer: each card it holds keeps its place by ID and revision. */
function mergeHeld(array $board, array $changes): ?array
{
    $held = array_column(liveCards($board), null, 'id');
    $next = $changes['board'];
    foreach ($next['states'] as $index => $state) {
        foreach ($state['cards'] as $place => $card) {
            if (($card['held'] ?? false) === true) {
                if (($held[$card['id']]['rev'] ?? null) !== $card['rev']) {
                    return null;
                }
                $next['states'][$index]['cards'][$place] = $held[$card['id']];
            }
        }
    }

    return $next;
}

function startQueuedTask(): void
{
    DB::table('molly_tasks')->where('nickname', 'queued-task')->update([
        'status' => 'running', 'worker_id' => 'mac-studio:6160', 'attempt_number' => 1,
        'claimed_at' => now()->format('Y-m-d H:i:s'), 'heartbeat_at' => now()->format('Y-m-d H:i:s'),
        'lease_expires_at' => now()->addMinutes(2)->format('Y-m-d H:i:s'), 'updated_at' => now()->addSecond()->format('Y-m-d H:i:s'),
    ]);
}

it('gives the first snapshot a cursor with the schema, the build, the records and the digest', function () {
    $board = app(ReadFactory::class)->handle();
    $revision = $board['revision'];

    expect(array_keys($revision))->toBe(['schema', 'instance', 'sequence', 'digest', 'observedAt', 'cursor'])
        ->and($revision['schema'])->toBe(ReadFactory::SCHEMA)
        ->and($revision['sequence'])->toBe(19)
        ->and($revision['observedAt'])->toBe(now()->getTimestampMs())
        ->and($revision['cursor'])->toBe(implode('.', [ReadFactory::SCHEMA, $revision['instance'], 19, $revision['digest']]))
        ->and(collect(liveCards($board))->every(fn (array $card): bool => preg_match('/\A[0-9a-f]{16}\z/', $card['rev']) === 1))->toBeTrue()
        ->and($board['liveUrl'])->toBe(route('molly.factory.live'));

    $this->getJson('/molly/factory/live')->assertOk()
        ->assertHeader('Cache-Control', 'no-store, private')
        ->assertJsonPath('status', 'snapshot')
        ->assertJsonPath('revision.cursor', $revision['cursor'])
        ->assertJsonPath('build', app(UiAssets::class)->version())
        ->assertJsonPath('board.total', 25);
});

it('tells a page built from other page files to reload, before it reads the board', function () {
    $board = app(ReadFactory::class)->handle();

    $this->getJson('/molly/factory/live?'.http_build_query(['cursor' => $board['revision']['cursor'], 'build' => str_repeat('f', 32)]))->assertOk()
        ->assertExactJson(['status' => 'reset', 'reason' => 'build_changed', 'build' => app(UiAssets::class)->version()]);
    $this->getJson('/molly/factory/live?'.http_build_query(['cursor' => $board['revision']['cursor'], 'build' => app(UiAssets::class)->version() ?? '']))->assertOk()
        ->assertJsonPath('status', 'unchanged');
});

it('gives the same revision for the same records at the same moment', function () {
    $first = app(ReadFactory::class)->handle();
    $second = app(ReadFactory::class)->handle();

    expect($second['revision'])->toBe($first['revision'])
        ->and(array_column(liveCards($second), 'rev'))->toBe(array_column(liveCards($first), 'rev'));
});

it('answers unchanged with no board while nothing the page shows changed', function () {
    $board = app(ReadFactory::class)->handle();

    $answer = $this->getJson('/molly/factory/live?'.heldQuery($board))->assertOk()->json();

    expect($answer['status'])->toBe('unchanged')
        ->and($answer)->not->toHaveKey('board')
        ->and($answer['revision']['cursor'])->toBe($board['revision']['cursor'])
        ->and(strlen((string) json_encode($answer)))->toBeLessThan(600);
});

it('sends the cards that changed in full and every other card by ID and revision', function () {
    $board = app(ReadFactory::class)->handle();
    startQueuedTask();

    $answer = $this->getJson('/molly/factory/live?'.heldQuery($board))->assertOk()->json();
    $full = array_values(array_filter(liveCards($answer['board']), fn (array $card): bool => ! ($card['held'] ?? false)));

    expect($answer['status'])->toBe('changes')
        ->and($answer['base'])->toBe($board['revision']['cursor'])
        ->and(array_column($full, 'title'))->toBe(['queued-task'])
        ->and($full[0]['state'])->toBe('executing')
        ->and(count(liveCards($answer['board'])))->toBe(25);

    // The page that merges the changes holds the same board as a page that reads a new snapshot.
    $snapshot = app(ReadFactory::class)->handle();
    expect(mergeHeld($board, $answer))->toEqual($snapshot);
});

it('changes the revision when a lease expires although no record changed', function () {
    $board = app(ReadFactory::class)->handle();
    $this->travel(3)->minutes();

    $answer = $this->getJson('/molly/factory/live?'.heldQuery($board))->assertOk()->json();
    $changed = array_values(array_filter(liveCards($answer['board']), fn (array $card): bool => ! ($card['held'] ?? false)));

    expect($answer['status'])->toBe('changes')
        ->and(collect($changed)->firstWhere('title', 'executing-task')['state'])->toBe('interrupted');
});

it('sends every card in full to a page that names no revision it holds', function () {
    $board = app(ReadFactory::class)->handle();
    startQueuedTask();

    $answer = $this->getJson('/molly/factory/live?'.http_build_query(['cursor' => $board['revision']['cursor'], 'held' => 'not-a-revision,'.str_repeat('z', 16)]))->json();

    expect(collect(liveCards($answer['board']))->contains(fn (array $card): bool => $card['held'] ?? false))->toBeFalse()
        ->and(mergeHeld($board, $answer))->toEqual(app(ReadFactory::class)->handle());
});

it('reads no more held revisions than the limit', function () {
    $board = app(ReadFactory::class)->handle();
    startQueuedTask();
    $revisions = array_column(liveCards($board), 'rev');
    $padding = array_map(fn (int $number): string => str_pad(dechex($number), 16, '0', STR_PAD_LEFT), range(1, ReadFactory::HELD));

    $answer = app(ReadFactory::class)->changes(null, null, $board['revision']['cursor'], [...$padding, ...$revisions]);

    expect(collect(liveCards($answer['board']))->contains(fn (array $card): bool => $card['held'] ?? false))->toBeFalse();
});

it('tells the page to read a new snapshot when its cursor does not fit these records', function (Closure $change, string $reason) {
    $board = app(ReadFactory::class)->handle();
    $cursor = $change($board['revision']['cursor'], $this);

    $this->getJson('/molly/factory/live?'.http_build_query(['cursor' => $cursor]))->assertOk()
        ->assertJsonPath('status', 'reset')
        ->assertJsonPath('reason', $reason)
        ->assertJsonMissingPath('board');
})->with([
    'a cursor that is not one' => [fn (string $cursor) => 'yesterday', 'cursor_invalid'],
    'a digest that is not SHA-256' => [fn (string $cursor) => substr($cursor, 0, -1).'Z', 'cursor_invalid'],
    'another schema' => [fn (string $cursor) => '1'.substr($cursor, 1), 'schema_changed'],
    'a restart against other run folders' => [function (string $cursor, $test) {
        config()->set('molly.runs.paths', $test->runs.'/elsewhere');

        return $cursor;
    }, 'instance_changed'],
    'records restored from before the page read them' => [function (string $cursor) {
        DB::table('molly_lifecycle_events')->where('sequence', '>', 10)->delete();

        return $cursor;
    }, 'cursor_ahead'],
]);

it('scopes the answer to the workspace the page asks for', function () {
    $orchard = '018f3c2a-0000-7000-8000-00000000aaaa';
    $board = app(ReadFactory::class)->handle();

    // A page that switched to one workspace never gets a board of every workspace for it.
    $answer = $this->getJson('/molly/factory/live?'.heldQuery($board, ['workspace' => $orchard]))->json();

    expect($answer['status'])->toBe('changes')
        ->and($answer['board']['scope'])->toBe($orchard)
        ->and($answer['board']['total'])->toBe(11);
});

it('answers the page of one card with unchanged, a new snapshot, or not found', function () {
    $board = app(ReadFactory::class)->handle();
    $card = collect(liveCards($board))->firstWhere('title', 'queued-task');
    $live = route('molly.factory.tasks.live', $card['id']);

    $first = $this->getJson($live)->assertOk()->assertJsonPath('status', 'snapshot')->json();
    expect($first['card']['liveUrl'])->toBe($live)
        ->and($first['card']['revision']['cursor'])->toBe($first['revision']['cursor']);

    $this->getJson($live.'?cursor='.$first['revision']['cursor'])->assertOk()->assertJsonPath('status', 'unchanged')->assertJsonMissingPath('card');

    startQueuedTask();
    $this->getJson($live.'?cursor='.$first['revision']['cursor'])->assertOk()
        ->assertJsonPath('status', 'snapshot')
        ->assertJsonPath('card.state', 'executing');

    $this->getJson($live.'?cursor=yesterday')->assertOk()->assertJsonPath('status', 'reset')->assertJsonPath('reason', 'cursor_invalid');
    $this->getJson(route('molly.factory.tasks.live', str_repeat('0', 20)))->assertNotFound();
});

it('keeps the board and the card page bounded when a journal is long', function () {
    $directory = $this->runs.'/long-journal';
    File::ensureDirectoryExists($directory);
    File::put($directory.'/task.json', json_encode(['id' => 'orc-99-long', 'title' => 'A long journal', 'repo' => '/srv/apps/orchard']));
    $text = '';
    $previous = '';
    foreach (range(0, 4999) as $seq) {
        $entry = $seq === 0 ? ['phase' => 'started'] : ['phase' => 'intent', 'command' => 'verify', 'inputs' => ['attempt' => $seq]];
        $raw = json_encode([...$entry, 'at_ms' => 1797757200000 + $seq, 'seq' => $seq, 'epoch' => 1, 'prev_sha256' => $previous], JSON_UNESCAPED_SLASHES);
        $text .= $raw."\n";
        $previous = hash('sha256', $raw);
    }
    File::put($directory.'/journal.jsonl', $text);

    $board = app(ReadFactory::class)->handle();
    $card = collect(liveCards($board))->firstWhere('title', 'A long journal');
    $page = app(ReadFactory::class)->task($card['id']);

    expect(strlen((string) json_encode($card)))->toBeLessThan(2000)
        ->and($page['events'])->toHaveCount(ReadFactory::EVENTS)
        ->and($page['eventsTotal'])->toBe(5000)
        ->and(end($page['events'])['text'])->toBe('Checks started, attempt 4999')
        ->and(strlen((string) json_encode($page)))->toBeLessThan(120_000);
});

it('dispatches nothing, writes nothing and asks no model while pages are open', function () {
    Queue::fake();
    Process::fake();
    $rows = fn (): array => [DB::table('molly_tasks')->orderBy('id')->get()->all(), DB::table('molly_runs')->orderBy('id')->get()->all(), DB::table('molly_lifecycle_events')->orderBy('sequence')->get()->all()];
    $files = fn (): array => collect(File::allFiles($this->runs))->mapWithKeys(fn ($file) => [$file->getPathname() => hash_file('sha256', $file->getPathname())])->all();
    [$rowsBefore, $filesBefore] = [$rows(), $files()];

    $board = app(ReadFactory::class)->handle();
    foreach (range(1, 3) as $poll) {
        $this->getJson('/molly/factory/live?'.heldQuery($board))->assertOk();
        $this->getJson('/molly/factory/live')->assertOk();
    }
    $this->getJson(route('molly.factory.tasks.live', liveCards($board)[0]['id']))->assertOk();

    // TestCase sets Http::preventStrayRequests(), so a request to a model would have failed the test.
    Queue::assertNothingPushed();
    Process::assertNothingRan();
    expect($rows())->toEqual($rowsBefore)->and($files())->toBe($filesBefore);
});

it('keeps the live answers behind the local interface switch and the loopback check', function () {
    $board = app(ReadFactory::class)->handle();
    $card = liveCards($board)[0];

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.1']);
    $this->getJson('/molly/factory/live')->assertForbidden();
    $this->getJson(route('molly.factory.tasks.live', $card['id']))->assertForbidden();

    $this->withServerVariables(['REMOTE_ADDR' => '127.0.0.1']);
    config(['molly.ui.enabled' => false]);
    $this->getJson('/molly/factory/live')->assertNotFound();
});
