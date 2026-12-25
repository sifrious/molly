<?php

namespace Sifrious\Molly;

use Closure;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use JsonException;
use RuntimeException;
use Sifrious\Molly\Workspace\Directory;
use Throwable;

class Workspace
{
    public readonly string $path;

    public function __construct(string $path)
    {
        $root = realpath($path);

        if ($root === false || ! is_dir($root)) {
            throw new RuntimeException('WORKSPACE_INVALID: '.$path.(file_exists($path) ? ' is not a directory' : ' does not exist').'. Choose an existing project directory.');
        }

        $this->path = $root;
    }

    public function exclusively(Closure $callback): mixed
    {
        return $this->withLock('run.lock', function () use ($callback): mixed {
            $lease = $this->withLock('checks.lock', function (): string {
                $lease = bin2hex(random_bytes(24));
                $path = $this->leasePath();
                if (file_put_contents($path, $lease, LOCK_EX) === false) {
                    throw new RuntimeException('WORKSPACE_LOCK_INVALID: Molly could not write the workspace lease.');
                }

                return $lease;
            });

            return $callback($lease);
        });
    }

    /**
     * Call back while this process holds the locks that a run holds, for somebody who only looks. When a run or one
     * of its checks holds them, this fails with WORKSPACE_BUSY at once. When no run ever took them, there is
     * nothing to find out, so this returns null and creates no file.
     */
    public function whenIdle(Closure $callback): mixed
    {
        foreach (['run.lock', 'checks.lock'] as $lock) {
            if (! is_file($this->path.'/.molly/'.$lock)) {
                return null;
            }
        }

        return $this->withLock('run.lock', fn (): mixed => $this->withLock('checks.lock', $callback));
    }

    public function duringCheck(string $lease, Closure $callback): mixed
    {
        return $this->withLock('checks.lock', function () use ($lease, $callback): mixed {
            $path = $this->leasePath();
            if ($lease === '' || ! is_file($path) || ! hash_equals(file_get_contents($path), $lease)) {
                throw new RuntimeException('WORKSPACE_LEASE_EXPIRED: The check belongs to an earlier workspace run.');
            }

            return $callback();
        }, LOCK_SH);
    }

    private function leasePath(): string
    {
        $path = $this->path.'/.molly/checks.lease';
        clearstatcache(true, $path);
        if (is_link($path) || (file_exists($path) && ! is_file($path))) {
            throw new RuntimeException('WORKSPACE_LOCK_INVALID: The workspace lease requires a regular file.');
        }

        return $path;
    }

    public function exclusivelyForTask(string $taskId, Closure $callback): mixed
    {
        if (! Str::isUuid($taskId)) {
            throw new RuntimeException('TASK_ID_INVALID: Use a saved task UUID.');
        }

        return $this->withLock('task-'.strtolower($taskId).'.lock', $callback);
    }

    private function withLock(string $filename, Closure $callback, int $mode = LOCK_EX): mixed
    {
        $directory = $this->path.'/.molly';
        $lockPath = $directory.'/'.$filename;
        clearstatcache();
        // A linked .molly is reported as WORKSPACE_PATH_ESCAPE, naming the link and its target.
        Directory::molly($this->path);

        if (is_link($directory) || is_link($lockPath)
            || (file_exists($directory) && ! is_dir($directory))
            || (file_exists($lockPath) && ! is_file($lockPath))) {
            throw new RuntimeException('WORKSPACE_LOCK_INVALID: The workspace lock requires a real directory and a regular file.');
        }
        if (! is_dir($directory) && ! @mkdir($directory, 0700, true) && ! is_dir($directory)) {
            throw new RuntimeException('WORKSPACE_LOCK_INVALID: Molly could not create '.$directory.'. Check free disk space and that the workspace is writable.');
        }
        if (is_link($directory) || ! is_dir($directory)) {
            throw new RuntimeException('WORKSPACE_LOCK_INVALID: The workspace lock requires a real directory.');
        }
        $lock = fopen($lockPath, 'c');
        if ($lock === false) {
            throw new RuntimeException('WORKSPACE_LOCK_INVALID: Molly could not open the workspace lock.');
        }

        try {
            if (! flock($lock, $mode | LOCK_NB)) {
                throw new RuntimeException('WORKSPACE_BUSY: Another Molly run is using this project.');
            }

            return $callback();
        } finally {
            flock($lock, LOCK_UN);
            fclose($lock);
        }
    }

    /**
     * @param  list<string>  $paths
     * @return list<string>
     */
    public function taskPaths(array $paths, string $testPath, bool $allowTestEdits = false): array
    {
        if (! array_is_list($paths) || count(array_filter($paths, is_string(...))) !== count($paths)) {
            throw new RuntimeException('FILES_INVALID: Select a list of file paths.');
        }
        if (! str_starts_with($testPath, 'tests/') || ! str_ends_with($testPath, '.php')) {
            throw ChoiceRequired::fromList('TEST_PATH_INVALID: Select a PHP test file under tests/.', $this->testFiles(), 'test');
        }

        $this->resolve($testPath);

        if (count(array_unique($paths)) !== count($paths)) {
            throw new RuntimeException('FILES_INVALID: Select a list of file paths.');
        }

        $paths = array_values(array_unique($paths));
        if ($allowTestEdits) {
            return in_array($testPath, $paths, true) ? $paths : [...$paths, $testPath];
        }

        $paths = array_values(array_filter($paths, fn (string $path): bool => $path !== $testPath));
        if ($paths === []) {
            throw ChoiceRequired::fromList('TEST_PROTECTED: Choose implementation files Molly may change. The required Pest test is read-only unless test edits are explicitly allowed.', $this->sourceFiles(), 'file', multiple: true);
        }

        return $paths;
    }

    /**
     * Why an implementation run may not write this path, or null when it may.
     * Uses the same rules as every task file: a relative path under app, routes,
     * resources, or tests, with no hidden segments or symbolic links.
     */
    public function implementationPathError(string $path, string $testPath): ?string
    {
        if ($path === $testPath) {
            return 'TEST_PROTECTED: The required Pest test is read-only for the implementation.';
        }

        try {
            $this->resolve($path);
        } catch (RuntimeException $exception) {
            return $exception->getMessage();
        }

        return null;
    }

    /**
     * Existing files under routes, app, and resources/views that a task could
     * select, in that order and sorted within each directory.
     *
     * @return list<string>
     */
    public function sourceFiles(int $limit = 200): array
    {
        $files = [];
        foreach (['routes', 'app', 'resources/views'] as $root) {
            $directory = $this->path.'/'.$root;
            if (is_link($directory) || ! is_dir($directory)) {
                continue;
            }
            $paths = array_map(fn ($file): string => $root.'/'.str_replace(DIRECTORY_SEPARATOR, '/', $file->getRelativePathname()), File::allFiles($directory));
            sort($paths, SORT_STRING);
            foreach ($paths as $path) {
                if ($this->implementationPathError($path, '') === null) {
                    $files[] = $path;
                }
                if (count($files) >= $limit) {
                    return $files;
                }
            }
        }

        return $files;
    }

    /**
     * Existing Pest files under tests/, sorted.
     *
     * @return list<string>
     */
    public function testFiles(int $limit = 200): array
    {
        $directory = $this->path.'/tests';
        if (is_link($directory) || ! is_dir($directory)) {
            return [];
        }
        $paths = array_map(fn ($file): string => 'tests/'.str_replace(DIRECTORY_SEPARATOR, '/', $file->getRelativePathname()), File::allFiles($directory));
        $paths = array_values(array_filter($paths, fn (string $path): bool => str_ends_with($path, 'Test.php') && $this->implementationPathError($path, '') === null));
        sort($paths, SORT_STRING);

        return array_slice($paths, 0, $limit);
    }

    /** @return array<string, ?string> */
    public function readProtectedTest(string $testPath): array
    {
        if (! str_starts_with($testPath, 'tests/') || ! str_ends_with($testPath, '.php')) {
            throw ChoiceRequired::fromList('TEST_PATH_INVALID: Select a PHP test file under tests/.', $this->testFiles(), 'test');
        }

        $absolute = $this->resolve($testPath);
        if (is_file($absolute) && filesize($absolute) > config('molly.max_file_bytes', 65536)) {
            throw new RuntimeException("FILE_TOO_LARGE: {$testPath} exceeds the context limit.");
        }

        $contents = file_exists($absolute) ? File::get($absolute) : null;
        if (strlen($contents ?? '') > config('molly.max_file_bytes', 65536)) {
            throw new RuntimeException("FILE_TOO_LARGE: {$testPath} exceeds the context limit.");
        }

        return [$testPath => $contents];
    }

    public function testDigest(string $testPath): ?string
    {
        $contents = $this->readProtectedTest($testPath)[$testPath];

        return $contents === null ? null : hash('sha256', $contents);
    }

    /**
     * A Laravel application has an artisan file and a composer.json that is valid JSON and requires
     * laravel/framework in require or require-dev. InitializeMollyInExistingProject uses the same rule.
     */
    public function assertLaravelApplication(): void
    {
        $reason = $this->notLaravelApplicationReason();
        if ($reason !== null) {
            throw new RuntimeException('WORKSPACE_INVALID: '.$this->path.' is not a Laravel application: '.$reason.'. Pass --workspace with your Laravel project root.');
        }
    }

    private function notLaravelApplicationReason(): ?string
    {
        if (! is_file($this->path.'/artisan')) {
            return 'it has no artisan file';
        }
        if (! is_file($this->path.'/composer.json')) {
            return 'it has no composer.json';
        }

        try {
            $composer = json_decode((string) @file_get_contents($this->path.'/composer.json'), true, 512, JSON_THROW_ON_ERROR);
        } catch (JsonException) {
            return 'composer.json is not valid JSON';
        }
        if (! is_array($composer)) {
            return 'composer.json is not a JSON object';
        }

        $requires = array_merge(is_array($composer['require'] ?? null) ? $composer['require'] : [], is_array($composer['require-dev'] ?? null) ? $composer['require-dev'] : []);

        return isset($requires['laravel/framework']) ? null : 'composer.json does not require laravel/framework';
    }

    /**
     * The error for a required test that does not exist. When the workspace is not a Laravel
     * application at all, the workspace is the problem, so say that instead.
     */
    public function missingProtectedTest(string $testPath): RuntimeException
    {
        $markers = array_filter(['artisan', 'composer.json', '.git', 'tests'], fn (string $marker): bool => file_exists($this->path.'/'.$marker));
        if ($markers === []) {
            return new RuntimeException('WORKSPACE_INVALID: '.$this->path.' is not a Laravel application: it has no artisan, composer.json, .git, or tests directory, and '.$testPath.' does not exist there. Pass --workspace with your Laravel project root.');
        }

        return new RuntimeException('PROTECTED_TEST_MISSING: '.$testPath.' does not exist in '.$this->path.'. Create and approve the required Pest test before the implementation turn.');
    }

    public function assertProtectedTestUnchanged(string $testPath, string $digest): void
    {
        $current = $this->testDigest($testPath);
        if ($current === null) {
            throw new RuntimeException('PROTECTED_TEST_MISSING: The required Pest test must exist before implementation starts.');
        }
        if (! hash_equals($digest, $current)) {
            throw new RuntimeException('PROTECTED_TEST_CHANGED: The required Pest test changed. Implementation cannot continue.');
        }
    }

    /** @param list<string> $paths
     * @return array<string, ?string>
     */
    public function read(array $paths): array
    {
        if ($paths === [] || count($paths) > config('molly.max_files', 8) || count(array_unique($paths)) !== count($paths)) {
            throw new RuntimeException('FILES_INVALID: Choose between 1 and '.config('molly.max_files', 8).' different files.');
        }

        $files = [];

        foreach ($paths as $path) {
            $absolute = $this->resolve($path);
            if (is_file($absolute) && filesize($absolute) > config('molly.max_file_bytes', 65536)) {
                throw new RuntimeException("FILE_TOO_LARGE: {$path} exceeds the context limit.");
            }
            $files[$path] = file_exists($absolute) ? File::get($absolute) : null;

            if (strlen($files[$path] ?? '') > config('molly.max_file_bytes', 65536)) {
                throw new RuntimeException("FILE_TOO_LARGE: {$path} exceeds the context limit.");
            }
        }

        return $files;
    }

    /** @param list<array{path:string, content:string}> $edits
     * @param  array<string, ?string>  $before
     */
    public function apply(array $edits, array $before): void
    {
        $this->validateEdits($edits, $before);

        if ($this->read(array_keys($before)) !== $before) {
            throw new RuntimeException('WORKSPACE_CHANGED: A selected file changed while the agent was working. No proposal was applied.');
        }
        $this->assertWritable(array_column($edits, 'path'));

        $attempted = [];
        try {
            foreach ($edits as $edit) {
                // This second check is not atomic with the write below. A directory can still
                // become a link between this check and File::replace. Closing that gap needs an
                // open-by-descriptor write, which PHP does not offer, so this check narrows it only.
                $absolute = $this->resolve($edit['path']);
                $attempted[] = $edit['path'];
                File::ensureDirectoryExists(dirname($absolute));
                // File::replace defaults new files to 0777 - umask, which would turn a
                // proposed source file executable; keep the existing mode instead.
                $mode = is_file($absolute) ? (fileperms($absolute) & 0777) : (0666 & ~umask());
                File::replace($absolute, $edit['content'], $mode);
                if (File::get($absolute) !== $edit['content']) {
                    throw new RuntimeException('The file does not match the proposed contents.');
                }
            }
        } catch (Throwable $exception) {
            $failed = $this->restore($attempted, $before);
            if ($failed !== []) {
                throw new RuntimeException('WORKSPACE_ROLLBACK_FAILED: Review these files before continuing: '.implode(', ', $failed), 0, $exception);
            }
            throw new RuntimeException('WORKSPACE_WRITE_FAILED: Molly could not write '.end($attempted).' ('.Directory::reason($exception->getMessage()).'). Original file contents were restored.', 0, $exception);
        }
    }

    /**
     * Refuse the write before anything changes when this user cannot write a selected file
     * or the directory that holds it. File::replace writes a temporary file beside the target
     * and renames it over the target, so without this check a read-only file in a writable
     * directory would be replaced, and a failed write could leave the temporary file behind.
     * The message names the path relative to the workspace and the reason the system gave.
     *
     * @param  list<string>  $paths
     */
    public function assertWritable(array $paths): void
    {
        foreach ($paths as $path) {
            $absolute = $this->resolve($path);
            $directory = dirname($absolute);
            while (! file_exists($directory) && $directory !== $this->path) {
                $directory = dirname($directory);
            }
            if (is_file($absolute) && ($reason = $this->writeBlocker($absolute)) !== null) {
                throw new RuntimeException('WORKSPACE_WRITE_FAILED: Molly cannot write '.$path.' ('.$reason.'). No files were changed. Make '.$path.' writable by this user, then retry the task.');
            }
            if (($reason = $this->writeBlocker($directory)) !== null) {
                $named = $directory === $this->path ? $this->path : substr($directory, strlen($this->path) + 1);
                throw new RuntimeException('WORKSPACE_WRITE_FAILED: Molly cannot write '.$path.' because it cannot write the directory '.$named.' ('.$reason.'). No files were changed. Make '.$named.' writable by this user, then retry the task.');
            }
        }
    }

    /** The reason the system gives for refusing this user a write to $path, or null. */
    private function writeBlocker(string $path): ?string
    {
        if (function_exists('posix_access')) {
            $mode = is_dir($path) ? POSIX_W_OK | POSIX_X_OK : POSIX_W_OK;

            return posix_access($path, $mode) ? null : posix_strerror(posix_get_last_error());
        }

        return is_writable($path) ? null : 'not writable by this user';
    }

    /**
     * @param  list<array{path: string, content: string}>  $edits
     * @param  array<string, ?string>  $before
     */
    private function validateEdits(array $edits, array $before): void
    {
        if ($edits === [] || count($edits) > count($before)) {
            throw new RuntimeException('CHANGES_INVALID: The agent must return changes within the selected files.');
        }

        $seen = [];

        foreach ($edits as $edit) {
            $path = $edit['path'] ?? null;
            $content = $edit['content'] ?? null;

            if (! is_string($path) || ! array_key_exists($path, $before) || isset($seen[$path]) || ! is_string($content)) {
                throw new RuntimeException('CHANGES_INVALID: The agent returned an unselected or repeated file.');
            }

            $this->resolve($path);

            if (strlen($content) > config('molly.max_file_bytes', 65536)) {
                throw new RuntimeException("FILE_TOO_LARGE: The proposed {$path} exceeds the file limit.");
            }

            $seen[$path] = true;
        }

    }

    /**
     * @param  list<string>  $attempted
     * @param  array<string, ?string>  $before
     * @return list<string>
     */
    private function restore(array $attempted, array $before): array
    {
        $failed = [];
        foreach (array_reverse($attempted) as $path) {
            try {
                $absolute = $this->resolve($path);
                $current = is_file($absolute) ? File::get($absolute) : null;
                if ($current === $before[$path]) {
                    continue;
                }
                if ($before[$path] === null) {
                    if (! File::delete($absolute)) {
                        throw new RuntimeException('Could not remove the new file.');
                    }
                } else {
                    // apply() kept the file's mode, so keep it again here. Without a mode,
                    // File::replace gives the file 0777 - umask, and Git reports a mode change.
                    File::replace($absolute, $before[$path], is_file($absolute) ? fileperms($absolute) & 0777 : 0666 & ~umask());
                    if (File::get($absolute) !== $before[$path]) {
                        throw new RuntimeException('Could not restore the original contents.');
                    }
                }
            } catch (Throwable) {
                $failed[] = $path;
            }
        }

        return $failed;
    }

    /** @param array<string, ?string> $before
     * @param  array<string, ?string>  $after
     * @return list<array{path:string,status:string,before_hash:?string,after_hash:?string}>
     */
    public function changes(array $before, array $after): array
    {
        $changes = [];

        foreach ($before as $path => $content) {
            $current = $after[$path];

            if ($content !== $current) {
                $changes[] = [
                    'path' => $path,
                    'status' => $content === null ? 'added' : ($current === null ? 'removed' : 'modified'),
                    'before_hash' => $this->contentHash($content),
                    'after_hash' => $this->contentHash($current),
                ];
            }
        }

        return $changes;
    }

    /**
     * @param  array<string, ?string>  $contents
     * @return array{version: int, status: string, captured_at: string, files: list<array{path: string, sha256: ?string, component: ?array{id: string, kind: string}}>, preview: array{status: string, reason: string}}
     */
    public function snapshot(array $contents): array
    {
        ksort($contents, SORT_STRING);
        $files = [];
        foreach ($contents as $path => $content) {
            $files[] = ['path' => $path, 'sha256' => $this->contentHash($content), 'component' => $this->component($path)];
        }

        return [
            'version' => 1,
            'status' => 'captured',
            'captured_at' => now()->toIso8601String(),
            'files' => $files,
            'preview' => ['status' => 'unavailable', 'reason' => 'No local preview renderer is configured.'],
        ];
    }

    /**
     * @param  list<array{path: string, status: string, before_hash: ?string, after_hash: ?string}>  $changes
     * @param  array<string, ?string>  $before
     * @return list<array{path: string, status: string, before_hash: ?string, after_hash: ?string, id: string, kind: string}>
     */
    public function componentChanges(array $changes, array $before): array
    {
        $components = [];
        $changedPaths = array_column($changes, null, 'path');
        foreach ($before as $path => $content) {
            if (($component = $this->component($path)) !== null && ($content !== null || isset($changedPaths[$path]))) {
                $components[] = [
                    ...($changedPaths[$path] ?? ['path' => $path, 'status' => 'unchanged', 'before_hash' => $this->contentHash($content), 'after_hash' => $this->contentHash($content)]),
                    ...$component,
                ];
            }
        }
        usort($components, fn (array $left, array $right): int => strcmp($left['path'], $right['path']));

        return $components;
    }

    private function contentHash(?string $content): ?string
    {
        return $content === null ? null : hash('sha256', $content);
    }

    /** @return array{id: string, kind: string}|null */
    private function component(string $path): ?array
    {
        foreach ([
            'app/Livewire/' => ['.php', 'livewire_class'],
            'app/View/Components/' => ['.php', 'blade_class'],
            'resources/views/livewire/' => ['.blade.php', 'livewire_view'],
            'resources/views/components/' => ['.blade.php', 'blade_component'],
            'resources/views/' => ['.blade.php', 'blade_view'],
        ] as $prefix => [$extension, $kind]) {
            if (str_starts_with($path, $prefix) && str_ends_with($path, $extension)) {
                return ['id' => 'component:'.$path, 'kind' => $kind];
            }
        }

        return null;
    }

    /**
     * The absolute path of a file that a task can have: below app, routes, resources, or tests,
     * with no hidden segments or symbolic links. Every other path throws PATH_INVALID.
     */
    public function resolve(string $path): string
    {
        if (! preg_match('~\A(?:app|routes|resources|tests)/[A-Za-z0-9_./-]+\z~D', $path)) {
            throw new RuntimeException('PATH_INVALID: Select relative files under app, routes, resources, or tests.');
        }

        $absolute = $this->path;

        foreach (explode('/', $path) as $segment) {
            if ($segment === '' || str_starts_with($segment, '.')) {
                throw new RuntimeException('PATH_INVALID: Hidden files and relative traversal are not allowed.');
            }

            $absolute .= '/'.$segment;

            clearstatcache(true, $absolute);
            if (is_link($absolute)) {
                throw new RuntimeException('PATH_INVALID: Selected files must not pass through symbolic links.');
            }
        }

        if (file_exists($absolute) && ! is_file($absolute)) {
            throw new RuntimeException('PATH_INVALID: Select regular files, not directories or special files.');
        }

        return $absolute;
    }
}
