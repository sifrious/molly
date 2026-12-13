<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CaptureWorktreeDiff;

/*
 * A run on an Orb saves what it changed as a patch beside its evidence. The report that comes in is the one of the
 * run, and the report that comes out says where the patch is, or why there is none.
 */

beforeEach(function (): void {
    $this->workspace = realpath(sys_get_temp_dir()).'/molly-worktree-diff-'.Str::uuid();
    $this->runId = (string) Str::uuid();
    $this->patch = storage_path('molly/'.$this->runId.'/worktree.patch');
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', "<?php return null;\n");
    writeProtectedTest($this->workspace);
    $this->base = commitGitWorkspace($this->workspace);
    $this->report = [
        'scope' => ['app/Greeting.php', 'app/Farewell.php'],
        'protected_test' => ['path' => 'tests/GreetingTest.php'],
        'execution_target' => ['kind' => 'orb', 'target_id' => 'the-orb', 'starting_revision' => $this->base],
    ];
    $this->capture = fn (array $report): array => app(CaptureWorktreeDiff::class)->handle($this->workspace, $this->runId, $report);
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
    File::deleteDirectory(dirname($this->patch));
});

it('saves a changed file and a new file of the task as one patch', function (): void {
    File::put($this->workspace.'/app/Greeting.php', "<?php return 'Hello';\n");
    File::put($this->workspace.'/app/Farewell.php', "<?php return 'Goodbye';\n");
    File::put($this->workspace.'/app/Other.php', "<?php return 'Not a file of the task';\n");
    // The run has a starting revision, so a later commit in the worktree stays part of the patch.
    commitGitWorkspace($this->workspace, 'Change the greeting');

    $report = ($this->capture)($this->report);
    $patch = File::get($this->patch);

    expect($report)->toBe([...$this->report, 'execution_target' => [...$this->report['execution_target'], 'diff' => [
        'status' => 'captured',
        'base' => $this->base,
        'paths' => ['app/Farewell.php', 'app/Greeting.php', 'tests/GreetingTest.php'],
        'path' => $this->patch,
        'bytes' => strlen($patch),
        'sha256' => hash('sha256', $patch),
    ]]])
        ->and(preg_match_all('/^[+-](?![+-]).*$/m', $patch, $lines))->toBe(3)
        ->and($lines[0])->toBe(["+<?php return 'Goodbye';", '-<?php return null;', "+<?php return 'Hello';"])
        ->and($patch)->toContain('new file mode')
        ->and(fileperms($this->patch) & 0777)->toBe(0600);
});

it('saves an empty patch when no file of the task changed', function (): void {
    $diff = ($this->capture)($this->report)['execution_target']['diff'];

    expect([$diff['status'], $diff['bytes'], $diff['sha256']])->toBe(['captured', 0, hash('sha256', '')])
        ->and(File::get($this->patch))->toBe('');
});

it('says why there is no patch', function (Closure $given, string $reason): void {
    $report = $given->call($this, $this->report);
    $diff = ($this->capture)($report)['execution_target']['diff'];

    expect(array_keys($diff))->toBe(['status', 'reason'])
        ->and($diff['status'])->toBe('unavailable')
        ->and($diff['reason'])->toStartWith('WORKTREE_DIFF_UNAVAILABLE: '.$reason);
})->with([
    'no starting revision' => [fn (array $report): array => [...$report, 'execution_target' => ['kind' => 'orb']], 'The run has no starting revision.'],
    'a revision that is an option' => [fn (array $report): array => [...$report, 'execution_target' => ['kind' => 'orb', 'starting_revision' => '--output=/tmp/molly']], 'The run has no starting revision.'],
    'the patch cannot be written' => [function (array $report): array {
        File::ensureDirectoryExists($this->patch);

        return $report;
    }, 'file_put_contents('],
]);

it('leaves the report of a run on this machine as it is', function (array $target): void {
    $report = [...array_diff_key($this->report, ['execution_target' => 1]), ...$target];

    expect(($this->capture)($report))->toBe($report)
        ->and(File::exists($this->patch))->toBeFalse();
})->with(['no target' => [[]], 'a local target' => [['execution_target' => ['kind' => 'local', 'target_id' => 'local']]]]);
