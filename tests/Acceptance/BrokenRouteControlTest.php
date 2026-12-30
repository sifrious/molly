<?php

/*
 * Negative control for a broken route (MME-5885 M11.1).
 * The test copies the package into a temporary directory, breaks one line of routes/web.php in the
 * copy, and runs the journey in tests/Feature/WebTasksTest.php that requests the route. The journey
 * must fail and Pest must name it. The test then restores routes/web.php and the same journey must
 * pass, so the failure comes from the broken route. The working tree running the suite is not changed.
 */

use Symfony\Component\Process\Process;

/** The one copy of the package that every case in this file breaks and restores. */
final class BrokenRouteCopy
{
    public static string $path;
}

/** Copy the package and its installed dependencies. The copy has its own autoloader, so it loads its own routes/web.php. */
function brokenRouteCopy(): string
{
    $root = dirname(__DIR__, 2);
    // Under /tmp so Pest's path-derived test class names stay short on every host.
    $copy = '/tmp/molly-neg-1-'.bin2hex(random_bytes(6));
    mkdir($copy, 0755);
    foreach (['composer.json', 'phpunit.xml', 'config', 'database', 'resources', 'routes', 'src', 'tests', 'vendor'] as $path) {
        // cp -c clones files on APFS. Other filesystems and other cp programs get a plain copy.
        $command = sprintf('cp -Rc %1$s %2$s 2>/dev/null || cp -R %1$s %2$s', escapeshellarg($root.'/'.$path), escapeshellarg($copy.'/'.$path));
        Process::fromShellCommandline($command)->setTimeout(300)->mustRun();
    }

    return $copy;
}

/** Run one journey of WebTasksTest in the copy as a separate Pest process. */
function brokenRouteJourney(string $copy, string $journey): Process
{
    $process = new Process([PHP_BINARY, 'vendor/bin/pest', 'tests/Feature/WebTasksTest.php', '--filter', $journey, '--colors=never'], $copy);
    $process->setTimeout(300);
    $process->run();

    return $process;
}

beforeAll(function (): void {
    BrokenRouteCopy::$path = brokenRouteCopy();
});

afterAll(function (): void {
    Process::fromShellCommandline('rm -rf '.escapeshellarg(BrokenRouteCopy::$path))->run();
});

test('M11.1 a broken route fails the journey that requests it, and the journey passes again once the route is restored', function (string $journey, string $route, string $broken): void {
    $copy = BrokenRouteCopy::$path;
    $routes = $copy.'/routes/web.php';
    $original = file_get_contents($routes);

    expect(realpath($routes))->not->toBe(realpath(dirname(__DIR__, 2).'/routes/web.php'))
        ->and(substr_count($original, $route))->toBe(1);

    $green = brokenRouteJourney($copy, $journey);
    expect($green->getExitCode())->toBe(0, $green->getOutput().$green->getErrorOutput())
        ->and($green->getOutput())->toContain('✓ it '.$journey)->toMatch('/Tests:\s+\d+ passed/');

    try {
        file_put_contents($routes, str_replace($route, $broken, $original));
        $red = brokenRouteJourney($copy, $journey);
    } finally {
        file_put_contents($routes, $original);
    }
    // Pest exits 1 when an assertion fails and 2 when the journey throws, as it does for a route name that is not defined.
    expect($red->getExitCode())->toBeIn([1, 2], $red->getOutput().$red->getErrorOutput())
        ->and($red->getOutput())->toContain('⨯ it '.$journey)->toMatch('/Tests:\s+\d+ failed/')->not->toMatch('/\d+ passed/');

    $restored = brokenRouteJourney($copy, $journey);
    expect(hash_file('sha256', $routes))->toBe(hash('sha256', $original))
        ->and($restored->getExitCode())->toBe(0, $restored->getOutput().$restored->getErrorOutput())
        ->and($restored->getOutput())->toContain('✓ it '.$journey)->toMatch('/Tests:\s+\d+ passed/');
})->with([
    'the route that saves a task is removed' => [
        'renders labeled server forms and saves a task without execution',
        "    Route::post('/tasks', [TaskController::class, 'store'])->name('tasks.store');\n",
        '',
    ],
    'the task form moves to another address' => [
        'renders labeled server forms and saves a task without execution',
        "Route::get('/tasks/create', [TaskController::class, 'create'])",
        "Route::get('/tasks/new', [TaskController::class, 'create'])",
    ],
    'the task page calls the task list' => [
        'renders task history and escapes saved context',
        "Route::get('/tasks/{task}', [TaskController::class, 'show'])",
        "Route::get('/tasks/{task}', [TaskController::class, 'index'])",
    ],
    'the task page loses its name' => [
        'queues start and retry by ID without running the task in HTTP',
        "Route::get('/tasks/{task}', [TaskController::class, 'show'])->name('tasks.show')",
        "Route::get('/tasks/{task}', [TaskController::class, 'show'])",
    ],
]);
