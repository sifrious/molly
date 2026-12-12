<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Redaction\SecretRedactor;
use Sifrious\Molly\Settings\UserHome;
use Sifrious\Molly\Work\LoopRun;

/**
 * Read the runs molly-core keeps on this machine. It reads task.json, journal.jsonl and lease.json
 * and changes nothing. The lease's token is a secret, so only the holder and the times are used.
 */
class ReadLoopRuns
{
    public function __construct(private SecretRedactor $redactor) {}

    /**
     * Every run in progress, then the latest $ended others.
     *
     * @return list<array<string, mixed>>
     */
    public function handle(int $ended): array
    {
        $runs = [];
        foreach ($this->directories() as $directory) {
            $lease = $this->json($directory.'/lease.json');
            if ($lease !== null) {
                $runs[] = ['directory' => $directory, 'lease' => $lease, 'live' => $this->live($lease)];
            }
        }
        usort($runs, fn (array $a, array $b): int => [$b['live'], $b['lease']['acquired_at_ms'] ?? 0] <=> [$a['live'], $a['lease']['acquired_at_ms'] ?? 0]);
        $live = count(array_filter($runs, fn (array $run): bool => $run['live']));

        return array_map(fn (array $run): array => $this->redactor->value(LoopRun::describe(
            basename($run['directory']),
            $this->json($run['directory'].'/task.json') ?? [],
            $this->entries($run['directory'].'/journal.jsonl'),
            $run['lease'],
            $run['live'],
        )), array_slice($runs, 0, $live + $ended));
    }

    /**
     * The run folders: a run has a journal, even before its first entry.
     *
     * @return list<string>
     */
    public function directories(): array
    {
        $journals = array_merge(...array_map(
            fn (string $path): array => glob(rtrim($path, '/').'/*/journal.jsonl') ?: [],
            $this->paths(),
        ), ...[[]]);

        return array_values(array_unique(array_map(dirname(...), $journals)));
    }

    /** @return list<string> */
    public function paths(): array
    {
        $paths = array_filter(array_map(trim(...), explode(',', (string) config('molly.runs.paths'))), fn (string $path): bool => $path !== '');

        return array_values(array_map(UserHome::expand(...), $paths));
    }

    /**
     * Whether the holder still runs. A killed process leaves its lease unreleased until the time
     * limit, so the process is checked too.
     *
     * @param  array<string, mixed>  $lease
     */
    private function live(array $lease): bool
    {
        $ends = ($lease['renewed_at_ms'] ?? 0) + ($lease['ttl_ms'] ?? 0);
        if (($lease['released'] ?? null) !== false || $ends < (int) (microtime(true) * 1000)) {
            return false;
        }

        $pid = $lease['holder']['pid'] ?? null;
        if (! is_int($pid) || $pid < 2 || ! function_exists('posix_kill')) {
            return true;
        }

        // Error 1 is EPERM: the process exists and belongs to another user.
        return posix_kill($pid, 0) || posix_get_last_error() === 1;
    }

    /**
     * The complete lines of a journal. A run that is writing can leave a cut-off last line.
     *
     * @return list<array<string, mixed>>
     */
    private function entries(string $path): array
    {
        $lines = explode("\n", (string) @file_get_contents($path));

        return array_values(array_filter(array_map(fn (string $line): mixed => json_decode($line, true), $lines), is_array(...)));
    }

    /** @return array<string, mixed>|null */
    private function json(string $path): ?array
    {
        $data = json_decode((string) @file_get_contents($path), true);

        return is_array($data) ? $data : null;
    }
}
