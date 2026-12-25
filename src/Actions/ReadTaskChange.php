<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Redaction\SecretRedactor;
use Sifrious\Molly\Workspace;
use Symfony\Component\Process\Exception\ExceptionInterface;
use Symfony\Component\Process\Process;

/** The change a saved task made, as a patch to read. It runs git diff and changes nothing. */
class ReadTaskChange
{
    private const LIMIT = 400_000;

    public function __construct(private SecretRedactor $redactor) {}

    /** @return array{diff: string|null, source: string} */
    public function handle(Task $task, ?Run $run): array
    {
        // A run on an Orb saved the patch of its own worktree.
        $saved = $run?->report['execution_target']['diff'] ?? null;
        if (($saved['status'] ?? null) === 'captured' && is_string($saved['path'] ?? null) && is_file($saved['path'])) {
            return $this->change((string) file_get_contents($saved['path'], length: self::LIMIT), 'The patch the Orb saved after its run.');
        }

        try {
            $workspace = new Workspace($task->workspace);
            $patch = '';
            foreach (array_unique([...($task->paths ?? []), $task->test_path]) as $path) {
                $tracked = $this->git($workspace->path, ['ls-files', '--error-unmatch', '--', $path])->isSuccessful();
                $patch .= match (true) {
                    $tracked => $this->git($workspace->path, ['diff', '--no-color', '--no-ext-diff', '--no-textconv', 'HEAD', '--', $path])->getOutput(),
                    is_file($workspace->path.'/'.$path) => $this->git($workspace->path, ['diff', '--no-color', '--no-ext-diff', '--no-textconv', '--no-index', '--', '/dev/null', $path])->getOutput(),
                    default => '',
                };
            }
        } catch (RuntimeException|ExceptionInterface $exception) {
            return ['diff' => null, 'source' => $exception->getMessage()];
        }

        return $this->change($patch, $patch === ''
            ? 'The task files have no uncommitted changes in the workspace.'
            : 'The uncommitted changes to the task files, as the workspace is now. They can include edits made after the run.');
    }

    /** @return array{diff: string|null, source: string} */
    private function change(string $patch, string $source): array
    {
        return [
            'diff' => $patch === '' ? null : $this->redactor->value(mb_strcut($patch, 0, self::LIMIT, 'UTF-8')),
            'source' => $source.(strlen($patch) >= self::LIMIT ? ' The page shows the first 400 KB.' : ''),
        ];
    }

    /** @param  list<string>  $arguments */
    private function git(string $directory, array $arguments): Process
    {
        $process = new Process(['git', ...$arguments], $directory, timeout: 15);
        $process->run();

        return $process;
    }
}
