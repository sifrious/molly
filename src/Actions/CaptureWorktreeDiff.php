<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\File;
use RuntimeException;
use Sifrious\Molly\Workspace\Directory;
use Symfony\Component\Process\Process;
use Throwable;

/**
 * For a run on an Orb, save the difference between the starting revision and the worktree
 * for the task's files as a patch beside the run's evidence, and record its path, size, and
 * SHA-256 digest. A new file is compared with an empty one. The receipts cover the digest.
 */
class CaptureWorktreeDiff
{
    /**
     * @param  array<string, mixed>  $report
     * @return array<string, mixed> the report, with the diff in its execution target
     */
    public function handle(string $workspace, string $runId, array $report): array
    {
        $target = $report['execution_target'] ?? null;
        if (! is_array($target) || ($target['kind'] ?? null) !== 'orb') {
            return $report;
        }
        $base = $target['starting_revision'] ?? null;
        $paths = array_values(array_unique(array_filter([...($report['scope'] ?? []), $report['protected_test']['path'] ?? null], is_string(...))));
        sort($paths, SORT_STRING);
        try {
            if (! is_string($base) || preg_match('/\A[0-9a-f]{40}\z/', $base) !== 1) {
                throw new RuntimeException('The run has no starting revision.');
            }
            $patch = '';
            foreach ($paths as $path) {
                $tracked = $this->git($workspace, ['cat-file', '-e', $base.':'.$path])->isSuccessful();
                $diff = $tracked
                    ? $this->git($workspace, ['diff', '--no-color', '--no-ext-diff', '--binary', $base, '--', $path])
                    : (is_file($workspace.'/'.$path) ? $this->git($workspace, ['diff', '--no-color', '--no-ext-diff', '--binary', '--no-index', '--', '/dev/null', $path]) : null);
                if ($diff !== null && ! in_array($diff->getExitCode(), [0, 1], true)) {
                    throw new RuntimeException('git diff failed for '.$path.': '.trim($diff->getErrorOutput()));
                }
                $patch .= $diff?->getOutput() ?? '';
            }
            $file = storage_path('molly/'.$runId.'/worktree.patch');
            Directory::ensure(dirname($file), 0700);
            File::put($file, $patch);
            @chmod($file, 0600);
            $report['execution_target']['diff'] = [
                'status' => 'captured',
                'base' => $base,
                'paths' => $paths,
                'path' => $file,
                'bytes' => strlen($patch),
                'sha256' => hash('sha256', $patch),
            ];
        } catch (Throwable $exception) {
            $report['execution_target']['diff'] = ['status' => 'unavailable', 'reason' => 'WORKTREE_DIFF_UNAVAILABLE: '.$exception->getMessage()];
        }

        return $report;
    }

    /** @param  list<string>  $arguments */
    private function git(string $directory, array $arguments): Process
    {
        $process = new Process(['git', '-C', $directory, ...$arguments]);
        $process->setTimeout(30);
        $process->run();

        return $process;
    }
}
