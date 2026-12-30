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
use Sifrious\Molly\Usage\UsagePathScrubber;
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

function unlockUsageTree(string $path): void
{
    if (! is_dir($path)) {
        return;
    }
    @chmod($path, 0700);
    $handle = @opendir($path);
    if ($handle === false) {
        return;
    }
    while (($name = readdir($handle)) !== false) {
        if ($name === '.' || $name === '..') {
            continue;
        }
        $child = $path.'/'.$name;
        if (is_dir($child) && ! is_link($child)) {
            unlockUsageTree($child);
        } else {
            @chmod($child, 0600);
        }
    }
    closedir($handle);
}

/** @return array{exit: int|null, stdout: string, stderr: string} */
function runUsageAt128M(string $mollyHome): array
{
    $root = dirname(__DIR__, 3);
    $env = getenv();
    $env = is_array($env) ? $env : [];
    $env['MOLLY_HOME'] = $mollyHome;
    $env['HOME'] = $mollyHome.'/isolated-home';
    // In-process tests rewrite Testbench's shared bootstrap cache without Molly's
    // provider. A private cache keeps molly:* commands visible, as testbenchProcess() does.
    $env['APP_PACKAGES_CACHE'] = $mollyHome.'/packages.php';
    $env['APP_SERVICES_CACHE'] = $mollyHome.'/services.php';
    unset($env['ANTHROPIC_API_KEY'], $env['OPENAI_API_KEY'], $env['XAI_API_KEY'], $env['CLAUDE_CONFIG_DIR']);
    $process = new Symfony\Component\Process\Process(
        [PHP_BINARY, '-d', 'memory_limit=128M', '-d', 'display_errors=stderr', $root.'/vendor/bin/testbench', 'molly:usage', '--json'],
        $root,
        $env,
    );
    $process->setTimeout(180);
    $process->run();

    return ['exit' => $process->getExitCode(), 'stdout' => $process->getOutput(), 'stderr' => $process->getErrorOutput()];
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
    unlockUsageTree($this->mollyHome);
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

    expect($payload)->toMatchArray(['status' => 'ok', 'schema' => 'molly.provider-usage/1', 'from_snapshot' => false, 'snapshot_path' => 'usage/latest.json'])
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

it('refuses cached usage without collecting or writing when the snapshot is :dataset', function (?string $original): void {
    $settings = new SettingsStore($this->mollyHome);
    $snapshots = new UsageSnapshotStore($settings);
    $collector = new class implements UsageCollector
    {
        public int $calls = 0;

        public function collect(DateTimeImmutable $now, array $settings): array
        {
            $this->calls++;

            return [];
        }

        public function failure(DateTimeImmutable $now, array $settings): array
        {
            $this->calls++;

            return [];
        }
    };
    if ($original !== null) {
        File::ensureDirectoryExists($snapshots->directory());
        File::put($snapshots->latestPath(), $original);
        File::put($snapshots->historyPath(), "{\"fixture\":true}\n");
    }

    app()->instance(GetProviderUsage::class, new GetProviderUsage($settings, $snapshots, new RoutingAdvisor, app(HardwareProbe::class), [$collector]));
    $exit = Artisan::call('molly:usage', ['--cached' => true, '--json' => true]);
    $payload = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);

    expect([
        'exit' => $exit,
        'status' => $payload['status'] ?? null,
        'error_code' => explode(':', $payload['error'] ?? '')[0],
        'providers_present' => array_key_exists('providers', $payload),
        'collector_calls' => $collector->calls,
        'latest' => is_file($snapshots->latestPath()) ? File::get($snapshots->latestPath()) : null,
        'history' => is_file($snapshots->historyPath()) ? File::get($snapshots->historyPath()) : null,
    ])->toBe([
        'exit' => 1,
        'status' => 'error',
        'error_code' => 'USAGE_SNAPSHOT_UNAVAILABLE',
        'providers_present' => false,
        'collector_calls' => 0,
        'latest' => $original,
        'history' => $original === null ? null : "{\"fixture\":true}\n",
    ]);
})->with(['missing' => [null], 'corrupt' => ["invalid snapshot bytes\n"]]);

it('keeps showing other providers when one collector fails', function (): void {
    $failing = new class implements UsageCollector
    {
        public function collect(DateTimeImmutable $now, array $settings): array
        {
            throw new RuntimeException('boom at /Users/example/.claude/projects/locked');
        }

        public function failure(DateTimeImmutable $now, array $settings): array
        {
            return [new ProviderUsage(
                provider: 'demo-agent',
                label: 'Demo',
                costClass: ProviderUsage::COST_SUBSCRIPTION,
                availability: ProviderUsage::UNAVAILABLE,
                source: 'Demo',
                observedAt: $now,
                confidence: 'unknown',
                notes: ['The collector failed. The error was omitted because it may contain a local path.'],
            )];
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

    expect($payload['providers'][0]['provider'])->toBe('demo-agent')
        ->and($payload['providers'][0]['cost_class'])->toBe('subscription')
        ->and($payload['providers'][0]['availability'])->toBe('unavailable')
        ->and(json_encode($payload))->not->toContain('boom')
        ->and(json_encode($payload))->not->toContain('/Users/example')
        ->and(count($payload['providers']))->toBe(5);
});

it('skips an unreadable Claude Code folder, keeps the claude-code record, and never writes a local path', function (): void {
    fakeUsageHost([['name' => 'small:7b', 'size' => 4_700_000_000, 'digest' => 'x']]);
    (new SettingsStore($this->mollyHome))->write(MollySettings::fromArray(['usage' => ['claude_code_dir' => $this->claude]]));
    File::put($this->claude.'/projects/demo/s.jsonl', claudeLine(gmdate('Y-m-d\TH:i:s\Z', time() - 60), 'ok', 7));
    $locked = $this->claude.'/projects/locked';
    File::ensureDirectoryExists($locked);
    chmod($locked, 0000);

    expect(Artisan::call('molly:usage', ['--json' => true]))->toBe(0);
    $output = Artisan::output();
    $payload = json_decode($output, true);
    $latest = (string) file_get_contents($this->mollyHome.'/usage/latest.json');
    $history = (string) file_get_contents($this->mollyHome.'/usage/history.jsonl');
    $claude = collect($payload['providers'])->firstWhere('provider', 'claude-code');
    $blob = $output.$latest.$history;

    expect($payload['snapshot_path'])->toBe('usage/latest.json')
        ->and($claude['provider'])->toBe('claude-code')
        ->and($claude['cost_class'])->toBe('subscription')
        ->and($claude['availability'])->toBe('available')
        ->and($claude['used'])->toBe(7)
        ->and($claude['details']['skipped_unreadable'])->toBe(1)
        ->and($blob)->not->toContain($this->mollyHome)
        ->and($blob)->not->toContain($this->claude)
        ->and($blob)->not->toContain('/Users/')
        ->and($blob)->not->toContain('claude-code-usage-collector')
        ->and(array_column($payload['providers'], 'provider'))->toBe(['ollama', 'claude-code', 'cursor', 'anthropic-api', 'openai-api', 'xai-api']);
});

it('returns JSON at memory_limit=128M when a log line is 60 MB and contains usage', function (): void {
    (new SettingsStore($this->mollyHome))->write(MollySettings::fromArray(['usage' => ['claude_code_dir' => $this->claude]]));
    $handle = fopen($this->claude.'/projects/demo/huge.jsonl', 'wb');
    fwrite($handle, '{"type":"assistant","timestamp":"'.gmdate('Y-m-d\TH:i:s\Z', time() - 120).'","message":{"id":"huge","model":"claude-test","content":[{"type":"text","text":"');
    $left = 60_000_000;
    $chunk = str_repeat('a', 1_000_000);
    while ($left > 0) {
        $n = min($left, 1_000_000);
        fwrite($handle, $n === 1_000_000 ? $chunk : str_repeat('a', $n));
        $left -= $n;
    }
    fwrite($handle, '"}],"usage":{"input_tokens":1,"output_tokens":1}}}'."\n");
    fwrite($handle, claudeLine(gmdate('Y-m-d\TH:i:s\Z', time() - 60), 'ok', 11));
    fclose($handle);

    $result = runUsageAt128M($this->mollyHome);
    expect($result['exit'])->toBe(0, $result['stderr'].substr($result['stdout'], 0, 800));
    $payload = json_decode($result['stdout'], true);
    $claude = collect($payload['providers'] ?? [])->firstWhere('provider', 'claude-code');

    expect($payload['status'] ?? null)->toBe('ok')
        ->and($claude['cost_class'])->toBe('subscription')
        ->and($claude['details']['skipped_overlong_lines'])->toBe(1)
        ->and($claude['used'])->toBe(11)
        ->and($result['stdout'])->not->toContain($this->mollyHome);
});

it('returns JSON at memory_limit=128M for 400k distinct Claude Code entries over 7 days', function (): void {
    set_time_limit(180);
    (new SettingsStore($this->mollyHome))->write(MollySettings::fromArray(['usage' => ['claude_code_dir' => $this->claude]]));
    $handle = fopen($this->claude.'/projects/demo/many.jsonl', 'wb');
    $stamp = gmdate('Y-m-d\TH:i:s\Z', time() - 60);
    $buf = '';
    for ($i = 0; $i < 400_000; $i++) {
        $buf .= '{"type":"assistant","timestamp":"'.$stamp.'","requestId":"r'.$i.'","message":{"id":"m'.$i.'","model":"claude-test","usage":{"input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}'."\n";
        if (strlen($buf) > 1_000_000) {
            fwrite($handle, $buf);
            $buf = '';
        }
    }
    fwrite($handle, $buf);
    fclose($handle);

    $result = runUsageAt128M($this->mollyHome);
    expect($result['exit'])->toBe(0, $result['stderr'].substr($result['stdout'], 0, 800));
    $payload = json_decode($result['stdout'], true);
    $claude = collect($payload['providers'] ?? [])->firstWhere('provider', 'claude-code');

    expect($payload['status'] ?? null)->toBe('ok')
        ->and($claude['provider'])->toBe('claude-code')
        ->and($claude['cost_class'])->toBe('subscription')
        ->and($claude['recent']['last_7d']['requests'])->toBe(400_000)
        ->and($claude['recent']['last_7d']['output_tokens'])->toBe(400_000)
        ->and($claude['used'])->toBe(400_000)
        ->and($result['stdout'])->not->toContain($this->mollyHome);
});

it('scrubs macOS, Linux and temp paths, and keeps the packaged scrubber free of a user-home path literal', function (): void {
    $separator = chr(47);
    $literal = $separator.'Users'.$separator;
    $source = file_get_contents(dirname(__DIR__, 3).'/src/Usage/UsagePathScrubber.php');

    expect($source)->not->toContain($literal);

    $scrubber = new UsagePathScrubber([]);
    $mac = $separator.'Users'.$separator.'ada/.claude/projects/locked';
    $linux = $separator.'home'.$separator.'ada/.claude/projects/locked';
    $tmp = $separator.'tmp'.$separator.'molly-usage/latest.json';
    $folders = $separator.'var'.$separator.'folders'.$separator.'xx/T/molly-usage/latest.json';

    expect($scrubber->text('USAGE_UNWRITABLE: Molly could not write '.$mac.' (denied)'))
        ->toBe('USAGE_UNWRITABLE: Molly could not write <path> (denied)')
        ->and($scrubber->text('SETTINGS_INVALID: '.$linux.' is not valid JSON.'))
        ->toBe('SETTINGS_INVALID: <path> is not valid JSON.')
        ->and($scrubber->text($tmp))->toBe('<path>')
        ->and($scrubber->text($folders))->toBe('<path>')
        ->and($scrubber->text('USAGE_UNWRITABLE: Molly could not write '.$mac.' (denied)'))->not->toContain($literal);
});

it('scrubs Windows, home-shorthand, volume, root, opt and UNC paths without touching URLs or API routes', function (): void {
    $slash = chr(47);
    $back = chr(92);
    $scrubber = new UsagePathScrubber([]);

    $windows = 'C:'.$back.'Users'.$back.'ada'.$back.'.claude'.$back.'projects'.$back.'locked';
    $mixed = 'C:'.$slash.'Users'.$slash.'ada'.$slash.'.claude'.$slash.'projects'.$slash.'locked';
    $tilde = '~'.$slash.'.claude'.$slash.'projects'.$slash.'locked';
    $volumes = $slash.'Volumes'.$slash.'Data'.$slash.'.molly'.$slash.'usage'.$slash.'latest.json';
    $root = $slash.'root'.$slash.'.molly'.$slash.'settings.json';
    $opt = $slash.'opt'.$slash.'homebrew'.$slash.'bin'.$slash.'ollama';
    $unc = $back.$back.'fileserver'.$back.'share'.$back.'molly'.$back.'usage'.$back.'latest.json';
    $uncForward = $slash.$slash.'fileserver'.$slash.'share'.$slash.'molly'.$slash.'usage'.$slash.'latest.json';

    expect($scrubber->text('USAGE_UNWRITABLE: Molly could not write '.$windows.' (denied)'))
        ->toBe('USAGE_UNWRITABLE: Molly could not write <path> (denied)')
        ->and($scrubber->text('SETTINGS_INVALID: '.$mixed.' is not valid JSON.'))
        ->toBe('SETTINGS_INVALID: <path> is not valid JSON.')
        ->and($scrubber->text($mixed))->not->toStartWith('C:')
        ->and($scrubber->text($tilde))->toBe($tilde)
        ->and($scrubber->errorText($tilde))->toBe('<path>')
        ->and($scrubber->text('wrote '.$volumes))->toBe('wrote <path>')
        ->and($scrubber->text($root))->toBe('<path>')
        ->and($scrubber->text($opt))->toBe('<path>')
        ->and($scrubber->text('USAGE_UNWRITABLE: '.$unc))->toBe('USAGE_UNWRITABLE: <path>')
        ->and($scrubber->text($uncForward))->toBe('<path>')
        ->and($scrubber->text('Ollama /api/tags and /api/ps on loopback'))
        ->toBe('Ollama /api/tags and /api/ps on loopback')
        ->and($scrubber->text('http://127.0.0.1:11434/api/tags'))
        ->toBe('http://127.0.0.1:11434/api/tags')
        ->and($scrubber->text('optional setting stays'))
        ->toBe('optional setting stays');
});

it('leaves fixed Claude Code help text that mentions ~/.claude intact, and only scrubs that shorthand in error text', function (): void {
    $scrubber = new UsagePathScrubber([]);
    $source = 'Local Claude Code logs (~/.claude/projects/*/*.jsonl)';
    $note = 'No Claude Code logs were found. Molly reads ~/.claude/projects, $CLAUDE_CONFIG_DIR/projects, or the folder in usage.claude_code_dir.';

    expect($scrubber->text($source))->toBe($source)
        ->and($scrubber->walk(['source' => $source, 'notes' => [$note]]))
        ->toBe(['source' => $source, 'notes' => [$note]])
        ->and($scrubber->text($source))->not->toContain('Local Claude Code logs (<path>')
        ->and($scrubber->text($note))->not->toContain('Molly reads <path>')
        ->and($scrubber->errorText('USAGE_UNWRITABLE: Molly could not write ~/.claude/projects/locked (denied)'))
        ->toBe('USAGE_UNWRITABLE: Molly could not write <path> (denied)');
});

it('rewrites file:///Users paths as file://<path> and scrubs other drive letters such as D:/data', function (): void {
    $slash = chr(47);
    $back = chr(92);
    $scrubber = new UsagePathScrubber([]);
    $fileUsers = 'file:'.$slash.$slash.$slash.'Users'.$slash.'ada'.$slash.'.claude'.$slash.'projects'.$slash.'locked';
    $fileBare = 'file:'.$slash.$slash.$slash.'Users';
    $drive = 'D:'.$slash.'data'.$slash.'x.jsonl';
    $driveBack = 'D:'.$back.'data'.$back.'x.jsonl';

    expect($scrubber->text($fileUsers))->toBe('file://<path>')
        ->and($scrubber->text($fileBare))->toBe('file://<path>')
        ->and($scrubber->text($fileUsers))->not->toBe('file:/<path>')
        ->and($scrubber->text('log at '.$drive))->toBe('log at <path>')
        ->and($scrubber->text($driveBack))->toBe('<path>')
        ->and($scrubber->text('http://127.0.0.1:11434/api/tags'))
        ->toBe('http://127.0.0.1:11434/api/tags');
});

it('scrubs a file:// URL under the HOME prefix to file://<path> with no leftover suffix', function (): void {
    $slash = chr(47);
    $home = $slash.'Users'.$slash.'ada-secret';
    $scrubber = new UsagePathScrubber([$home]);
    $url = 'file:'.$slash.$slash.$slash.'Users'.$slash.'ada-secret'.$slash.'.claude'.$slash.'projects'.$slash.'locked';

    expect($scrubber->text($url))->toBe('file://<path>')
        ->and($scrubber->text($url))->not->toContain('.claude')
        ->and($scrubber->text($url))->not->toBe('file://<path>/.claude/projects/locked');
});

it('does not rewrite /Users/ inside http:// or https:// URL paths', function (): void {
    $slash = chr(47);
    $path = $slash.'Users'.$slash.'ada'.$slash.'docs';
    $https = 'https://example.com'.$path;
    $http = 'http://example.com'.$path;
    $scrubber = new UsagePathScrubber([]);
    $withHome = new UsagePathScrubber([$slash.'Users'.$slash.'ada']);

    expect($scrubber->text($https))->toBe($https)
        ->and($scrubber->text($http))->toBe($http)
        ->and($withHome->text($https))->toBe($https)
        ->and($withHome->text($http))->toBe($http)
        ->and($scrubber->text($path))->toBe('<path>')
        ->and($withHome->text($path))->toBe('<path>'.$slash.'docs');
});

it('stops a held http(s) URL at each terminator so a following path is still scrubbed', function (string $stop): void {
    $slash = chr(47);
    $home = $slash.'Users'.$slash.'ada-secret';
    $scrubber = new UsagePathScrubber([$home]);
    $input = 'https://example.com/foo'.$stop.$home.$slash.'.claude'.$slash.'x';

    expect($scrubber->text($input))->toBe('https://example.com/foo'.$stop.'<path>/.claude/x')
        ->and($scrubber->text($input))->not->toContain('ada-secret');
})->with(['(', ')', '[', ']', '{', '}', ',', ';', "'", '"']);

it('scrubs a path that follows a parenthesized URL with no space, matching main', function (): void {
    $slash = chr(47);
    $home = $slash.'Users'.$slash.'ada-secret';
    $scrubber = UsagePathScrubber::fromEnvironment($home, $home.$slash.'.molly');
    $input = 'see (https://example.com/foo)'.$home.$slash.'.claude'.$slash.'x';

    expect($scrubber->text($input))->toBe('see (https://example.com/foo)<path>/.claude/x')
        ->and($scrubber->text($input))->not->toContain('ada-secret');
});

it('does not hold an http URL with an empty host, so the path is scrubbed', function (): void {
    $slash = chr(47);
    $home = $slash.'Users'.$slash.'ada-secret';
    $empty = 'http:'.$slash.$slash.$slash.'Users'.$slash.'ada-secret'.$slash.'x';
    $withHome = new UsagePathScrubber([$home]);
    $fallback = new UsagePathScrubber([]);

    expect($withHome->text($empty))->toBe('http://<path>/x')
        ->and($withHome->text($empty))->not->toContain('ada-secret')
        ->and($fallback->text($empty))->toBe('http:/<path>')
        ->and($fallback->text($empty))->not->toContain('ada-secret');
});

it('prints the Claude Code help text on the usage page when no logs are found', function (): void {
    fakeUsageHost([['name' => 'small:7b', 'size' => 4_700_000_000, 'digest' => 'x']]);
    (new SettingsStore($this->mollyHome))->write(MollySettings::fromArray(['usage' => ['claude_code_dir' => $this->mollyHome.'/no-such-claude']]));

    expect(Artisan::call('molly:usage', ['--json' => true]))->toBe(0);
    $payload = json_decode(Artisan::output(), true);
    $claude = collect($payload['providers'] ?? [])->firstWhere('provider', 'claude-code');
    $source = 'Local Claude Code logs (~/.claude/projects/*/*.jsonl)';
    $note = 'No Claude Code logs were found. Molly reads ~/.claude/projects, $CLAUDE_CONFIG_DIR/projects, or the folder in usage.claude_code_dir.';

    expect($claude['source'] ?? null)->toBe($source)
        ->and($claude['notes'] ?? [])->toContain($note)
        ->and(Artisan::output())->not->toContain('Local Claude Code logs (<path>')
        ->and(Artisan::output())->not->toContain('Molly reads <path>');
});

it('scrubs absolute paths from SETTINGS_INVALID in molly:usage --json', function (): void {
    File::put($this->mollyHome.'/settings.json', '{not json');

    expect(Artisan::call('molly:usage', ['--json' => true]))->not->toBe(0);
    $output = Artisan::output();
    $payload = json_decode($output, true);

    expect($payload['status'] ?? null)->toBe('error')
        ->and($payload['error'] ?? '')->toStartWith('SETTINGS_INVALID:')
        ->and($output)->not->toContain($this->mollyHome)
        ->and($output)->not->toContain(chr(47).'Users'.chr(47))
        ->and($output)->toContain('<path>');
});

it('scrubs absolute paths from USAGE_UNWRITABLE in molly:usage --json', function (): void {
    fakeUsageHost([['name' => 'small:7b', 'size' => 4_700_000_000, 'digest' => 'x']]);
    (new SettingsStore($this->mollyHome))->write(MollySettings::fromArray(['usage' => ['claude_code_dir' => $this->claude]]));
    File::ensureDirectoryExists($this->mollyHome.'/usage');
    chmod($this->mollyHome.'/usage', 0555);

    expect(Artisan::call('molly:usage', ['--json' => true]))->not->toBe(0);
    $output = Artisan::output();
    $payload = json_decode($output, true);

    expect($payload['status'] ?? null)->toBe('error')
        ->and($payload['error'] ?? '')->toStartWith('USAGE_UNWRITABLE:')
        ->and($output)->not->toContain($this->mollyHome)
        ->and($output)->not->toContain(chr(47).'Users'.chr(47))
        ->and($output)->toContain('<path>');
});

it('returns JSON at memory_limit=128M for 600k distinct Claude Code entries over 7 days', function (): void {
    set_time_limit(180);
    (new SettingsStore($this->mollyHome))->write(MollySettings::fromArray(['usage' => ['claude_code_dir' => $this->claude]]));
    $handle = fopen($this->claude.'/projects/demo/many.jsonl', 'wb');
    $stamp = gmdate('Y-m-d\TH:i:s\Z', time() - 60);
    $buf = '';
    for ($i = 0; $i < 600_000; $i++) {
        $buf .= '{"type":"assistant","timestamp":"'.$stamp.'","requestId":"r'.$i.'","message":{"id":"m'.$i.'","model":"claude-test","usage":{"input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}'."\n";
        if (strlen($buf) > 1_000_000) {
            fwrite($handle, $buf);
            $buf = '';
        }
    }
    fwrite($handle, $buf);
    fclose($handle);

    $result = runUsageAt128M($this->mollyHome);
    expect($result['exit'])->toBe(0, $result['stderr'].substr($result['stdout'], 0, 800));
    $payload = json_decode($result['stdout'], true);
    $claude = collect($payload['providers'] ?? [])->firstWhere('provider', 'claude-code');

    expect($payload['status'] ?? null)->toBe('ok')
        ->and($claude['provider'])->toBe('claude-code')
        ->and($claude['cost_class'])->toBe('subscription')
        ->and($claude['recent']['last_7d']['requests'])->toBe(600_000)
        ->and($claude['recent']['last_7d']['output_tokens'])->toBe(600_000)
        ->and($claude['used'])->toBe(600_000)
        ->and($result['stdout'])->not->toContain($this->mollyHome);
});
