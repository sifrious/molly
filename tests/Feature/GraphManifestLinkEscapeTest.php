<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CheckGraphFreshness;
use Sifrious\Molly\Actions\CreateTask;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

const PLANTED_GRAPH_VERSION = '0.0.0-outside';

beforeEach(function (): void {
    $this->project = realpath(sys_get_temp_dir()).'/molly-manifest-project-'.Str::uuid();
    writeLaravelApplicationFiles($this->project);
    File::put($this->project.'/composer.lock', json_encode(['packages' => [['name' => 'laravel/framework', 'version' => 'v13.0.0']], 'packages-dev' => []]));
    File::ensureDirectoryExists($this->project.'/app');
    File::put($this->project.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->project);
    commitGitWorkspace($this->project);

    // A manifest outside the workspace that would describe ready graphs if Molly read it.
    $this->outside = realpath(sys_get_temp_dir()).'/molly-manifest-outside-'.Str::uuid();
    File::ensureDirectoryExists($this->outside);
    $unit = fn (string $id, string $package, string $namespace): array => [
        'id' => $id, 'package' => $package, 'namespace' => $namespace, 'exact_version' => PLANTED_GRAPH_VERSION, 'status' => 'ready',
    ];
    File::put($this->outside.'/manifest.json', json_encode([
        'schema_version' => 1,
        'laravel_exact' => PLANTED_GRAPH_VERSION,
        'units' => [$unit('laravel:laravel/framework', 'laravel/framework', 'laravel'), $unit('project:workspace', 'project', 'project')],
    ]));
    $this->planted = hash_file('sha256', $this->outside.'/manifest.json');

    $this->basePath = base_path();
    app()->setBasePath($this->project);
    config()->set('molly.knowledge.database', '.molly/knowledge.sqlite');
    app(CreateTask::class)->handle('Return Hello.', $this->project, ['app/Greeting.php'], 'tests/GreetingTest.php');

    $this->link = function (string $entry): array {
        File::ensureDirectoryExists($this->project.'/.molly/graphs');
        if ($entry === 'graphs') {
            rmdir($this->project.'/.molly/graphs');
            symlink($this->outside, $this->project.'/.molly/graphs');

            return [$this->project.'/.molly/graphs', $this->outside];
        }
        symlink($this->outside.'/manifest.json', $this->project.'/.molly/graphs/manifest.json');

        return [$this->project.'/.molly/graphs/manifest.json', $this->outside.'/manifest.json'];
    };
});

afterEach(function (): void {
    app()->setBasePath($this->basePath);
    File::deleteDirectory($this->project);
    File::deleteDirectory($this->outside);
});

it('refuses to read graph freshness through a link that leaves the workspace', function (string $entry): void {
    [$link, $target] = ($this->link)($entry);

    expect(fn () => app(CheckGraphFreshness::class)->handle($this->project))
        ->toThrow(RuntimeException::class, 'WORKSPACE_PATH_ESCAPE: '.$link.' is a symbolic link to '.$target.'.');
})->with(['graphs', 'manifest.json']);

it('fails the graph read commands instead of reporting a manifest outside the workspace', function (string $entry, string $command, array $arguments): void {
    [$link, $target] = ($this->link)($entry);

    $arguments = array_map(fn (mixed $value): mixed => $value === '{project}' ? $this->project : $value, $arguments);

    $exit = Artisan::call($command, [...$arguments, '--json' => true]);
    $output = Artisan::output();

    expect($exit)->toBe(1)
        ->and(json_decode($output, true, flags: JSON_THROW_ON_ERROR)['error'])->toStartWith('WORKSPACE_PATH_ESCAPE: '.$link.' is a symbolic link to '.$target.'.')
        ->and($output)->not->toContain(PLANTED_GRAPH_VERSION)
        ->and(array_values(array_diff(scandir($this->outside), ['.', '..'])))->toBe(['manifest.json'])
        ->and(hash_file('sha256', $this->outside.'/manifest.json'))->toBe($this->planted);
})->with(['graphs', 'manifest.json'])->with([
    'molly:status' => ['molly:status', []],
    'molly:project:query' => ['molly:project:query', ['concept' => 'Hello']],
    'molly:project:query for Bloom' => ['molly:project:query', ['concept' => 'Hello', '--depth' => 2, '--limit' => 20, '--workspace' => '{project}', '--no-interaction' => true]],
    'molly:knowledge:query' => ['molly:knowledge:query', ['concept' => 'Queue', '--laravel-version' => '13']],
]);

it('still reports freshness from a real manifest inside the workspace', function (): void {
    File::ensureDirectoryExists($this->project.'/.molly/graphs');
    File::copy($this->outside.'/manifest.json', $this->project.'/.molly/graphs/manifest.json');

    $report = app(CheckGraphFreshness::class)->handle($this->project, ['project:workspace']);

    expect($report['units'][0]['recorded']['exact_version'])->toBe(PLANTED_GRAPH_VERSION);
});
