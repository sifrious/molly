<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Inertia\Testing\AssertableInertia as Assert;
use Sifrious\Molly\Actions\ReadFactory;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Models\Orb;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Tests\Support\FactoryFixture;

uses(RefreshDatabase::class);

/** Every route Molly had before the Factory, as method, URI and name. */
const ROUTES_BEFORE_FACTORY = [
    'GET|HEAD molly molly.tasks.index',
    'GET|HEAD molly/readiness molly.readiness',
    'GET|HEAD molly/status/bar molly.status.bar',
    'GET|HEAD molly/graph molly.graph',
    'POST molly/graph/index molly.graph.index',
    'GET|HEAD molly/screens molly.screens.index',
    'GET|HEAD molly/screens/images/{sha256} molly.screens.image',
    'GET|HEAD molly/screens/{slug} molly.screens.show',
    'GET|HEAD molly/change-impact molly.change-impact',
    'GET|HEAD molly/learn molly.learning-paths.index',
    'GET|HEAD molly/learn/{templateId} molly.learning-paths.show',
    'GET|HEAD molly/phone molly.phone-components',
    'GET|HEAD molly/guide molly.guide',
    'GET|HEAD molly/plans molly.plans.index',
    'POST molly/plans/{plan}/suggest molly.plans.suggest',
    'GET|HEAD molly/plans/create molly.plans.create',
    'POST molly/plans molly.plans.store',
    'GET|HEAD molly/plans/{plan} molly.plans.show',
    'POST molly/plans/{plan}/answers molly.plans.answers',
    'POST molly/plans/{plan}/tasks molly.plans.tasks',
    'GET|HEAD molly/tasks/create molly.tasks.create',
    'POST molly/tasks molly.tasks.store',
    'GET|HEAD molly/tasks/{task} molly.tasks.show',
    'GET|HEAD molly/tasks/{task}/connections molly.tasks.connections',
    'POST molly/tasks/{task}/connections molly.tasks.connections.link',
    'POST molly/tasks/{task}/connections/refresh molly.tasks.connections.refresh',
    'POST molly/tasks/{task}/advice molly.tasks.advice',
    'POST molly/tasks/{task}/name molly.tasks.name',
    'POST molly/tasks/{task}/start molly.tasks.start',
    'POST molly/tasks/{task}/retry molly.tasks.retry',
    'POST molly/tasks/{task}/stop molly.tasks.stop',
    'GET|HEAD molly/runs/{run} molly.runs.show',
    'POST molly/runs/{run}/ask molly.runs.ask',
    'GET|HEAD molly/loop molly.loop.index',
    'POST molly/loop/steps molly.loop.store',
    'POST molly/loop/steps/{id} molly.loop.update',
    'POST molly/loop/steps/{id}/toggle molly.loop.toggle',
    'POST molly/loop/steps/{id}/move molly.loop.move',
    'POST molly/loop/steps/{id}/delete molly.loop.destroy',
    'GET|HEAD molly/assets/{path} molly.assets',
    'GET|HEAD molly/needs-you molly.needs-you',
    'POST molly/needs-you molly.needs-you.decide',
    'GET|HEAD molly/needs-you/{kind}/{id} molly.needs-you.show',
    'POST molly/needs-you/{kind}/{id} molly.needs-you.resolve',
    'GET|HEAD molly/status molly.status',
    'GET|HEAD molly/tickets molly.tickets.index',
    'GET|HEAD molly/tickets/upcoming molly.tickets.upcoming',
    'GET|HEAD molly/tickets/milestones molly.tickets.milestones',
    'GET|HEAD molly/tickets/{key} molly.tickets.show',
];

const FACTORY_ORCHARD = '018f3c2a-0000-7000-8000-00000000aaaa';

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('inertia.testing.ensure_pages_exist', false);
    $this->runs = sys_get_temp_dir().'/molly-factory-'.bin2hex(random_bytes(6));
    config()->set('molly.runs.paths', $this->runs);
    $this->travelTo(FactoryFixture::read('replay')['observed_at']);
});

afterEach(function () {
    File::deleteDirectory($this->runs);
});

/** Save the replay fixture as Molly saves it: rows, run folders and inbox decisions. */
function saveReplayFixture(string $runs): void
{
    FactoryFixture::seed('replay');
    FactoryFixture::writeRuns('replay', $runs);
    FactoryFixture::writeDecisions('replay');
}

/** @return array<string, int> */
function factoryCounts(array $factory): array
{
    return array_column($factory['states'], 'count', 'id');
}

/** @return array<string, mixed> */
function factoryCard(array $factory, string $title): array
{
    $cards = array_merge(...array_column($factory['states'], 'cards'));

    return collect($cards)->firstWhere('title', $title) ?? throw new RuntimeException('No card is titled '.$title);
}

it('shows an empty board with four lanes and no made-up card', function () {
    $this->get('/molly/factory')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->component('Factory/Index', false)
        ->where('factory.total', 0)
        ->where('factory.scope', null)
        ->where('factory.workspaces', [])
        ->where('factory.error', null)
        ->where('factory.problems', [])
        ->where('factory.observedAt', now()->getTimestampMs())
        ->where('factory.states', fn ($states) => collect($states)->where('lane', true)->pluck('label')->all() === ['Queued', 'Executing', 'Needs you', 'Verified']
            && collect($states)->where('lane', false)->pluck('label')->all() === ['Failed', 'Technically blocked', 'Interrupted', 'Delivered', 'Stale evidence', 'Unknown']
            && collect($states)->sum('count') === 0
            && collect($states)->every(fn ($state) => $state['cards'] === [] && $state['moreUrl'] === null)));
});

it('shows every saved task and loop run in the state its records give it', function () {
    saveReplayFixture($this->runs);

    $factory = app(ReadFactory::class)->handle();

    expect(factoryCounts($factory))->toBe([
        'queued' => 1, 'executing' => 3, 'needs_you' => 3, 'verified' => 3, 'failed' => 2,
        'technically_blocked' => 2, 'interrupted' => 4, 'delivered' => 2, 'stale_evidence' => 2, 'unknown' => 3,
    ])
        ->and($factory['total'])->toBe(25)
        ->and($factory['cursor']['lifecycle_sequence'])->toBe(19)
        ->and($factory['claimable'])->toBe(['start' => 1, 'retry' => 3]);

    $this->get('/molly/factory')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->component('Factory/Index', false)
        ->where('factory.total', 25)
        ->has('factory.workspaces', 4));
});

it('shows the ticket or local ID, phase, attempt, worker, outcome and evidence link on a card', function () {
    saveReplayFixture($this->runs);
    $factory = app(ReadFactory::class)->handle();

    $executing = factoryCard($factory, 'executing-task');
    expect($executing)->toMatchArray([
        'origin' => 'task', 'localId' => '018f3c2a', 'ticket' => null, 'category' => null, 'state' => 'executing', 'stateLabel' => 'Executing',
        'phase' => 'Reviewing complexity', 'attempt' => 1, 'attempts' => 1, 'worker' => ['id' => 'mac-studio:5150', 'live' => true], 'problems' => [],
    ])
        ->and($executing['startedAt'])->toBe(now()->subMinutes(2)->getTimestampMs())
        ->and($executing['url'])->toBe(route('molly.factory.tasks.show', $executing['id']));

    expect(factoryCard($factory, 'delivered-task'))->toMatchArray([
        'ticket' => 'ORC-6', 'state' => 'delivered', 'approval' => 'approved', 'delivered' => ['hub_report', 'pull_request', 'merge'],
    ])
        ->and(factoryCard($factory, 'Say queued: false'))->toMatchArray(['origin' => 'loop', 'ticket' => 'ORC-14', 'localId' => 'orc-14-reply-shape', 'state' => 'verified', 'approval' => 'approved', 'attempts' => 2])
        ->and(factoryCard($factory, 'Rejected by a person'))->toMatchArray(['state' => 'failed', 'reason' => 'rejected_by_person', 'approval' => 'rejected'])
        ->and(array_column(factoryCard($factory, 'Damaged journal')['problems'], 'code'))->toBe(['journal_corrupt'])
        ->and(array_column(factoryCard($factory, 'abandoned-task')['problems'], 'code'))->toBe(['lease_expired']);
});

it('lists the workers Molly has on record and no crew of a fixed size', function () {
    saveReplayFixture($this->runs);

    $factory = app(ReadFactory::class)->handle();
    $workers = collect($factory['workers']);

    expect($factory['capacity']['slots'])->toBe(['value' => 1, 'basis' => 'configured'])
        ->and($factory['capacity']['multiWorker'])->toBeFalse()
        ->and($factory['capacity']['leaseSeconds'])->toBe(['value' => 120, 'basis' => 'configured'])
        ->and($factory['capacity']['memoryAvailable'])->toBe(['value' => null, 'basis' => 'unknown'])
        ->and($workers->where('slot', true)->pluck('kind')->all())->toBe(['queue_worker'])
        ->and($workers->firstWhere('kind', 'queue_worker'))->toMatchArray(['state' => 'offline', 'reason' => 'not_started', 'assignment' => null])
        ->and($workers->pluck('key')->all())->toBe($workers->pluck('key')->unique()->values()->all());

    $executing = factoryCard($factory, 'executing-task');
    $holder = $workers->firstWhere('id', $executing['workerId']);
    expect($holder)->toMatchArray(['key' => 'claim:mac-studio:5150', 'kind' => 'claim', 'state' => 'assigned', 'slot' => false])
        ->and($holder['assignment'])->toMatchArray(['title' => 'executing-task', 'url' => $executing['url']])
        ->and($holder['facts']['memory'])->toBe(['value' => null, 'basis' => 'unknown'])
        // The tests run on the sync queue, which QueueTask refuses, so a start could not be queued either.
        ->and(array_column(factoryCard($factory, 'queued-task')['blockers'], 'kind'))->toBe(['queue', 'write_scope', 'capacity'])
        ->and(factoryCard($factory, 'authoring-task')['blockers'])->toBe([]);

    Orb::query()->create(['name' => 'blue-orb', 'provider' => 'local', 'device' => 'mac-studio', 'runtime' => 'ollama', 'model' => 'qwen3-coder:30b', 'repository_path' => '/srv/apps/orchard', 'repository_git_dir' => '/srv/apps/orchard/.git', 'worktree_root' => '/srv/orbs/blue', 'health' => 'healthy']);
    $withOrb = app(ReadFactory::class)->handle();

    expect($withOrb['capacity']['slots']['value'])->toBe(2)
        ->and($withOrb['capacity']['multiWorker'])->toBeTrue()
        ->and(collect($withOrb['workers'])->firstWhere('kind', 'orb'))->toMatchArray(['label' => 'Orb blue-orb', 'state' => 'offline', 'reason' => 'not_started', 'slot' => true]);

    $this->get($executing['url'])->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('card.rosterWorker.key', 'claim:mac-studio:5150')
        ->where('card.rosterWorker.assignment.title', 'executing-task'));
});

it('counts and lists only the workspace in scope', function () {
    saveReplayFixture($this->runs);

    $this->get('/molly/factory?workspace='.FACTORY_ORCHARD)->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('factory.scope', FACTORY_ORCHARD)
        ->where('factory.total', 11)
        ->where('factory.states', fn ($states) => collect($states)->sum('count') === 11
            && collect($states)->flatMap(fn ($state) => $state['cards'])->every(fn ($card) => $card['origin'] === 'task' && $card['workspaceLabel'] === 'orchard'))
        ->has('factory.workspaces', 4)
        ->where('factory.workspaces', fn ($workspaces) => collect($workspaces)->sum('cards') === 25
            && collect($workspaces)->firstWhere('key', FACTORY_ORCHARD)['url'] === route('molly.factory', ['workspace' => FACTORY_ORCHARD])));

    $this->get('/molly/factory?workspace=/nowhere')->assertOk()->assertInertia(fn (Assert $page) => $page->where('factory.total', 0)->has('factory.workspaces', 4));
});

it('shows saved tasks alone, and run folders alone when the tables are missing', function () {
    FactoryFixture::seed('replay');
    expect(app(ReadFactory::class)->handle())->toMatchArray(['total' => 14, 'error' => null]);

    FactoryFixture::writeRuns('replay', $this->runs);
    // A database that was never migrated has none of Molly's tables.
    config(['database.connections.unmigrated' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
    DB::setDefaultConnection('unmigrated');
    $factory = app(ReadFactory::class)->handle();

    expect($factory['total'])->toBe(11)
        ->and($factory['error'])->toBe('Saved tasks could not be read. Run php artisan migrate.')
        ->and(collect($factory['states'])->flatMap(fn ($state) => $state['cards'])->pluck('origin')->unique()->all())->toBe(['loop']);

    DB::setDefaultConnection('sqlite');
});

it('keeps a long title to one line of a card', function () {
    Task::query()->create(['prompt' => str_repeat('A very long request ', 40), 'workspace' => '/srv/apps/orchard', 'paths' => [], 'test_path' => 'tests/LongTest.php']);
    $long = str_repeat('Longtitle', 60);
    File::ensureDirectoryExists($this->runs.'/long-run');
    File::put($this->runs.'/long-run/task.json', json_encode(['id' => 'long-run', 'title' => $long, 'repo' => '.']));
    File::put($this->runs.'/long-run/journal.jsonl', '');

    $factory = app(ReadFactory::class)->handle();
    $titles = collect($factory['states'])->flatMap(fn ($state) => $state['cards'])->pluck('title');

    expect($titles->first(fn ($title) => str_starts_with($title, 'A very long')))->toEndWith('...')->toStartWith('A very long request A very long request')
        ->and(strlen($titles->first(fn ($title) => str_starts_with($title, 'A very long'))))->toBeLessThanOrEqual(103)
        ->and($titles)->toContain($long);
    $this->get('/molly/factory')->assertOk();
});

it('loads the first cards of a state and the rest on request', function () {
    foreach (range(1, ReadFactory::WINDOW + 6) as $number) {
        Task::query()->create(['nickname' => 'queued-'.$number, 'prompt' => 'Wait', 'workspace' => '/srv/apps/orchard', 'paths' => [], 'test_path' => 'tests/WaitTest.php']);
    }

    $queued = collect(app(ReadFactory::class)->handle()['states'])->firstWhere('id', 'queued');
    expect($queued['count'])->toBe(30)->and($queued['cards'])->toHaveCount(24)->and($queued['moreUrl'])->toBe(route('molly.factory', ['show' => 'queued']));

    $this->get('/molly/factory?show=queued')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('factory.states.0.count', 30)
        ->has('factory.states.0.cards', 30)
        ->where('factory.states.0.moreUrl', null));
});

it('loads the runs, the evidence and the events only on the page of a card', function () {
    saveReplayFixture($this->runs);
    $factory = app(ReadFactory::class)->handle();
    $card = factoryCard($factory, 'retried-task');

    expect($card)->not->toHaveKeys(['runs', 'artifacts', 'events', 'delivery', 'workerLease']);
    $latestRun = DB::table('molly_runs')->where('task_id', $card['taskId'])->where('status', 'completed')->value('id');

    $this->get($card['url'])->assertOk()->assertInertia(fn (Assert $page) => $page
        ->component('Factory/Show', false)
        ->where('card.title', 'retried-task')
        ->where('card.state', 'verified')
        ->where('card.approval', 'awaiting')
        ->where('card.meaning', 'The required checks passed and the receipt matches the current records.')
        ->has('card.runs', 2)
        ->where('card.runs.0.status', 'failed')
        ->where('card.runId', $latestRun)
        ->where('card.runs.1.url', route('molly.runs.show', $latestRun))
        ->where('card.artifacts', fn ($artifacts) => collect($artifacts)->pluck('kind')->all() === ['protected_test', 'verification_receipt', 'verification_receipt', 'diff'])
        ->where('card.events', fn ($events) => collect($events)->pluck('text')->all() === ['Failed', 'Retry scheduled', 'Verification finished', 'Approval requested'])
        ->where('card.boardUrl', route('molly.factory', ['workspace' => FACTORY_ORCHARD]))
        ->where('card.links.0.url', route('molly.tasks.show', $card['taskId'])));

    $loop = factoryCard($factory, 'Say queued: false');
    $this->get($loop['url'])->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('card.runId', 'orc-14-reply-shape-2')
        ->where('card.workerLease.generation', 1)
        ->where('card.decision.choice', 'accepted')
        ->where('card.runs.0.url', null)
        ->where('card.events', fn ($events) => collect($events)->pluck('text')->contains('Run finished: passed')));
});

it('answers the page of a card as JSON, and refuses a card it does not have', function () {
    saveReplayFixture($this->runs);
    $card = factoryCard(app(ReadFactory::class)->handle(), 'stale-receipt');

    $this->getJson($card['url'])->assertOk()
        ->assertJsonPath('state', 'stale_evidence')
        ->assertJsonPath('problems.0.code', 'receipt_test_changed')
        ->assertJsonPath('taskId', $card['taskId']);

    $this->get('/molly/factory/tasks/'.str_repeat('0', 20))->assertNotFound();
    $this->get('/molly/factory/tasks/..%2F..%2Fetc')->assertNotFound();
    $this->get('/molly/factory/tasks/not-a-card')->assertNotFound();
});

it('serves the board and a card without JavaScript', function () {
    saveReplayFixture($this->runs);
    $card = factoryCard(app(ReadFactory::class)->handle(), 'verified-unapproved');

    $this->get('/molly/factory')->assertOk()
        ->assertSee('<noscript>', false)
        ->assertSeeInOrder(['Queued', 'queued-task', 'Executing', 'executing-task', 'Needs you', 'Verified', 'verified-unapproved', 'Failed', 'Stale evidence', 'Unknown'])
        ->assertSee('href="'.$card['url'].'"', false)
        ->assertSee('Line 7 does not follow the line before it.')
        ->assertDontSee('lease-token-must-stay-private');

    $this->get($card['url'])->assertOk()
        ->assertSee('<noscript>', false)
        ->assertSee('Back to the Factory')
        ->assertSee(str_repeat('b', 64));
});

it('changes no row and no file when the pages are read', function () {
    saveReplayFixture($this->runs);
    $rows = fn (): array => [DB::table('molly_tasks')->orderBy('id')->get()->all(), DB::table('molly_runs')->orderBy('id')->get()->all(), DB::table('molly_lifecycle_events')->orderBy('sequence')->get()->all()];
    $files = fn (): array => collect(File::allFiles($this->runs))->mapWithKeys(fn ($file) => [$file->getPathname() => hash_file('sha256', $file->getPathname())])->all();
    [$rowsBefore, $filesBefore] = [$rows(), $files()];

    $factory = app(ReadFactory::class)->handle();
    $this->get('/molly/factory')->assertOk();
    $this->get(factoryCard($factory, 'abandoned-task')['url'])->assertOk();
    $this->get(factoryCard($factory, 'Stopped half way')['url'])->assertOk();

    expect($rows())->toEqual($rowsBefore)
        ->and($files())->toBe($filesBefore)
        ->and(DB::table('molly_tasks')->where('nickname', 'abandoned-task')->value('status'))->toBe('running');
});

it('links the Factory from the navigation of every Blade page', function (string $path) {
    $this->get($path)->assertOk()->assertSee('href="'.route('molly.factory').'"', false);
})->with(['/molly', '/molly/readiness', '/molly/plans', '/molly/loop']);

it('links the Factory from the navigation of every React page', function (string $path) {
    $this->get($path)->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('nav', fn ($nav) => collect($nav)->pluck('href', 'label')->get('Factory') === route('molly.factory')));
})->with(['/molly/status', '/molly/needs-you', '/molly/factory']);

it('leaves every earlier route as it was', function () {
    $routes = [];
    foreach (app('router')->getRoutes() as $route) {
        if (str_starts_with((string) $route->getName(), 'molly.')) {
            $routes[] = implode('|', $route->methods()).' '.$route->uri().' '.$route->getName();
        }
    }

    expect(array_values(array_diff($routes, ROUTES_BEFORE_FACTORY)))->toBe([
        'POST molly/needs-you/approvals molly.needs-you.approvals',
        'GET|HEAD molly/factory molly.factory',
        'GET|HEAD molly/factory/live molly.factory.live',
        'GET|HEAD molly/factory/tasks/{task} molly.factory.tasks.show',
        'GET|HEAD molly/factory/tasks/{task}/live molly.factory.tasks.live',
    ])->and(array_values(array_diff(ROUTES_BEFORE_FACTORY, $routes)))->toBe([]);
});

it('stays behind the local interface switch', function () {
    config(['molly.ui.enabled' => false]);

    $this->get('/molly/factory')->assertNotFound();
    $this->get('/molly/factory/tasks/'.str_repeat('0', 20))->assertNotFound();
});

it('does not offer a retry the attempt rule refuses', function () {
    $exhausted = Task::query()->create(['nickname' => 'exhausted-task', 'prompt' => 'Fail', 'workspace' => '/srv/apps/orchard', 'paths' => [], 'test_path' => 'tests/FailTest.php', 'status' => 'failed', 'attempt_number' => 1]);
    Run::query()->create(['task_id' => $exhausted->id, 'workspace' => '/srv/apps/orchard', 'status' => 'failed', 'prompt' => 'Fail', 'report' => []]);
    $retryable = Task::query()->create(['nickname' => 'retryable-task', 'prompt' => 'Fail', 'workspace' => '/srv/apps/vineyard', 'paths' => [], 'test_path' => 'tests/FailTest.php', 'status' => 'failed', 'attempt_number' => 1]);
    Run::query()->create(['task_id' => $retryable->id, 'workspace' => '/srv/apps/vineyard', 'status' => 'failed', 'prompt' => 'Fail', 'report' => []]);
    config()->set('molly.max_attempts', 1);

    try {
        app(LocalAgentBus::class)->refuseUnclaimable(Task::query()->find($exhausted->id), true);
        $refused = null;
    } catch (RuntimeException $e) {
        $refused = $e->getMessage();
    }
    $factory = app(ReadFactory::class)->handle();
    $cards = collect($factory['states'])->flatMap(fn (array $state): array => $state['cards'])->keyBy('title');

    expect($refused)->toStartWith('ATTEMPT_LIMIT_REACHED')
        ->and($cards['exhausted-task']['claimable'])->toBeNull()
        ->and($factory['claimable']['retry'])->toBe(0);

    config()->set('molly.max_attempts', 3);
    $factory = app(ReadFactory::class)->handle();
    $cards = collect($factory['states'])->flatMap(fn (array $state): array => $state['cards'])->keyBy('title');

    expect($cards['exhausted-task']['claimable'])->toBe('retry')
        ->and($cards['retryable-task']['claimable'])->toBe('retry')
        ->and($factory['claimable']['retry'])->toBe(2);
});

it('shows the board when a saved task has a damaged updated_at', function () {
    $task = Task::query()->create(['nickname' => 'damaged-date', 'prompt' => 'Wait', 'workspace' => '/srv/apps/orchard', 'paths' => [], 'test_path' => 'tests/WaitTest.php', 'status' => 'failed']);
    DB::table('molly_tasks')->where('id', $task->id)->update(['updated_at' => 'not-a-date']);

    $this->get('/molly/factory')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->component('Factory/Index', false)
        ->where('factory.total', 1));
    $this->get(factoryCard(app(ReadFactory::class)->handle(), 'damaged-date')['url'])->assertOk();
});
