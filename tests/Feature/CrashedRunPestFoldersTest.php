<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\EndInterruptedRuns;
use Sifrious\Molly\Actions\RecoverAbandonedTasks;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

/*
 * A Molly process killed with SIGKILL while Pest runs never reaches the cleanup of its Pest folders, so each pest-<random>/laravel
 * folder stays in the evidence of its run. Settling the run deletes those folders. Links are never followed, and the rest of the
 * evidence stays. The Pest run is simulated by planting the folders a killed run leaves behind.
 */

beforeEach(function (): void {
    $this->workspace = realpath(sys_get_temp_dir()).'/molly-crashed-pest-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace);
    $this->outside = realpath(sys_get_temp_dir()).'/molly-crashed-pest-outside-'.Str::uuid();
    File::ensureDirectoryExists($this->outside.'/linked-pest');
    File::ensureDirectoryExists($this->outside.'/linked-laravel');
    File::put($this->outside.'/linked-pest/keep.txt', 'outside');
    File::put($this->outside.'/linked-laravel/keep.txt', 'outside');
    $this->evidence = [];
});

afterEach(function (): void {
    foreach ($this->evidence as $directory) {
        File::deleteDirectory($directory);
    }
    File::deleteDirectory($this->workspace);
    File::deleteDirectory($this->outside);
});

/** @return array{0: Task, 1: Run} a task and its run, both marked running by $workerId */
function crashedRunTask(string $workerId, int $leaseMinutes): array
{
    $task = Task::create([
        'prompt' => 'Return Hello.', 'workspace' => test()->workspace, 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php',
        'status' => 'running', 'attempt_number' => 1, 'worker_id' => $workerId,
        'claimed_at' => now()->subMinutes(20), 'heartbeat_at' => now()->subMinutes(15), 'lease_expires_at' => now()->addMinutes($leaseMinutes),
    ]);
    $run = $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'running', 'report' => ['phase' => 'Running Pest and Tarpit review in parallel']]);

    return [$task, $run];
}

/**
 * Plant what a killed run leaves in its evidence: a pest folder with a laravel folder, a pest folder that is a link,
 * a laravel folder that is a link, and the rest of the evidence.
 *
 * @return array{pest: string, linked_pest: string, linked_laravel: string, evidence: string}
 */
function plantPestEvidence(string $evidence, string $outside): array
{
    $pest = $evidence.'/pest-'.bin2hex(random_bytes(12));
    File::ensureDirectoryExists($pest.'/laravel/storage/logs');
    File::put($pest.'/laravel/storage/logs/laravel.log', 'left by a killed run');
    File::put($pest.'/junit.xml', '<testsuites/>');

    $linkedPest = $evidence.'/pest-'.bin2hex(random_bytes(12));
    symlink($outside.'/linked-pest', $linkedPest);

    $linkedLaravel = $evidence.'/pest-'.bin2hex(random_bytes(12));
    File::ensureDirectoryExists($linkedLaravel);
    symlink($outside.'/linked-laravel', $linkedLaravel.'/laravel');

    File::put($evidence.'/worktree.patch', 'diff');
    File::ensureDirectoryExists($evidence.'/complexity');
    File::put($evidence.'/complexity/report.json', '{}');

    return ['pest' => $pest, 'linked_pest' => $linkedPest, 'linked_laravel' => $linkedLaravel, 'evidence' => $evidence];
}

it('deletes the Laravel folder of each Pest run that a lease expiry settled, and keeps links, their targets and the rest of the evidence', function (): void {
    [$task, $run] = crashedRunTask('other-host:41', -5);
    $left = plantPestEvidence(storage_path('molly/'.$run->id), $this->outside);
    $this->evidence[] = $left['evidence'];

    $result = app(RecoverAbandonedTasks::class)->handle();

    $run->refresh();
    expect(array_column($result['recovered'], 'task_id'))->toBe([(string) $task->id])
        ->and($run->status)->toBe('failed')
        ->and($run->report['error'])->toStartWith('RUN_ABANDONED: ')
        ->and(is_dir($left['pest'].'/laravel'))->toBeFalse()
        ->and(is_dir($left['pest']))->toBeTrue()
        ->and(is_file($left['pest'].'/junit.xml'))->toBeTrue()
        ->and(is_link($left['linked_pest']))->toBeTrue()
        ->and(is_file($this->outside.'/linked-pest/keep.txt'))->toBeTrue()
        ->and(is_link($left['linked_laravel'].'/laravel'))->toBeFalse()
        ->and(is_dir($left['linked_laravel']))->toBeTrue()
        ->and(is_file($this->outside.'/linked-laravel/keep.txt'))->toBeTrue()
        ->and(file_get_contents($left['evidence'].'/worktree.patch'))->toBe('diff')
        ->and(file_get_contents($left['evidence'].'/complexity/report.json'))->toBe('{}');
});

it('deletes the Laravel folder when a retry claim settles the abandoned run, after the claim commits', function (): void {
    [$task, $run] = crashedRunTask('other-host:42', -5);
    $left = plantPestEvidence(storage_path('molly/'.$run->id), $this->outside);
    $this->evidence[] = $left['evidence'];

    $claimed = app(LocalAgentBus::class)->claim($task->id, 'new-worker', retry: true);

    expect($claimed->status)->toBe('running')
        ->and($claimed->worker_id)->toBe('new-worker')
        ->and($run->fresh()->status)->toBe('failed')
        ->and(is_dir($left['pest'].'/laravel'))->toBeFalse()
        ->and(is_file($left['pest'].'/junit.xml'))->toBeTrue()
        ->and(is_file($this->outside.'/linked-pest/keep.txt'))->toBeTrue();
});

it('keeps the Pest folders when the claim that settles the run is refused and rolled back', function (): void {
    [$task, $run] = crashedRunTask('other-host:43', -5);
    $left = plantPestEvidence(storage_path('molly/'.$run->id), $this->outside);
    $this->evidence[] = $left['evidence'];

    expect(fn () => app(LocalAgentBus::class)->claim($task->id, 'new-worker'))
        ->toThrow(RuntimeException::class, 'TASK_NOT_PENDING');

    expect($run->fresh()->status)->toBe('running')
        ->and($task->fresh()->status)->toBe('running')
        ->and(is_dir($left['pest'].'/laravel'))->toBeTrue();
});

it('keeps the Pest folders of a run whose worker still holds its lease', function (): void {
    [$task, $run] = crashedRunTask('fixed-worker', 10);
    $left = plantPestEvidence(storage_path('molly/'.$run->id), $this->outside);
    $this->evidence[] = $left['evidence'];

    $result = app(RecoverAbandonedTasks::class)->handle();

    expect($result['recovered'])->toBe([])
        ->and($run->fresh()->status)->toBe('running')
        ->and(is_dir($left['pest'].'/laravel'))->toBeTrue()
        ->and(is_link($left['linked_pest']))->toBeTrue();
});

it('deletes the Laravel folders of an interrupted run only in the workspace and checkout that were ended', function (): void {
    $ended = Run::create(['prompt' => 'Return Hello.', 'workspace' => $this->workspace, 'checkout_id' => 'checkout-crashed', 'status' => 'running', 'report' => ['phase' => 'Running Pest']]);
    $other = Run::create(['prompt' => 'Return Hello.', 'workspace' => $this->workspace.'-other', 'checkout_id' => 'checkout-crashed', 'status' => 'running', 'report' => ['phase' => 'Running Pest']]);
    $endedLeft = plantPestEvidence(storage_path('molly/'.$ended->id), $this->outside);
    $otherLeft = plantPestEvidence(storage_path('molly/'.$other->id), $this->outside);
    $this->evidence = [...$this->evidence, $endedLeft['evidence'], $otherLeft['evidence']];

    $settled = app(EndInterruptedRuns::class)->handle($this->workspace, 'checkout-crashed');

    expect($settled->modelKeys())->toBe([$ended->id])
        ->and($ended->fresh()->status)->toBe('failed')
        ->and($ended->fresh()->report['error'])->toStartWith('RUN_INTERRUPTED: ')
        ->and(is_dir($endedLeft['pest'].'/laravel'))->toBeFalse()
        ->and(is_file($endedLeft['pest'].'/junit.xml'))->toBeTrue()
        ->and($other->fresh()->status)->toBe('running')
        ->and(is_dir($otherLeft['pest'].'/laravel'))->toBeTrue()
        ->and(is_file($this->outside.'/linked-pest/keep.txt'))->toBeTrue();
});
