<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Agents\AcceptanceWriter;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Workspace;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/** The repository from the report: one commit with a README and a test, and no Laravel application files. */
function notLaravelRepository(string $test = 'tests/Feature/ExampleTest.php'): string
{
    $workspace = sys_get_temp_dir().'/molly-not-laravel-'.Str::uuid();
    File::ensureDirectoryExists($workspace);
    File::put($workspace.'/README.md', "# Example\n");
    writeProtectedTest($workspace, $test);
    commitGitWorkspace($workspace);

    return $workspace;
}

/** @param  array<string, string>  $files */
function laravelShapedRepository(array $files): string
{
    $workspace = sys_get_temp_dir().'/molly-laravel-shape-'.Str::uuid();
    File::ensureDirectoryExists($workspace.'/app');
    File::put($workspace.'/app/Greeting.php', '<?php return null;');
    foreach ($files as $path => $contents) {
        File::put($workspace.'/'.$path, $contents);
    }
    writeProtectedTest($workspace, 'tests/Feature/GreetingTest.php');
    commitGitWorkspace($workspace);

    return $workspace;
}

/** @return array{0: int, 1: string|null} the exit code and the error code and message of a JSON command */
function refusedWith(string $command, array $parameters): array
{
    [$exit, $answer] = mollyJson($command, $parameters);

    return [$exit, $answer['error'] ?? $answer['report']['error'] ?? null];
}

beforeEach(function (): void {
    $this->workspace = notLaravelRepository();
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

it('refuses a Git repository that is not a Laravel application before it checks the test, and saves no task', function (string $test): void {
    [$exit, $error] = refusedWith('molly:create', [
        'prompt' => 'Add a /ping route',
        '--name' => 'x13',
        '--workspace' => $this->workspace,
        '--file' => ['routes/web.php'],
        '--test' => $test,
    ]);

    expect($exit)->toBe(1)
        ->and($error)->toStartWith('WORKSPACE_INVALID: '.realpath($this->workspace).' is not a Laravel application: it has no artisan file. Pass --workspace with your Laravel project root.')
        ->and(Task::count())->toBe(0);
})->with([
    'with the test file' => ['tests/Feature/ExampleTest.php'],
    'without the test file' => ['tests/Feature/MissingTest.php'],
]);

it('refuses the same repository in molly:run before any other input check', function (): void {
    [$exit, $error] = refusedWith('molly:run', [
        'prompt' => 'Add a /ping route',
        '--workspace' => $this->workspace,
        '--file' => ['routes/web.php'],
        '--test' => 'tests/Feature/MissingTest.php',
    ]);

    expect($exit)->toBe(1)
        ->and($error)->toStartWith('WORKSPACE_INVALID: '.realpath($this->workspace).' is not a Laravel application');
});

it('refuses the same repository in molly:import before it asks GitHub', function (): void {
    Process::fake();

    [$exit, $error] = refusedWith('molly:import', [
        'issue' => 'https://github.com/sifrious/molly/issues/42',
        '--workspace' => $this->workspace,
        '--file' => ['routes/web.php'],
        '--test' => 'tests/Feature/ExampleTest.php',
    ]);

    expect($exit)->toBe(1)
        ->and($error)->toStartWith('WORKSPACE_INVALID: '.realpath($this->workspace).' is not a Laravel application');
    Process::assertNothingRan();
    expect(Task::count())->toBe(0);
});

it('refuses the same repository in molly:story before it asks the model', function (): void {
    AcceptanceWriter::fake()->preventStrayPrompts();

    [$exit, $error] = refusedWith('molly:story', [
        'story' => 'As a visitor I see Hello.',
        '--workspace' => $this->workspace,
        '--file' => ['routes/web.php'],
        '--test' => 'tests/Feature/StoryTest.php',
    ]);

    expect($exit)->toBe(1)
        ->and($error)->toStartWith('WORKSPACE_INVALID: '.realpath($this->workspace).' is not a Laravel application');
    AcceptanceWriter::assertNeverPrompted();
    expect(Task::count())->toBe(0);
});

it('accepts a Laravel application and saves its task', function (array $files): void {
    $workspace = laravelShapedRepository($files);

    [$exit, $answer] = mollyJson('molly:create', [
        'prompt' => 'Return Hello.',
        '--workspace' => $workspace,
        '--file' => ['app/Greeting.php'],
        '--test' => 'tests/Feature/GreetingTest.php',
    ]);
    File::deleteDirectory($workspace);

    expect($exit)->toBe(0)
        ->and(Task::count())->toBe(1);
})->with([
    'laravel/framework in require' => [['artisan' => '<?php', 'composer.json' => '{"require":{"laravel/framework":"^13.0"}}']],
    'laravel/framework in require-dev' => [['artisan' => '<?php', 'composer.json' => '{"require-dev":{"laravel/framework":"^13.0"}}']],
]);

it('applies the Laravel application definition to the workspace', function (array $files, ?string $reason): void {
    $workspace = laravelShapedRepository($files);
    $check = fn () => (new Workspace($workspace))->assertLaravelApplication();

    if ($reason === null) {
        expect($check)->not->toThrow(RuntimeException::class);
    } else {
        expect($check)->toThrow(RuntimeException::class, 'WORKSPACE_INVALID: '.realpath($workspace).' is not a Laravel application: '.$reason.'. Pass --workspace with your Laravel project root.');
    }
    File::deleteDirectory($workspace);
})->with([
    'a Laravel application' => [['artisan' => '<?php', 'composer.json' => '{"require":{"laravel/framework":"^13.0"}}'], null],
    'no artisan file' => [['composer.json' => '{"require":{"laravel/framework":"^13.0"}}'], 'it has no artisan file'],
    'no composer.json' => [['artisan' => '<?php'], 'it has no composer.json'],
    'composer.json without laravel/framework' => [['artisan' => '<?php', 'composer.json' => '{"require":{"symfony/console":"^7.0"}}'], 'composer.json does not require laravel/framework'],
    'laravel/framework as a string, not a package' => [['artisan' => '<?php', 'composer.json' => '{"require":"laravel/framework"}'], 'composer.json does not require laravel/framework'],
    'laravel/framework set to null' => [['artisan' => '<?php', 'composer.json' => '{"require":{"laravel/framework":null}}'], 'composer.json does not require laravel/framework'],
    'composer.json that is not valid JSON' => [['artisan' => '<?php', 'composer.json' => '{"require": '], 'composer.json is not valid JSON'],
    'composer.json that is a JSON string' => [['artisan' => '<?php', 'composer.json' => '"laravel/framework"'], 'composer.json is not a JSON object'],
]);

it('refuses a composer.json without laravel/framework in molly:create, with the test file present', function (): void {
    $workspace = laravelShapedRepository(['artisan' => '<?php', 'composer.json' => '{"require":{"symfony/console":"^7.0"}}']);

    [$exit, $error] = refusedWith('molly:create', [
        'prompt' => 'Return Hello.',
        '--workspace' => $workspace,
        '--file' => ['app/Greeting.php'],
        '--test' => 'tests/Feature/GreetingTest.php',
    ]);
    File::deleteDirectory($workspace);

    expect($exit)->toBe(1)
        ->and($error)->toStartWith('WORKSPACE_INVALID: ')
        ->and($error)->toContain('composer.json does not require laravel/framework')
        ->and(Task::count())->toBe(0);
});

it('keeps the missing test message for a Laravel application', function (): void {
    $workspace = sys_get_temp_dir().'/molly-laravel-missing-test-'.Str::uuid();
    writeLaravelApplicationFiles($workspace);
    File::ensureDirectoryExists($workspace.'/app');
    File::put($workspace.'/app/Greeting.php', '<?php return null;');
    commitGitWorkspace($workspace);

    [$exit, $error] = refusedWith('molly:create', [
        'prompt' => 'Return Hello.',
        '--workspace' => $workspace,
        '--file' => ['app/Greeting.php'],
        '--test' => 'tests/Feature/GreetingTest.php',
    ]);
    File::deleteDirectory($workspace);

    expect($exit)->toBe(1)
        ->and($error)->toStartWith('PROTECTED_TEST_MISSING: tests/Feature/GreetingTest.php does not exist in '.realpath($workspace));
});
