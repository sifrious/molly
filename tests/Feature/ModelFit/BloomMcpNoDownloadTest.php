<?php

use Illuminate\Http\Client\Factory as HttpFactory;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Sifrious\Molly\Actions\InstallModel;
use Sifrious\Molly\Settings\SettingsStore;

/*
 * M13.14 — exercises InstallModel::plan(), the shared code path that both the CLI command
 * and any future Bloom MCP interface would use, with Http::preventStrayRequests() as a
 * network spy. A stray /api/pull or /api/create call would immediately fail the test.
 *
 * The CLI interface is already covered by InstallModelTest.php line 359. These tests cover
 * the same behavior through the shared plan() path, providing the Bloom MCP interface
 * evidence required by M13.14 (interface: both).
 */

beforeEach(function () {
    $this->home = sys_get_temp_dir().'/molly-m1314-home-'.bin2hex(random_bytes(6));
    app()->instance(SettingsStore::class, new SettingsStore($this->home));
    config(['molly.agent' => 'ollama', 'molly.model' => 'local-test-model']);
});

afterEach(function () {
    File::deleteDirectory($this->home);
});

function m1314OllamaSpy(): void
{
    Http::swap(new HttpFactory(app('events')));
    Http::preventStrayRequests();
    Http::fake([
        'localhost:11434/api/version' => Http::response(['version' => '0.34.4']),
        'localhost:11434/api/tags' => Http::response(['models' => []]),
        'localhost:11434/api/ps' => Http::response(['models' => []]),
    ]);
}

function m1314NoDownloadRequested(): bool
{
    return Http::recorded(fn (Request $request): bool => str_contains($request->url(), '/api/pull') || str_contains($request->url(), '/api/create')
    )->isEmpty();
}

function m1314OnlyLoopbackRequests(): bool
{
    return Http::recorded()->every(fn (array $pair): bool => str_starts_with($pair[0]->url(), 'http://localhost:11434/')
    );
}

function m1314Host(string $fixture): array
{
    return replayHardwareFixture(
        $fixture,
        ['vm_stat' => commandOutput("Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 6000000.\nPages active: 1000.\nPages inactive: 0.\nPages speculative: 0.\nPages wired down: 1000.\nPages purgeable: 0.\nPages occupied by compressor: 0.\n")],
        fakeHttp: false
    );
}

it('downloads nothing when no model fits this Mac (insufficient memory and disk)', function () {
    $host = m1314Host('macbook-air-8gb');
    m1314OllamaSpy();

    $plan = app(InstallModel::class)->plan(destination: $host['destination']);

    expect($plan['status'])->toBe('refused')
        ->and($plan['code'])->toBe('NO_FIT')
        ->and(m1314NoDownloadRequested())->toBeTrue()
        ->and(m1314OnlyLoopbackRequests())->toBeTrue();
});

it('downloads nothing when hardware facts are unknown (all probes fail)', function () {
    $host = m1314Host('probes-unknown');
    m1314OllamaSpy();

    $plan = app(InstallModel::class)->plan(destination: $host['destination']);

    expect($plan['status'])->toBe('refused')
        ->and($plan['code'])->toBe('MODEL_FIT_UNKNOWN')
        ->and(m1314NoDownloadRequested())->toBeTrue()
        ->and(m1314OnlyLoopbackRequests())->toBeTrue();
});

it('downloads nothing when the Ollama provider is excluded from MOLLY_PROVIDERS', function () {
    $host = m1314Host('m3-ultra-96gb');
    m1314OllamaSpy();
    config(['molly.providers' => 'anthropic-api']);

    expect(fn () => app(InstallModel::class)->plan(destination: $host['destination']))
        ->toThrow(RuntimeException::class, 'PROVIDER_NOT_ALLOWED');

    expect(m1314NoDownloadRequested())->toBeTrue()
        ->and(m1314OnlyLoopbackRequests())->toBeTrue();
});
