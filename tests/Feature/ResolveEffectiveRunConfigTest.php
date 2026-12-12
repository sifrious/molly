<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\ResolveEffectiveRunConfig;
use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Settings\SettingsStore;

beforeEach(function (): void {
    $this->home = sys_get_temp_dir().'/molly-resolve-'.Str::uuid();
    $this->store = new SettingsStore($this->home);
    $this->resolve = new ResolveEffectiveRunConfig($this->store);
    config(['molly.agent' => null, 'molly.model' => null, 'molly.max_attempts' => null, 'molly.timeout' => null, 'molly.test_timeout' => null]);
});

afterEach(function (): void {
    File::deleteDirectory($this->home);
});

it('uses the documented defaults when nobody set anything', function (): void {
    expect($this->resolve->handle())->toEqual(RunSettings::layer([]));
});

it('uses the machine settings for everything the application leaves unset', function (): void {
    $saved = ['runtime' => ['agent' => 'ollama', 'model' => 'machine-model'], 'loop' => ['max_iterations' => 5, 'timeout_seconds' => 60, 'test_timeout_seconds' => 30]];
    $this->store->write(MollySettings::fromArray($saved));

    expect($this->resolve->handle()->toArray())->toBe($saved);
});

it('lets the application configuration win over the machine settings', function (): void {
    $this->store->write(MollySettings::fromArray(['runtime' => ['agent' => 'amp', 'model' => 'machine-model'], 'loop' => ['max_iterations' => 5]]));
    config(['molly.agent' => 'ollama', 'molly.model' => 'application-model', 'molly.max_attempts' => 2, 'molly.timeout' => 90, 'molly.test_timeout' => 45]);

    expect($this->resolve->handle()->toArray())->toBe([
        'runtime' => ['agent' => 'ollama', 'model' => 'application-model'],
        'loop' => ['max_iterations' => 2, 'timeout_seconds' => 90, 'test_timeout_seconds' => 45],
    ]);
});

it("lets a task's overrides win over the application, and an Orb win over both", function (): void {
    config(['molly.model' => 'application-model', 'molly.timeout' => 90]);
    $overrides = ['runtime' => ['model' => 'task-model'], 'loop' => ['timeout_seconds' => 15]];

    expect($this->resolve->handle($overrides)->model)->toBe('task-model')
        ->and($this->resolve->handle($overrides)->timeoutSeconds)->toBe(15)
        ->and($this->resolve->handle($overrides, ['runtime' => 'ollama', 'model' => 'orb-model', 'name' => 'big'])->model)->toBe('orb-model')
        ->and($this->resolve->handle($overrides, ['runtime' => 'ollama', 'model' => 'orb-model', 'name' => 'big'])->timeoutSeconds)->toBe(15)
        ->and($this->resolve->handle($overrides, ['runtime' => 'amp', 'model' => null])->toArray()['runtime'])->toBe(['agent' => 'amp', 'model' => null]);
});

it('ignores an override that is not a run setting', function (): void {
    expect($this->resolve->handle(['parallel_checks' => false, 'verification' => ['pest' => 'advisory']]))->toEqual($this->resolve->handle());
});

it('reads configuration without changing it', function (): void {
    config(['molly.model' => 'application-model']);
    $before = config('molly');

    $this->resolve->handle([], ['runtime' => 'ollama', 'model' => 'orb-model']);

    expect(config('molly'))->toBe($before);
});

it('builds the document a run stores from the value', function (): void {
    $settings = $this->resolve->handle(['runtime' => ['model' => 'task-model']]);
    $document = $this->resolve->document($settings);

    expect(array_keys($document))->toBe(['schema_version', 'captured_at', 'source', 'config'])
        ->and($document['schema_version'])->toBe(MollySettings::SCHEMA_VERSION)
        ->and(strtotime($document['captured_at']))->toBeGreaterThan(time() - 60)
        ->and($document['source'])->toBe(['globals_path' => $this->home.'/settings.json'])
        ->and($document['config'])->toBe($settings->toArray())
        ->and(RunSettings::fromEffectiveConfig($document))->toEqual($settings);
});
