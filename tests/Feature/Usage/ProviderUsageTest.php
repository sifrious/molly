<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\GetProviderUsage;
use Sifrious\Molly\Hardware\HardwareProbe;
use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\SettingsStore;
use Sifrious\Molly\Usage\ClaudeCodeUsageCollector;
use Sifrious\Molly\Usage\CredentialedProviders;
use Sifrious\Molly\Usage\OllamaUsageCollector;
use Sifrious\Molly\Usage\ProviderUsage;
use Sifrious\Molly\Usage\RoutingAdvisor;
use Sifrious\Molly\Usage\UsageCollector;
use Sifrious\Molly\Usage\UsageSnapshotStore;

/*
 * molly:usage and the Settings → Usage and subscriptions screen. Every source is faked:
 * Ollama and memory through Process::fake and Http::fake, Claude Code through log files in
 * a temporary folder, and credentials through an injected environment. No test reaches a
 * real provider, and no paid endpoint exists to reach.
 */

const USAGE_NOW = '2026-12-07T04:00:00Z';

function usageNow(): DateTimeImmutable
{
    return new DateTimeImmutable(USAGE_NOW);
}

/** @param  list<array<string, mixed>>|null  $installed */
function fakeUsageHost(?array $installed, string $pressure = '1', string $freePages = '3000000'): void
{
    Process::fake([
        'uname -s' => Process::result("Darwin\n"),
        'sysctl -n hw.memsize' => Process::result("103079215104\n"),
        'sysctl -n hw.pagesize' => Process::result("16384\n"),
        'vm_stat' => Process::result("Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: {$freePages}.\nPages active: 100.\nPages inactive: 0.\nPages speculative: 0.\nPages wired down: 100.\nPages purgeable: 0.\nPages occupied by compressor: 0.\n"),
        'sysctl -n kern.memorystatus_level' => Process::result("50\n"),
        'sysctl -n kern.memorystatus_vm_pressure_level' => Process::result($pressure."\n"),
    ]);
    Http::fake([
        '127.0.0.1:11434/api/tags' => $installed === null ? Http::response('', 500) : Http::response(['models' => $installed]),
        '127.0.0.1:11434/api/ps' => Http::response(['models' => [['name' => 'small:7b', 'size' => 6_000_000_000, 'size_vram' => 6_000_000_000, 'digest' => 'x']]]),
        '*' => Http::response('no other request is expected', 500),
    ]);
}

/** @param  array<string, mixed>  $overrides */
function claudeLine(string $time, string $id, int $output, array $overrides = []): string
{
    return json_encode(array_replace_recursive([
        'type' => 'assistant',
        'timestamp' => $time,
        'requestId' => 'req_'.$id,
        'message' => [
            'id' => 'msg_'.$id,
            'model' => 'claude-test',
            'content' => [['type' => 'text', 'text' => 'secret prompt text must not be copied']],
            'usage' => ['input_tokens' => 10, 'output_tokens' => $output, 'cache_read_input_tokens' => 100, 'cache_creation_input_tokens' => 1],
        ],
    ], $overrides))."\n";
}

function usageRecord(string $provider, string $cost, string $availability, string $freshness = 'live'): array
{
    return ['provider' => $provider, 'label' => ucfirst($provider), 'cost_class' => $cost, 'availability' => $availability, 'freshness' => $freshness, 'resets_at' => null];
}

beforeEach(function (): void {
    $this->mollyHome = sys_get_temp_dir().'/molly-usage-'.Str::uuid();
    $this->claude = $this->mollyHome.'/claude-config';
    File::ensureDirectoryExists($this->claude.'/projects/demo');
    putenv('MOLLY_HOME='.$this->mollyHome);
    $_ENV['MOLLY_HOME'] = $this->mollyHome;
    config(['ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434']]);
});

afterEach(function (): void {
    File::deleteDirectory($this->mollyHome);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

it('ranks local first, then subscriptions, and never metered by default', function (): void {
    $advice = (new RoutingAdvisor)->advise([
        usageRecord('openai-api', ProviderUsage::COST_METERED, ProviderUsage::AVAILABLE),
        usageRecord('claude-code', ProviderUsage::COST_SUBSCRIPTION, ProviderUsage::AVAILABLE),
        usageRecord('ollama', ProviderUsage::COST_LOCAL, ProviderUsage::AVAILABLE),
        usageRecord('cursor', ProviderUsage::COST_SUBSCRIPTION, ProviderUsage::NOT_CONFIGURED),
    ], allowMetered: false);

    expect($advice['recommendation']['order'])->toBe(['ollama', 'claude-code'])
        ->and($advice['recommendation']['next'])->toBe('ollama')
        ->and($advice['providers'][0]['routing'])->toMatchArray(['eligible' => false, 'rank' => null])
        ->and($advice['providers'][0]['routing']['reason'])->toContain('usage.allow_metered')
        ->and($advice['providers'][3]['routing']['reason'])->toBe('Not configured.');
});

it('puts a busy local model after subscriptions and metered last once allowed', function (): void {
    $advice = (new RoutingAdvisor)->advise([
        usageRecord('xai-api', ProviderUsage::COST_METERED, ProviderUsage::AVAILABLE),
        usageRecord('ollama', ProviderUsage::COST_LOCAL, ProviderUsage::BUSY),
        usageRecord('claude-code', ProviderUsage::COST_SUBSCRIPTION, ProviderUsage::AVAILABLE, 'stale'),
    ], allowMetered: true);

    expect($advice['recommendation']['order'])->toBe(['claude-code', 'ollama', 'xai-api'])
        ->and($advice['providers'][2]['routing']['reason'])->toContain('stale');
});

it('never routes to an exhausted, unreachable, or policy-disabled provider', function (string $availability): void {
    $advice = (new RoutingAdvisor)->advise([usageRecord('claude-code', ProviderUsage::COST_SUBSCRIPTION, $availability)], allowMetered: true);

    expect($advice['recommendation']['next'])->toBeNull()
        ->and($advice['recommendation']['reason'])->toContain('No provider is eligible');
})->with([ProviderUsage::EXHAUSTED, ProviderUsage::UNAVAILABLE, ProviderUsage::DISABLED_BY_POLICY]);

it('reads freshness from the observation time', function (int $age, string $expected): void {
    expect(ProviderUsage::freshness(usageNow()->modify("-{$age} seconds"), usageNow()))->toBe($expected);
})->with([[0, 'live'], [300, 'live'], [301, 'recent'], [3600, 'recent'], [3601, 'stale']]);

it('reports Ollama memory, models, and availability from the probe', function (): void {
    fakeUsageHost([['name' => 'small:7b', 'size' => 4_700_000_000, 'digest' => 'x']]);
    [$record] = app(OllamaUsageCollector::class)->collect(usageNow(), ['local_min_free_gb' => 8]);
    $array = $record->toArray(usageNow());

    expect($array)->toMatchArray([
        'provider' => 'ollama',
        'cost_class' => 'local',
        'availability' => 'available',
        'unit' => 'bytes_memory',
        'limit' => 103079215104,
        'remaining' => 3000000 * 16384,
        'freshness' => 'live',
    ])->and($array['details']['installed_models'])->toBe(['small:7b'])
        ->and($array['details']['loaded_models'][0]['name'])->toBe('small:7b');
});

it('marks Ollama busy under memory pressure or low free memory, and unavailable when it does not answer', function (?array $installed, string $pressure, string $freePages, string $expected): void {
    fakeUsageHost($installed, $pressure, $freePages);
    [$record] = app(OllamaUsageCollector::class)->collect(usageNow(), ['local_min_free_gb' => 8]);

    expect($record->availability)->toBe($expected);
})->with([
    'warning pressure' => [[['name' => 'small:7b']], '2', '3000000', 'busy'],
    'little free memory' => [[['name' => 'small:7b']], '1', '1000', 'busy'],
    'no models' => [[], '1', '3000000', 'unavailable'],
    'not answering' => [null, '1', '3000000', 'unavailable'],
]);

it('sums Claude Code usage per window, skips duplicates and old files, and estimates the block reset', function (): void {
    $log = $this->claude.'/projects/demo/session.jsonl';
    File::put($log, implode('', [
        claudeLine('2026-12-01T10:00:00Z', 'old', 7),
        claudeLine('2026-12-07T01:10:00Z', 'a', 100),
        claudeLine('2026-12-07T01:10:01Z', 'a', 100),
        claudeLine('2026-12-07T03:30:00Z', 'b', 50),
        claudeLine('2026-12-07T03:31:00Z', 'c', 999, ['message' => ['model' => '<synthetic>']]),
        "not json\n",
        json_encode(['type' => 'user', 'timestamp' => '2026-12-07T03:32:00Z', 'message' => ['content' => 'hello']])."\n",
    ]));
    $stale = $this->claude.'/projects/demo/ancient.jsonl';
    File::put($stale, claudeLine('2026-12-07T02:00:00Z', 'ancient', 5000));
    touch($stale, usageNow()->getTimestamp() - 8 * 86400);

    $env = fn (string $name): ?string => ['HOME' => '/nonexistent', 'CLAUDE_CONFIG_DIR' => $this->claude][$name] ?? null;
    [$record] = (new ClaudeCodeUsageCollector($env))->collect(usageNow(), []);
    $array = $record->toArray(usageNow());

    expect($array)->toMatchArray([
        'provider' => 'claude-code',
        'cost_class' => 'subscription',
        'availability' => 'available',
        'confidence' => 'estimated',
        'used' => 150,
        'remaining' => null,
        'resets_at' => '2026-12-07T06:00:00Z',
        'data_as_of' => '2026-12-07T03:30:00Z',
    ])->and($array['recent']['last_5h'])->toMatchArray(['requests' => 2, 'output_tokens' => 150, 'input_tokens' => 20])
        ->and($array['recent']['last_7d'])->toMatchArray(['requests' => 3, 'output_tokens' => 157])
        ->and($array['details']['models_last_7d'])->toBe(['claude-test' => 3])
        ->and(json_encode($array))->not->toContain('secret prompt text')
        ->and(json_encode($array))->not->toContain($this->claude);
});

it('reads Claude Code as exhausted until a reported limit resets', function (): void {
    $reset = usageNow()->getTimestamp() + 1800;
    File::put($this->claude.'/projects/demo/limit.jsonl', implode('', [
        claudeLine('2026-12-07T03:00:00Z', 'a', 10),
        json_encode(['type' => 'assistant', 'timestamp' => '2026-12-07T03:50:00Z', 'message' => ['content' => [['type' => 'text', 'text' => "Claude AI usage limit reached|{$reset}"]]]])."\n",
    ]));

    [$record] = (new ClaudeCodeUsageCollector)->collect(usageNow(), ['claude_code_dir' => $this->claude]);

    expect($record->availability)->toBe(ProviderUsage::EXHAUSTED)
        ->and(ProviderUsage::iso($record->resetsAt))->toBe(gmdate('Y-m-d\TH:i:s\Z', $reset));
});

it('reports Claude Code as not configured when no logs exist', function (): void {
    [$record] = (new ClaudeCodeUsageCollector(fn (string $name): ?string => $name === 'HOME' ? '/nonexistent' : null))->collect(usageNow(), []);

    expect($record->availability)->toBe(ProviderUsage::NOT_CONFIGURED)
        ->and($record->plan)->toBeNull();
});

it('shows metered providers by credential presence only and never echoes the key', function (): void {
    $env = fn (string $name): ?string => $name === 'OPENAI_API_KEY' ? 'sk-test-must-not-appear' : null;
    $records = collect((new CredentialedProviders($env))->collect(usageNow(), ['allow_metered' => false]))
        ->mapWithKeys(fn (ProviderUsage $record): array => [$record->provider => $record->toArray(usageNow())]);

    expect($records->keys()->all())->toBe(['cursor', 'anthropic-api', 'openai-api', 'xai-api'])
        ->and($records['openai-api']['availability'])->toBe('disabled_by_policy')
        ->and($records['openai-api']['details']['credential'])->toBe('set via OPENAI_API_KEY')
        ->and($records['anthropic-api']['availability'])->toBe('not_configured')
        ->and($records['cursor']['availability'])->toBe('not_configured')
        ->and(json_encode($records->all()))->not->toContain('sk-test-must-not-appear');

    $allowed = (new CredentialedProviders($env))->collect(usageNow(), ['allow_metered' => true]);
    expect($allowed[2]->availability)->toBe(ProviderUsage::AVAILABLE);
});

it('prints the usage page JSON, saves a snapshot, and reads it back with --cached without measuring', function (): void {
    fakeUsageHost([['name' => 'small:7b', 'size' => 4_700_000_000, 'digest' => 'x']]);
    (new SettingsStore($this->mollyHome))->write(MollySettings::fromArray(['usage' => ['claude_code_dir' => $this->claude]]));
    File::put($this->claude.'/projects/demo/s.jsonl', claudeLine(gmdate('Y-m-d\TH:i:s\Z', time() - 60), 'now', 42));

    expect(Artisan::call('molly:usage', ['--json' => true]))->toBe(0);
    $payload = json_decode(Artisan::output(), true);

    expect($payload)->toMatchArray(['status' => 'ok', 'schema' => 'molly.provider-usage/1', 'from_snapshot' => false])
        ->and(array_column($payload['providers'], 'provider'))->toBe(['ollama', 'claude-code', 'cursor', 'anthropic-api', 'openai-api', 'xai-api'])
        ->and($payload['recommendation'])->toMatchArray(['policy' => 'local_first', 'allow_metered' => false, 'next' => 'ollama', 'order' => ['ollama', 'claude-code']])
        ->and(collect($payload['providers'])->firstWhere('provider', 'claude-code')['used'])->toBe(42)
        ->and(is_file($this->mollyHome.'/usage/latest.json'))->toBeTrue()
        ->and(count(file($this->mollyHome.'/usage/history.jsonl')))->toBe(1);

    $snapshot = (string) file_get_contents($this->mollyHome.'/usage/latest.json');
    expect($snapshot)->not->toContain($this->claude)->not->toContain('snapshot_path');

    $requests = count(Http::recorded());
    expect(Artisan::call('molly:usage', ['--json' => true, '--cached' => true]))->toBe(0);
    $cached = json_decode(Artisan::output(), true);

    expect($cached['from_snapshot'])->toBeTrue()
        ->and($cached['observed_at'])->toBe($payload['observed_at'])
        ->and($cached['recommendation']['next'])->toBe('ollama')
        ->and(count(Http::recorded()))->toBe($requests)
        ->and(count(file($this->mollyHome.'/usage/history.jsonl')))->toBe(1);
});

it('keeps showing other providers when one collector fails', function (): void {
    $failing = new class implements UsageCollector
    {
        public function collect(DateTimeImmutable $now, array $settings): array
        {
            throw new RuntimeException('boom');
        }
    };
    $action = new GetProviderUsage(
        new SettingsStore($this->mollyHome),
        new UsageSnapshotStore(new SettingsStore($this->mollyHome)),
        new RoutingAdvisor,
        app(HardwareProbe::class),
        [$failing, new CredentialedProviders(fn (): ?string => null)],
    );

    $payload = $action->handle(now: usageNow());

    expect($payload['providers'][0]['availability'])->toBe('unavailable')
        ->and($payload['providers'][0]['notes'][0])->toContain('boom')
        ->and(count($payload['providers']))->toBe(5);
});
