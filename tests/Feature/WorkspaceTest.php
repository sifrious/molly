<?php

use Illuminate\Filesystem\Filesystem;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Workspace;

beforeEach(function (): void {
    $this->workspaceDirectory = sys_get_temp_dir().'/molly-workspace-'.bin2hex(random_bytes(8));
    mkdir($this->workspaceDirectory.'/app', 0700, true);
    $this->workspaceDirectory = realpath($this->workspaceDirectory);
});

afterEach(function (): void {
    (new Filesystem)->deleteDirectory($this->workspaceDirectory);
    (new Filesystem)->deleteDirectory($this->workspaceDirectory.'-outside');
});

it('keeps the required Pest test out of writable paths unless test edits are allowed', function (): void {
    mkdir($this->workspaceDirectory.'/tests', 0700, true);
    file_put_contents($this->workspaceDirectory.'/tests/GreetingTest.php', '<?php');
    $workspace = new Workspace($this->workspaceDirectory);

    expect($workspace->taskPaths(['app/File.php', 'tests/GreetingTest.php'], 'tests/GreetingTest.php'))->toBe(['app/File.php'])
        ->and($workspace->taskPaths([], 'tests/GreetingTest.php', true))->toBe(['tests/GreetingTest.php']);
    expect(fn () => $workspace->taskPaths([], 'tests/GreetingTest.php'))
        ->toThrow(RuntimeException::class, 'TEST_PROTECTED');
});

it('reads missing files and applies new file contents', function (): void {
    $workspace = new Workspace($this->workspaceDirectory);
    $before = $workspace->read(['app/NewFile.php']);

    $workspace->apply([['path' => 'app/NewFile.php', 'content' => '<?php return 1;']], $before);

    expect($before)->toBe(['app/NewFile.php' => null]);
    expect($workspace->read(['app/NewFile.php']))->toBe(['app/NewFile.php' => '<?php return 1;']);
});

it('rejects traversal and unselected directory paths', function (string $path): void {
    $workspace = new Workspace($this->workspaceDirectory);

    expect(fn () => $workspace->read([$path]))->toThrow(RuntimeException::class, 'PATH_INVALID');
})->with(['app/../outside.php', 'app/.secret', '/app/File.php', 'vendor/File.php', 'app//File.php', 'app/']);

it('rejects file and directory symlinks', function (bool $directory): void {
    file_put_contents($this->workspaceDirectory.'/original.php', 'private');
    symlink($directory ? $this->workspaceDirectory : $this->workspaceDirectory.'/original.php', $this->workspaceDirectory.'/app/link');
    $workspace = new Workspace($this->workspaceDirectory);

    expect(fn () => $workspace->read([$directory ? 'app/link/original.php' : 'app/link']))
        ->toThrow(RuntimeException::class, 'PATH_INVALID');
})->with([false, true]);

it('refuses a write when a selected directory becomes a link after the check', function (): void {
    $outside = $this->workspaceDirectory.'-outside';
    mkdir($outside, 0700);
    file_put_contents($outside.'/Clock.php', 'outside');
    mkdir($this->workspaceDirectory.'/app/Deep', 0700);
    file_put_contents($this->workspaceDirectory.'/app/Deep/Clock.php', 'original');
    file_put_contents($this->workspaceDirectory.'/app/First.php', 'original');
    $workspace = new Workspace($this->workspaceDirectory);
    $before = $workspace->read(['app/First.php', 'app/Deep/Clock.php']);
    $filesystem = new Filesystem;
    $swapped = false;
    // The first write runs after the check of every path and before the check of the second path.
    File::partialMock()->shouldReceive('replace')->andReturnUsing(function (string $path, string $content, ?int $mode = null) use ($filesystem, $outside, &$swapped): void {
        $filesystem->replace($path, $content, $mode);
        if (! $swapped) {
            $swapped = true;
            rename($this->workspaceDirectory.'/app/Deep', $this->workspaceDirectory.'/app/Moved');
            symlink($outside, $this->workspaceDirectory.'/app/Deep');
        }
    });

    expect(fn () => $workspace->apply([
        ['path' => 'app/First.php', 'content' => 'replacement'],
        ['path' => 'app/Deep/Clock.php', 'content' => 'from the proposal'],
    ], $before))->toThrow(RuntimeException::class, 'WORKSPACE_WRITE_FAILED');
    expect(file_get_contents($outside.'/Clock.php'))->toBe('outside')
        ->and(file_get_contents($this->workspaceDirectory.'/app/Moved/Clock.php'))->toBe('original')
        ->and(file_get_contents($this->workspaceDirectory.'/app/First.php'))->toBe('original');
});

it('rejects oversized reads and proposals before writing', function (): void {
    config(['molly.max_file_bytes' => 3]);
    file_put_contents($this->workspaceDirectory.'/app/File.php', 'four');
    $workspace = new Workspace($this->workspaceDirectory);

    expect(fn () => $workspace->read(['app/File.php']))->toThrow(RuntimeException::class, 'FILE_TOO_LARGE');
    expect(fn () => $workspace->apply([['path' => 'app/New.php', 'content' => 'four']], ['app/New.php' => null]))
        ->toThrow(RuntimeException::class, 'FILE_TOO_LARGE');
    expect(file_exists($this->workspaceDirectory.'/app/New.php'))->toBeFalse();
});

it('rejects too many files', function (): void {
    config(['molly.max_files' => 1]);
    $workspace = new Workspace($this->workspaceDirectory);

    expect(fn () => $workspace->read(['app/One.php', 'app/Two.php']))->toThrow(RuntimeException::class, 'FILES_INVALID');
});

it('preserves concurrent edits instead of applying the model proposal', function (): void {
    $path = $this->workspaceDirectory.'/app/File.php';
    file_put_contents($path, 'before');
    $workspace = new Workspace($this->workspaceDirectory);
    $before = $workspace->read(['app/File.php']);
    file_put_contents($path, 'user edit');

    expect(fn () => $workspace->apply([['path' => 'app/File.php', 'content' => 'model edit']], $before))
        ->toThrow(RuntimeException::class, 'WORKSPACE_CHANGED');
    expect(file_get_contents($path))->toBe('user edit');
});

it('validates every proposal before applying the first edit', function (): void {
    file_put_contents($this->workspaceDirectory.'/app/One.php', 'before');
    $workspace = new Workspace($this->workspaceDirectory);
    $before = $workspace->read(['app/One.php', 'app/Two.php']);

    expect(fn () => $workspace->apply([
        ['path' => 'app/One.php', 'content' => 'changed'],
        ['path' => 'app/NotAllowed.php', 'content' => 'changed'],
    ], $before))->toThrow(RuntimeException::class, 'CHANGES_INVALID');
    expect(file_get_contents($this->workspaceDirectory.'/app/One.php'))->toBe('before');
});

it('restores existing bytes and removes new files after a later write fails', function (): void {
    $existing = $this->workspaceDirectory.'/app/Existing.php';
    $failing = $this->workspaceDirectory.'/app/Fail.php';
    file_put_contents($existing, "original\0bytes");
    $workspace = new Workspace($this->workspaceDirectory);
    $before = $workspace->read(['app/Existing.php', 'app/New.php', 'app/Fail.php']);
    $filesystem = new Filesystem;
    File::partialMock()->shouldReceive('replace')->andReturnUsing(function (string $path, string $content) use ($filesystem, $failing): void {
        if ($path === $failing) {
            throw new RuntimeException('Simulated disk failure.');
        }
        $filesystem->replace($path, $content);
    });

    expect(fn () => $workspace->apply([
        ['path' => 'app/Existing.php', 'content' => 'replacement'],
        ['path' => 'app/New.php', 'content' => 'new file'],
        ['path' => 'app/Fail.php', 'content' => 'fails'],
    ], $before))->toThrow(RuntimeException::class, 'WORKSPACE_WRITE_FAILED');
    expect($workspace->read(array_keys($before)))->toBe($before);
});

it('names files that could not be restored', function (): void {
    $existing = $this->workspaceDirectory.'/app/Existing.php';
    $failing = $this->workspaceDirectory.'/app/Fail.php';
    file_put_contents($existing, 'original');
    $workspace = new Workspace($this->workspaceDirectory);
    $before = $workspace->read(['app/Existing.php', 'app/Fail.php']);
    $filesystem = new Filesystem;
    File::partialMock()->shouldReceive('replace')->andReturnUsing(function (string $path, string $content) use ($filesystem, $failing): void {
        if ($path === $failing || $content === 'original') {
            throw new RuntimeException('Simulated disk failure.');
        }
        $filesystem->replace($path, $content);
    });

    expect(fn () => $workspace->apply([
        ['path' => 'app/Existing.php', 'content' => 'replacement'],
        ['path' => 'app/Fail.php', 'content' => 'fails'],
    ], $before))->toThrow(RuntimeException::class, 'WORKSPACE_ROLLBACK_FAILED: Review these files before continuing: app/Existing.php');
    expect(file_get_contents($existing))->toBe('replacement');
});

it('blocks overlapping locks across workspace instances', function (): void {
    $first = new Workspace($this->workspaceDirectory);
    $second = new Workspace($this->workspaceDirectory);

    $result = $first->exclusively(function () use ($second): string {
        expect(fn () => $second->exclusively(fn () => 'unexpected'))->toThrow(RuntimeException::class, 'WORKSPACE_BUSY');

        return 'finished';
    });

    expect($result)->toBe('finished');
    expect($second->exclusively(fn () => 'next run'))->toBe('next run');
});

/** @return array<string, string> every file of Molly in the workspace and what it holds */
function lockFilesOf(string $workspace): array
{
    $files = [];
    foreach (is_dir($workspace.'/.molly') ? scandir($workspace.'/.molly') : [] as $name) {
        if (is_file($workspace.'/.molly/'.$name)) {
            $files[$name] = file_get_contents($workspace.'/.molly/'.$name);
        }
    }

    return $files;
}

it('holds the locks of a run while somebody looks at an idle workspace', function (): void {
    $workspace = new Workspace($this->workspaceDirectory);
    $lease = $workspace->exclusively(fn (string $lease): string => $lease);
    $files = lockFilesOf($this->workspaceDirectory);

    $result = $workspace->whenIdle(function () use ($lease): string {
        $other = new Workspace($this->workspaceDirectory);
        expect(fn () => $other->exclusively(fn () => 'unexpected'))->toThrow(RuntimeException::class, 'WORKSPACE_BUSY')
            ->and(fn () => $other->duringCheck($lease, fn () => 'unexpected'))->toThrow(RuntimeException::class, 'WORKSPACE_BUSY')
            // Both at the same time: a run that starts between the two would be taken for a killed one.
            ->and(array_filter(['run.lock', 'checks.lock'], fn (string $lock): bool => flock(fopen($this->workspaceDirectory.'/.molly/'.$lock, 'c'), LOCK_EX | LOCK_NB)))->toBe([]);

        return 'looked';
    });

    expect($result)->toBe('looked')
        ->and(array_keys($files))->toBe(['checks.lease', 'checks.lock', 'run.lock'])
        ->and(lockFilesOf($this->workspaceDirectory))->toBe($files)
        ->and($workspace->duringCheck($lease, fn () => 'next check'))->toBe('next check')
        ->and($workspace->exclusively(fn () => 'next run'))->toBe('next run');
});

it('does not look at a workspace while a run or one of its checks works', function (Closure $work): void {
    $workspace = new Workspace($this->workspaceDirectory);
    $looked = false;
    $started = microtime(true);

    $work($workspace, function () use (&$looked): void {
        expect(function () use (&$looked): void {
            (new Workspace($this->workspaceDirectory))->whenIdle(function () use (&$looked): void {
                $looked = true;
            });
        })->toThrow(RuntimeException::class, 'WORKSPACE_BUSY');
    });

    expect($looked)->toBeFalse()
        ->and(microtime(true) - $started)->toBeLessThan(1.0)
        ->and($workspace->exclusively(fn () => 'next run'))->toBe('next run');
})->with([
    'a run' => [fn (Workspace $workspace, Closure $look) => $workspace->exclusively($look)],
    'a check that outlived its run' => [fn (Workspace $workspace, Closure $look) => $workspace->duringCheck($workspace->exclusively(fn (string $lease): string => $lease), $look)],
]);

it('creates nothing when somebody looks at a workspace without the lock files of a run', function (?string $missing): void {
    $workspace = new Workspace($this->workspaceDirectory);
    if ($missing !== null) {
        $workspace->exclusively(fn (): null => null);
        unlink($this->workspaceDirectory.'/.molly/'.$missing);
    }
    $files = lockFilesOf($this->workspaceDirectory);

    expect($workspace->whenIdle(fn () => 'unexpected'))->toBeNull()
        ->and(lockFilesOf($this->workspaceDirectory))->toBe($files)
        ->and(is_dir($this->workspaceDirectory.'/.molly'))->toBe($missing !== null);
})->with(['no .molly folder' => [null], 'no run.lock' => ['run.lock'], 'no checks.lock' => ['checks.lock']]);

it('refuses to look through a link', function (string $link, string $code): void {
    $workspace = new Workspace($this->workspaceDirectory);
    $workspace->exclusively(fn (): null => null);
    rename($this->workspaceDirectory.'/'.$link, $this->workspaceDirectory.'/app/moved');
    symlink($this->workspaceDirectory.'/app/moved', $this->workspaceDirectory.'/'.$link);

    expect(fn () => $workspace->whenIdle(fn () => 'unexpected'))->toThrow(RuntimeException::class, $code);
})->with([['.molly', 'WORKSPACE_PATH_ESCAPE'], ['.molly/run.lock', 'WORKSPACE_LOCK_INVALID'], ['.molly/checks.lock', 'WORKSPACE_LOCK_INVALID']]);

it('releases the workspace lock when the callback throws', function (): void {
    $workspace = new Workspace($this->workspaceDirectory);

    expect(fn () => $workspace->exclusively(fn () => throw new RuntimeException('Task failed.')))
        ->toThrow(RuntimeException::class, 'Task failed.');
    expect((new Workspace($this->workspaceDirectory))->exclusively(fn () => 'next run'))->toBe('next run');

    expect(fn () => $workspace->whenIdle(fn () => throw new RuntimeException('The look failed.')))
        ->toThrow(RuntimeException::class, 'The look failed.');
    expect((new Workspace($this->workspaceDirectory))->exclusively(fn () => 'next run'))->toBe('next run');
});

it('rejects symlinked lock files and lock directories', function (bool $directory): void {
    if ($directory) {
        symlink($this->workspaceDirectory.'/app', $this->workspaceDirectory.'/.molly');
    } else {
        mkdir($this->workspaceDirectory.'/.molly');
        file_put_contents($this->workspaceDirectory.'/app/lock', '');
        symlink($this->workspaceDirectory.'/app/lock', $this->workspaceDirectory.'/.molly/run.lock');
    }
    $workspace = new Workspace($this->workspaceDirectory);

    // A linked .molly is reported as a workspace escape; a linked lock file below it stays WORKSPACE_LOCK_INVALID.
    expect(fn () => $workspace->exclusively(fn () => 'unexpected'))->toThrow(RuntimeException::class, $directory ? 'WORKSPACE_PATH_ESCAPE: '.$this->workspaceDirectory.'/.molly is a symbolic link' : 'WORKSPACE_LOCK_INVALID');
})->with([false, true]);

it('rejects invalid lock locations without invoking the callback', function (bool $directoryIsFile): void {
    if ($directoryIsFile) {
        file_put_contents($this->workspaceDirectory.'/.molly', 'not a directory');
    } else {
        mkdir($this->workspaceDirectory.'/.molly/run.lock', 0700, true);
    }
    $workspace = new Workspace($this->workspaceDirectory);

    expect(fn () => $workspace->exclusively(fn () => 'unexpected'))->toThrow(RuntimeException::class, 'WORKSPACE_LOCK_INVALID');
})->with([false, true]);

it('keeps the file mode of a selected file when applying a proposal', function () {
    $workspace = new Workspace($this->workspaceDirectory);
    $path = $this->workspaceDirectory.'/app/Greeting.php';
    file_put_contents($path, '<?php return "original";');
    chmod($path, 0644);
    $before = $workspace->read(['app/Greeting.php']);

    $workspace->apply([['path' => 'app/Greeting.php', 'content' => '<?php return "changed";']], $before);

    expect(fileperms($path) & 0777)->toBe(0644)
        ->and(file_get_contents($path))->toBe('<?php return "changed";');
});
