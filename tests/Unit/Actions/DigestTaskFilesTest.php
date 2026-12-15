<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\DigestTaskFiles;
use Sifrious\Molly\Models\Task;

/*
 * The digest says what an approval was for. It is saved with the approval and worked out again later,
 * so the same files must always give the same digest.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-digest-'.Str::uuid();
    foreach (['app/Greeting.php' => 'greeting', 'app/Other.php' => 'other', 'tests/GreetingTest.php' => 'test'] as $path => $contents) {
        File::ensureDirectoryExists(dirname($this->workspace.'/'.$path));
        File::put($this->workspace.'/'.$path, $contents);
    }
    $this->digest = fn (array $paths = ['app/Greeting.php', 'app/New.php'], string $test = 'tests/GreetingTest.php'): string => app(DigestTaskFiles::class)
        ->handle(new Task(['workspace' => $this->workspace, 'paths' => $paths, 'test_path' => $test]));
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

it('gives the same digest for the same files in any order, and never changes how it is written', function (): void {
    $greeting = hash('sha256', 'greeting');

    expect(DigestTaskFiles::of(['app/New.php' => null, 'app/Greeting.php' => $greeting]))
        ->toBe(DigestTaskFiles::of(['app/Greeting.php' => $greeting, 'app/New.php' => null]))
        ->toBe(hash('sha256', "app/Greeting.php\0".$greeting."\napp/New.php\0missing\n"));
});

it('gives another digest when a file has another path, other contents, or is missing', function (): void {
    [$one, $two] = [hash('sha256', 'one'), hash('sha256', 'two')];

    expect(array_unique([
        DigestTaskFiles::of(['app/A.php' => $one, 'app/B.php' => $two]),
        DigestTaskFiles::of(['app/A.php' => $two, 'app/B.php' => $one]),
        DigestTaskFiles::of(['app/A.php' => $one, 'app/C.php' => $two]),
        DigestTaskFiles::of(['app/A.php' => $one, 'app/B.php' => null]),
        DigestTaskFiles::of(['app/A.php' => $one]),
        DigestTaskFiles::of([]),
    ]))->toHaveCount(6);
});

it('reads the files that the task may change and its Pest test', function (): void {
    expect(($this->digest)())->toBe(DigestTaskFiles::of([
        'app/Greeting.php' => hash('sha256', 'greeting'),
        'app/New.php' => null,
        'tests/GreetingTest.php' => hash('sha256', 'test'),
    ]))
        // A task that may still write its test has it among its paths.
        ->and(($this->digest)(['app/Greeting.php', 'app/New.php', 'tests/GreetingTest.php']))->toBe(($this->digest)());
});

it('sees a change of any of these files and of no other', function (Closure $change, bool $seen): void {
    $before = ($this->digest)();
    $change($this->workspace);

    expect(($this->digest)() !== $before)->toBe($seen);
})->with([
    'a changed file' => [fn (string $root) => File::put($root.'/app/Greeting.php', 'Greeting'), true],
    'a deleted file' => [fn (string $root) => File::delete($root.'/app/Greeting.php'), true],
    'a file that was missing' => [fn (string $root) => File::put($root.'/app/New.php', ''), true],
    'a changed test' => [fn (string $root) => File::append($root.'/tests/GreetingTest.php', "\n"), true],
    'another file' => [fn (string $root) => File::put($root.'/app/Other.php', 'changed'), false],
]);

it('reads a file that is larger than a model may read', function (): void {
    config(['molly.max_file_bytes' => 4]);
    File::put($this->workspace.'/app/Greeting.php', str_repeat('a', 100_000));

    expect(($this->digest)())->toMatch('/\A[0-9a-f]{64}\z/');
});

it('refuses a file that it cannot read and names it', function (): void {
    skipWhenRootIgnoresPermissions();
    chmod($this->workspace.'/app/Greeting.php', 0000);

    try {
        expect(fn () => ($this->digest)())->toThrow(RuntimeException::class, 'FILE_UNREADABLE: Molly could not read app/Greeting.php (Permission denied).');
    } finally {
        chmod($this->workspace.'/app/Greeting.php', 0600);
    }
});

it('refuses a symbolic link in the place of a file', function (): void {
    File::delete($this->workspace.'/app/Greeting.php');
    symlink($this->workspace.'/app/Other.php', $this->workspace.'/app/Greeting.php');

    expect(fn () => ($this->digest)())->toThrow(RuntimeException::class, 'PATH_INVALID');
});

it('refuses a workspace that is gone', function (): void {
    File::deleteDirectory($this->workspace);

    expect(fn () => ($this->digest)())->toThrow(RuntimeException::class, 'WORKSPACE_INVALID');
});
