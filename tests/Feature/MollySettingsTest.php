<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\GetMollySettings;
use Sifrious\Molly\Actions\ResolveEffectiveRunConfig;
use Sifrious\Molly\Actions\UpdateMollySettings;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\SettingsStore;

beforeEach(function (): void {
    $this->mollyHome = sys_get_temp_dir().'/molly-settings-'.Str::uuid();
    File::ensureDirectoryExists($this->mollyHome);
    putenv('MOLLY_HOME='.$this->mollyHome);
    $_ENV['MOLLY_HOME'] = $this->mollyHome;
});

afterEach(function (): void {
    File::deleteDirectory($this->mollyHome);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

function getMollySettings(string $home): GetMollySettings
{
    $store = new SettingsStore($home);

    return new GetMollySettings($store, new ResolveEffectiveRunConfig($store));
}

it('exposes the documented defaults', function (): void {
    $payload = getMollySettings($this->mollyHome)->handle();

    expect($payload['settings'])->toBe(MollySettings::DEFAULTS)
        ->and($payload['defaults'])->toBe(MollySettings::DEFAULTS);
});

it('drops a key an older Molly saved and keeps the rest of the file', function (): void {
    File::put($this->mollyHome.'/settings.json', json_encode(['schema_version' => 1, 'settings' => ['loop' => ['max_iterations' => 7, 'retry_limit' => 9], 'verification' => ['pest' => 'advisory']]]));

    $payload = getMollySettings($this->mollyHome)->handle();

    expect($payload['settings'])->toBe(array_replace_recursive(MollySettings::DEFAULTS, ['loop' => ['max_iterations' => 7]]));
});

it('keeps the other top-level keys of the file when it saves a setting', function (): void {
    File::put($this->mollyHome.'/settings.json', json_encode([
        'verifier' => ['path_dirs' => ['/opt/tools/bin']],
        'schema_version' => 1,
        'settings' => ['loop' => ['max_iterations' => 4]],
    ]));

    (new UpdateMollySettings(new SettingsStore($this->mollyHome)))->handle(['loop' => ['timeout_seconds' => 30]]);

    $saved = File::json($this->mollyHome.'/settings.json');
    expect(array_keys($saved))->toBe(['schema_version', 'updated_at', 'settings', 'verifier'])
        ->and($saved['verifier'])->toBe(['path_dirs' => ['/opt/tools/bin']])
        ->and($saved['settings']['loop'])->toBe(['max_iterations' => 4, 'timeout_seconds' => 30, 'test_timeout_seconds' => 120]);
});

it('persists global settings under MOLLY_HOME without touching run snapshots', function (): void {
    $store = new SettingsStore($this->mollyHome);
    $updated = (new UpdateMollySettings($store))->handle([
        'loop' => ['max_iterations' => 7],
        'runtime' => ['model' => 'llama-test'],
    ]);

    expect($updated['settings']['loop']['max_iterations'])->toBe(7)
        ->and(is_file($this->mollyHome.'/settings.json'))->toBeTrue();

    $reread = getMollySettings($this->mollyHome)->handle();
    expect($reread['settings']['loop']['max_iterations'])->toBe(7)
        ->and($reread['settings']['runtime']['model'])->toBe('llama-test')
        ->and($reread['settings']['loop']['timeout_seconds'])->toBe(180);
});

it('freezes effective config on a run and ignores later global changes', function (): void {
    $store = new SettingsStore($this->mollyHome);
    (new UpdateMollySettings($store))->handle(['loop' => ['max_iterations' => 4]]);

    config(['molly.max_attempts' => null]);
    $resolve = new ResolveEffectiveRunConfig($store);
    $snapshot = $resolve->document($resolve->handle());
    expect($snapshot['config']['loop']['max_iterations'])->toBe(4);

    $run = Run::create([
        'prompt' => 'demo',
        'workspace' => base_path(),
        'status' => 'completed',
        'report' => [],
        'effective_config' => $snapshot,
    ]);

    (new UpdateMollySettings($store))->handle(['loop' => ['max_iterations' => 9]]);

    $fresh = Run::find($run->id);
    expect($fresh->effective_config['config']['loop']['max_iterations'])->toBe(4)
        ->and(getMollySettings($this->mollyHome)->handle()['settings']['loop']['max_iterations'])->toBe(9);
});

it('keeps a task override out of the saved settings', function (): void {
    $store = new SettingsStore($this->mollyHome);

    expect((new ResolveEffectiveRunConfig($store))->handle(['loop' => ['max_iterations' => 2]])->maxAttempts)->toBe(2)
        ->and(getMollySettings($this->mollyHome)->handle()['settings'])->toBe(MollySettings::DEFAULTS);
});

it('shows the settings a run would use beside the saved ones', function (): void {
    config(['molly.agent' => 'amp', 'molly.model' => null, 'molly.timeout' => 60, 'molly.test_timeout' => null, 'molly.max_attempts' => null]);
    (new UpdateMollySettings(new SettingsStore($this->mollyHome)))->handle(['runtime' => ['model' => 'machine-model'], 'loop' => ['timeout_seconds' => 90, 'max_iterations' => 5]]);

    $exit = Artisan::call('molly:settings', ['--json' => true]);
    $payload = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);

    expect($exit)->toBe(0)
        ->and($payload['settings']['runtime'])->toBe(['agent' => 'ollama', 'model' => 'machine-model'])
        ->and($payload['settings']['loop']['timeout_seconds'])->toBe(90)
        ->and($payload['effective'])->toBe([
            'runtime' => ['agent' => 'amp', 'model' => null],
            'loop' => ['max_iterations' => 5, 'timeout_seconds' => 60, 'test_timeout_seconds' => 120],
        ]);
});

it('refuses to save the settings a run would use', function (): void {
    $store = new SettingsStore($this->mollyHome);

    expect(fn () => (new UpdateMollySettings($store))->handle(['effective' => ['loop' => ['max_iterations' => 9]]]))
        ->toThrow(RuntimeException::class, 'SETTINGS_UNKNOWN_KEY')
        ->and((new UpdateMollySettings($store))->handle(['loop' => ['max_iterations' => 9]]))->not->toHaveKey('effective')
        ->and(File::get($this->mollyHome.'/settings.json'))->not->toContain('effective');
});

it('refuses a mistyped key inside an area and leaves the saved file alone', function (): void {
    (new UpdateMollySettings(new SettingsStore($this->mollyHome)))->handle(['loop' => ['max_iterations' => 5]]);
    $saved = File::get($this->mollyHome.'/settings.json');

    $exit = Artisan::call('molly:settings-set', ['--patch' => '{"loop":{"timeout_seconds":60,"max_iteratons":9}}', '--json' => true]);

    expect($exit)->toBe(1)
        ->and(json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['error'])->toBe('SETTINGS_UNKNOWN_KEY: Unsupported settings key "loop.max_iteratons".')
        ->and(File::get($this->mollyHome.'/settings.json'))->toBe($saved);
});

it('leaves the run settings to the machine until the application sets them', function (string $key): void {
    $config = require __DIR__.'/../../config/molly.php';

    expect($config)->toHaveKey($key)
        ->and($config[$key])->toBeNull();
})->with(['agent', 'model', 'timeout', 'test_timeout', 'max_attempts']);
