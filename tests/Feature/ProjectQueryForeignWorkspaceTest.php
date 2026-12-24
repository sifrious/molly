<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CheckGraphFreshness;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\QueryProjectGraph;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-project-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);

    // A second checkout that another Molly application indexed. It is not a Git checkout,
    // so its manifest records the no-git revision and a fresh project:workspace unit.
    $this->foreign = sys_get_temp_dir().'/molly-foreign-'.Str::uuid();
    writeLaravelApplicationFiles($this->foreign);
    File::ensureDirectoryExists($this->foreign.'/.molly/graphs');
    File::put($this->foreign.'/.molly/graphs/manifest.json', json_encode([
        'schema_version' => 1,
        'revision' => 'no-git',
        'lock_hash' => null,
        'units' => [[
            'id' => 'project:workspace',
            'package' => 'project',
            'namespace' => 'project',
            'exact_version' => 'workspace',
            'status' => 'ready',
            'revision' => 'no-git',
            'lock_hash' => null,
        ]],
    ], JSON_PRETTY_PRINT));

    $this->knowledgeDatabase = sys_get_temp_dir().'/molly-project-'.Str::uuid().'.sqlite';
    config()->set('molly.knowledge.database', $this->knowledgeDatabase);
    $this->task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
    File::deleteDirectory($this->foreign);
    File::delete($this->knowledgeDatabase);
});

it('does not report a foreign manifest as fresh when this application has no saved tasks for the workspace', function () {
    // The foreign manifest is fresh on its own terms. The query must not present it as this application's graph.
    expect(app(CheckGraphFreshness::class)->handle($this->foreign, ['project:workspace'])['status'])->toBe('fresh');

    $result = app(QueryProjectGraph::class)->handle('Hello', $this->foreign);

    expect($result['nodes'])->toBeEmpty()
        ->and($result['workspace_records']['saved_tasks'])->toBe(0)
        ->and($result['workspace_records']['note'])->toContain('no saved tasks for '.realpath($this->foreign))
        ->and($result['workspace_records']['note'])->toContain('molly:project:query')
        ->and($result['freshness']['status'])->toBe('not_indexed')
        ->and($result['freshness']['stale'])->toBeNull()
        ->and($result['freshness']['reason'])->toContain('does not describe this application');
});

it('prints the no saved tasks note in text output and the field in JSON output', function () {
    Artisan::call('molly:project:query', ['concept' => 'Hello', '--workspace' => $this->foreign]);

    expect(Artisan::output())->toContain('no saved tasks for');

    Artisan::call('molly:project:query', ['concept' => 'Hello', '--workspace' => $this->foreign, '--json' => true]);
    $json = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);

    expect($json['workspace_records']['saved_tasks'])->toBe(0)
        ->and($json['freshness']['status'])->toBe('not_indexed')
        ->and($json['freshness']['stale'])->toBeNull();
});

it('keeps the saved task count and existing freshness for a workspace this application saved tasks for', function () {
    $result = app(QueryProjectGraph::class)->handle('Hello', $this->workspace);

    expect($result['workspace_records']['saved_tasks'])->toBe(1)
        ->and($result['workspace_records']['note'])->toBeNull()
        ->and($result['freshness']['status'])->not->toBe('not_indexed')
        ->and($result['freshness'])->toHaveKey('reasons');
});
