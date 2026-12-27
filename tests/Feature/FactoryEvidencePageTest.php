<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Inertia\Testing\AssertableInertia as Assert;
use Sifrious\Molly\Actions\ReadFactory;
use Sifrious\Molly\Actions\ReadFactoryRecords;
use Sifrious\Molly\Tests\Support\FactoryFixture;

uses(RefreshDatabase::class);

const EVIDENCE_API_KEY = 'sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ012345';
const EVIDENCE_ENV_SECRET = 'orchard-database-password-9f3a71';

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('inertia.testing.ensure_pages_exist', false);
    $this->root = sys_get_temp_dir().'/molly-factory-evidence-'.bin2hex(random_bytes(6));
    $this->runs = $this->root.'/runs';
    $this->workspace = $this->root.'/orchard';
    config()->set('molly.runs.paths', $this->runs);
    $this->travelTo(FactoryFixture::read('evidence')['observed_at']);

    // The saved tasks of the fixture live in a workspace whose .env names a secret.
    File::ensureDirectoryExists($this->workspace);
    File::put($this->workspace.'/.env', 'DB_PASSWORD='.EVIDENCE_ENV_SECRET."\n");
    FactoryFixture::seed('evidence');
    FactoryFixture::writeRuns('evidence', $this->runs);
    DB::table('molly_tasks')->update(['workspace' => $this->workspace]);
    foreach (DB::table('molly_runs')->get() as $run) {
        DB::table('molly_runs')->where('id', $run->id)->update(['workspace' => $this->workspace, 'report' => str_replace('__ENV_SECRET__', EVIDENCE_ENV_SECRET, $run->report)]);
    }
});

afterEach(function () {
    File::deleteDirectory($this->root);
});

/** @return array<string, mixed> the page of the card with this title */
function evidencePage(string $title): array
{
    $factory = app(ReadFactory::class);
    $card = collect($factory->handle()['states'])->flatMap(fn ($state) => $state['cards'])->firstWhere('title', $title) ?? throw new RuntimeException('No card is titled '.$title);

    return $factory->task($card['id']);
}

it('shows the loop steps and the evidence of a run on the page of its card', function () {
    $page = evidencePage('Say queued: false');

    $this->get($page['url'])->assertOk()->assertInertia(fn (Assert $inertia) => $inertia
        ->component('Factory/Show', false)
        ->has('card.loop.steps', 12)
        ->where('card.loop.source', 'current')
        ->where('card.loop.steps.4.step', 'fix')
        ->where('card.loop.steps.4.state', 'accepted')
        ->where('card.loop.next.step', 'system_check')
        ->where('card.evidence.retrieval.status', 'frozen')
        ->where('card.evidence.retrieval.framework.packageVersion', 'v12.4.0')
        ->where('card.evidence.retrieval.selectedCount', 3)
        ->where('card.evidence.tarpit.counts.passed', 7)
        ->where('card.evidence.tests.green.status', 'PASS')
        ->where('card.evidence.tests.green.commands.0.exitStatus', 0)
        ->where('card.links', fn ($links) => collect($links)->pluck('url')->contains(route('molly.loop.index')) && collect($links)->pluck('url')->contains(route('molly.status'))));
});

it('shows the evidence of a saved task from its whole run report and links its run page', function () {
    $page = evidencePage('evidence-task');

    expect(array_column($page['evidence']['tarpit']['checks'], 'status', 'code'))->toBe(['A' => 'passed', 'B' => 'failed', 'C' => 'passed', 'D' => 'skipped', 'E' => 'refused', 'F' => 'missing', 'G' => 'not_executed'])
        ->and($page['evidence']['tests']['lock'])->toBe(['approvedBy' => 'mary', 'digest' => str_repeat('a', 64)])
        ->and($page['evidence']['tests']['red']['classification'])->toBe('missing_behavior')
        ->and(array_column($page['evidence']['complexity']['probes'], 'key'))->toBe(['c1', 'c2', 'c3'])
        ->and($page['loop']['source'])->toBe('missing')
        ->and($page['loop']['note'])->toStartWith('A saved task does not run the twelve-step loop')
        ->and(array_unique(array_column($page['loop']['steps'], 'state')))->toBe(['not_executed'])
        ->and(collect($page['links'])->pluck('url')->all())->toContain(route('molly.runs.show', $page['runId']), route('molly.tasks.show', $page['taskId']), route('molly.loop.index'));
});

it('masks secrets in everything a run wrote', function (string $title) {
    $page = evidencePage($title);
    $html = $this->get($page['url'])->assertOk()->getContent();
    $json = $this->getJson($page['url'])->assertOk()->getContent();

    expect($html)->not->toContain(EVIDENCE_API_KEY)->not->toContain(EVIDENCE_ENV_SECRET)->not->toContain('lease-token-must-stay-private')
        ->and($json)->not->toContain(EVIDENCE_API_KEY)->not->toContain(EVIDENCE_ENV_SECRET)
        ->and($json)->toContain('[redacted:');
})->with(['evidence-task', 'Say queued: false', 'Statement sent back']);

it('masks the secret of the workspace .env in the Tarpit evidence and its finding', function () {
    $tarpit = evidencePage('evidence-task')['evidence']['tarpit'];

    expect($tarpit['checks'][1]['evidence'])->toBe('GreetingController reads the token [redacted:api_key] and [redacted:DB_PASSWORD] in the action.')
        ->and($tarpit['findings'][0]['problem'])->toBe('The controller decides the greeting and reads [redacted:DB_PASSWORD] from the request.');
});

it('shows no evidence when the .env of the workspace cannot be read', function () {
    skipWhenRootIgnoresPermissions();
    chmod($this->workspace.'/.env', 0000);

    try {
        $page = evidencePage('evidence-task');
    } finally {
        chmod($this->workspace.'/.env', 0600);
    }

    expect($page['title'])->toBe('evidence-task')
        ->and($page['evidence'])->toBeNull()
        ->and($page['loop'])->toBeNull()
        ->and($page['events'])->toBe([])
        ->and(json_encode($page))->not->toContain(EVIDENCE_ENV_SECRET);
})->skip(fn () => ! is_readable('/etc/hosts'), 'This check needs a file system with permissions.');

it('does not show a pack whose file changed after the run froze it', function () {
    File::append($this->runs.'/evi-1-accepted/work/evidence-pack-e1.v2.json', ' ');

    $retrieval = evidencePage('Say queued: false')['evidence']['retrieval'];

    expect($retrieval)->toMatchArray(['status' => 'stale', 'selected' => [], 'framework' => null, 'selectedCount' => 3])
        ->and($retrieval['reason'])->toBe('The pack file changed after the run froze it. Its contents are not shown.');
});

it('reads a pack file only from the work folder of its run', function (string $file, string $status) {
    $outside = $this->root.'/outside.json';
    File::put($outside, FactoryFixture::packBytes(FactoryFixture::read('evidence'), 'evi-1-accepted'));
    $run = $this->runs.'/evi-1-accepted';
    @symlink($outside, $run.'/work/evidence-pack-e9.v2.json');

    $read = app(ReadFactoryRecords::class)->evidencePack($run, ['file' => $file, 'canonical_bytes_sha256' => hash_file('sha256', $outside)]);

    expect($read['status'])->toBe($status)->and($read['pack'])->toBeNull();
})->with([
    'a path that leaves the run folder' => ['../../outside.json', 'refused'],
    'an absolute path' => ['/etc/hosts', 'refused'],
    'another file of the run folder' => ['task.json', 'refused'],
    'a pack name with a folder before it' => ['work/../work/evidence-pack-e1.v2.json', 'refused'],
    'a link to a file outside the run folder' => ['work/evidence-pack-e9.v2.json', 'missing'],
    'a pack that is not there' => ['work/evidence-pack-e7.v2.json', 'missing'],
]);

it('reads the pack the journal names when its bytes are the ones the journal recorded', function () {
    $run = $this->runs.'/evi-1-accepted';
    $sha = hash_file('sha256', $run.'/work/evidence-pack-e1.v2.json');

    $read = app(ReadFactoryRecords::class)->evidencePack($run, ['file' => 'work/evidence-pack-e1.v2.json', 'canonical_bytes_sha256' => $sha]);

    expect($read['status'])->toBe('frozen')->and($read['pack']['schema'])->toBe('molly.evidence_pack.v2');
});

it('marks the steps stale when loop.json is edited after the run', function () {
    $path = $this->runs.'/evi-1-accepted/loop.json';
    File::put($path, str_replace('Agents repeat a start.', 'Agents repeat a start twice.', File::get($path)));

    $page = evidencePage('Say queued: false');

    expect($page['state'])->toBe('stale_evidence')
        ->and($page['loop']['source'])->toBe('changed')
        ->and(array_count_values(array_column($page['loop']['steps'], 'state')))->toBe(['stale' => 5, 'not_executed' => 7])
        ->and($page['loop']['next'])->toBeNull()
        ->and($page['evidence']['tests']['green'])->toMatchArray(['status' => 'stale', 'was' => 'PASS'])
        ->and($page['evidence']['tarpit']['counts'])->toMatchArray(['stale' => 7, 'passed' => 0]);
});

it('works out the digest of a handed-over record the way molly-loop does', function () {
    $bytes = '{"run":{"entries":[{"entry":"handoff","record":{"step":"evidence","outcome":"reproduced","notes":{},"runs":[2,1]}},{"entry":"close","reason":"done","by":{}}]}}';

    expect(ReadFactoryRecords::recordDigests($bytes))->toBe([0 => hash('sha256', '{"notes":{},"outcome":"reproduced","runs":[2,1],"step":"evidence"}')]);
});
