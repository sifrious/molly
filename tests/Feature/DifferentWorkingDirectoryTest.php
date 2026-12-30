<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\TarpitReviewer;

require_once __DIR__.'/../Support/RunnableLaravelWorkspace.php';

/*
 * M03.8: the commands run from a directory outside the application and reach it through --workspace.
 * The application sits at PARENT/app and every command runs from PARENT/outside, an empty directory
 * that is not a Git checkout. A run must execute Pest and Git in the application, leave the
 * outside directory empty, and leave the process where it started. A --workspace that does not
 * name a directory must fail with WORKSPACE_INVALID and the path as typed. Only the model is faked.
 */
beforeEach(function (): void {
    // Under /tmp so Pest's path-derived test class names stay short on every host.
    $this->parent = '/tmp/molly-cwd-'.bin2hex(random_bytes(8));
    $this->outside = $this->parent.'/outside';
    File::ensureDirectoryExists($this->outside);
    $this->mollyHome = $this->parent.'/home';
    putenv('MOLLY_HOME='.$this->mollyHome);
    $_ENV['MOLLY_HOME'] = $this->mollyHome;
    config([
        'molly.knowledge.database' => $this->parent.'/knowledge.sqlite',
        'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'],
        'molly.agent' => 'ollama',
    ]);
    $this->cwd = getcwd();
    chdir($this->outside);
});

afterEach(function (): void {
    chdir($this->cwd);
    File::deleteDirectory($this->parent);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

it('completes a run in the application named by --workspace from a directory outside it', function (string $option): void {
    $workspace = runnableLaravelWorkspace($this->parent.'/app');
    $option = str_replace('@', $this->parent, $option);
    ChangeWriter::fake([['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => str_replace("'Hi'", "'Hello'", File::get($workspace.'/app/Greeting.php'))]]]])->preventStrayPrompts();
    TarpitReviewer::fake([['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding in the selected files.']), 'findings' => []]])->preventStrayPrompts();

    [$exit, $run] = mollyJson('molly:run', ['prompt' => 'Return Hello from App\Greeting::text().', '--workspace' => $option, '--file' => ['app/Greeting.php'], '--test' => 'tests/Feature/GreetingTest.php']);

    expect($exit)->toBe(0, json_encode($run['report']['verification'] ?? $run))
        ->and($run['status'])->toBe('completed')
        ->and($run['report']['verification']['status'])->toBe('passed')
        ->and($run['report']['verification']['command'][1])->toBe($workspace.'/vendor/bin/pest')
        ->and($run['report']['verification']['output'])->toContain('Configuration: '.$workspace.'/phpunit.xml')
        ->and(File::get($workspace.'/app/Greeting.php'))->toContain("return 'Hello';")
        ->and(getcwd())->toBe(realpath($this->outside))
        ->and(File::allFiles($this->outside, true))->toBe([])
        ->and(File::directories($this->outside))->toBe([]);

    [$exit, $shown] = mollyJson('molly:show', ['run' => $run['id']]);
    expect($exit)->toBe(0)
        ->and($shown['status'])->toBe('completed');
})->with([
    'an absolute path' => ['@/app'],
    'a relative path' => ['../app'],
]);

it('fails with WORKSPACE_INVALID and the typed path when --workspace does not name a directory', function (string $command, array $parameters, string $option): void {
    File::put($this->parent.'/file', 'not a directory');
    $option = str_replace('@', $this->parent, $option);

    [$exit, $result] = mollyJson($command, [...$parameters, '--workspace' => $option]);

    expect($exit)->toBe(1, json_encode($result))
        ->and(json_encode($result, JSON_UNESCAPED_SLASHES))->toContain('WORKSPACE_INVALID: '.$option.' ')
        ->and(File::exists($this->parent.'/missing'))->toBeFalse()
        ->and(File::allFiles($this->outside, true))->toBe([])
        ->and(getcwd())->toBe(realpath($this->outside));
})->with([
    'run' => ['molly:run', ['prompt' => 'Return Hello.', '--file' => ['app/Greeting.php'], '--test' => 'tests/Feature/GreetingTest.php']],
    'create' => ['molly:create', ['prompt' => 'Return Hello.', '--file' => ['app/Greeting.php'], '--test' => 'tests/Feature/GreetingTest.php']],
    'story' => ['molly:story', ['story' => 'Visitors see Hello.', '--test' => 'tests/Feature/StoryTest.php']],
    'doctor' => ['molly:doctor', []],
    'status' => ['molly:status', []],
    'project:index' => ['molly:project:index', []],
    'project:query' => ['molly:project:query', ['concept' => 'Hello']],
    'knowledge:query' => ['molly:knowledge:query', ['concept' => 'route']],
    'knowledge:query tarpit' => ['molly:knowledge:query', ['concept' => 'state', '--namespace' => 'tarpit']],
    'journal' => ['molly:journal', ['--project' => true]],
    'glossary' => ['molly:glossary', []],
    'worker status' => ['molly:worker', ['action' => 'status']],
    'commands' => ['molly:commands', []],
])->with([
    'an absolute missing path' => ['@/missing'],
    'a relative missing path' => ['../missing'],
    'a file' => ['@/file'],
]);
