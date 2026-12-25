<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\ResolveEffectiveRunConfig;
use Sifrious\Molly\Actions\RunTask;
use Sifrious\Molly\Execution\Sandbox;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Workspace\BindWorkspaceReference;

require_once __DIR__.'/../../Support/LaravelApplicationFixture.php';

it('injects Sandbox and run config collaborators into RunTask', function () {
    $action = app(RunTask::class);
    $reflection = new ReflectionClass($action);

    foreach ([
        'sandbox' => Sandbox::class,
        'resolveEffectiveRunConfig' => ResolveEffectiveRunConfig::class,
        'bindWorkspaceReference' => BindWorkspaceReference::class,
    ] as $property => $type) {
        $prop = $reflection->getProperty($property);
        $prop->setAccessible(true);
        expect($prop->getValue($action))->toBeInstanceOf($type);
    }
});

it('builds the initial run report from one leased task snapshot', function () {
    $root = sys_get_temp_dir().'/molly-run-task-'.uniqid('', true);
    writeLaravelApplicationFiles($root);
    mkdir($root.'/routes', 0700, true);
    file_put_contents($root.'/routes/web.php', "<?php\n");
    $digest = writeProtectedTest($root, 'tests/Feature/ExampleTest.php');
    commitGitWorkspace($root);
    $baseline = ['classification' => 'missing_behavior', 'reason' => 'tests_failed', 'test_digest' => $digest];
    $task = Task::create([
        'nickname' => 'prep-snapshot',
        'prompt' => 'Prepare one identity snapshot.',
        'workspace' => $root,
        'paths' => ['routes/web.php'],
        'test_path' => 'tests/Feature/ExampleTest.php',
        'test_digest' => $digest,
        'source' => ['test_lock' => ['red_baseline' => [...$baseline, 'seed' => 'before the lease']]],
        'context_snapshot' => ['seed' => 'before the lease'],
    ]);
    config(['molly.preview.url' => 'http://localhost/preview']);
    // The run reads the task twice. The report holds what it read second, when it had the workspace.
    $leased = ['settings_overrides' => ['parallel_checks' => false], 'seed' => 'creation-snapshot'];
    $reads = 0;
    Task::retrieved(function () use ($task, $leased, $baseline, &$reads): void {
        if (++$reads === 1) {
            DB::table('molly_tasks')->where('id', $task->id)->update([
                'context_snapshot' => json_encode($leased),
                'source' => json_encode(['test_lock' => ['red_baseline' => $baseline]]),
            ]);
        }
    });
    $saved = function (RunSettings $settings, ?string $taskId) use ($root): array {
        $report = null;
        app(RunTask::class)->handle('Prepare one identity snapshot.', $root, ['routes/web.php'], 'tests/Feature/ExampleTest.php', $settings,
            taskId: $taskId, shouldStop: fn (): bool => true, prepared: function (Run $run) use (&$report): void {
                $report = $run->fresh()->report;
            });

        return $report;
    };

    try {
        $report = $saved(new RunSettings('ollama', 'chosen-model', 60, 30, 3), $task->id);
        $nullReport = $saved(new RunSettings('amp', 'chosen-model', 60, 30, 3), null);
    } finally {
        File::deleteDirectory($root);
    }

    expect($report['scope'])->toBe(['routes/web.php'])
        ->and($report['protected_test'])->toBe([
            'path' => 'tests/Feature/ExampleTest.php',
            'digest' => $digest,
            'writable' => false,
        ])
        ->and($report['red_baseline'])->toBe($baseline)
        ->and([$report['provider'], $report['model']])->toBe(['ollama', 'chosen-model'])
        ->and($report['snapshots']['task_creation'])->toBe($leased)
        ->and($report['snapshots']['before']['status'])->toBe('captured')
        ->and($report['snapshots']['before']['files'][0]['sha256'])->toBe(hash('sha256', "<?php\n"))
        ->and($report['snapshots']['before']['preview']['reason'])->toBe('No recognized Blade or Livewire source was selected for a preview.')
        ->and($report['snapshots']['after']['status'])->toBe('not_captured')
        ->and($report['components']['status'])->toBe('not_compared')
        ->and($nullReport['snapshots']['task_creation'])->toBeNull()
        ->and($nullReport['red_baseline'])->toBeNull()
        ->and([$nullReport['provider'], $nullReport['model']])->toBe(['amp', null]);
});

it('exposes named success and terminated finalization helpers on RunTask', function () {
    $reflection = new ReflectionClass(RunTask::class);
    expect($reflection->hasMethod('persistSuccessfulCompletion'))->toBeTrue()
        ->and($reflection->hasMethod('persistTerminatedFinalization'))->toBeTrue()
        ->and($reflection->getMethod('persistSuccessfulCompletion')->isPrivate())->toBeTrue()
        ->and($reflection->getMethod('persistTerminatedFinalization')->isPrivate())->toBeTrue();
});
