<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use RuntimeException;
use Sifrious\Molly\CommandLog\CommandLog;
use Sifrious\Molly\CommandLog\CommandRecord;
use Sifrious\Molly\CommandLog\SealedEnvelope;
use Throwable;

use function Laravel\Prompts\note;
use function Laravel\Prompts\table;
use function Laravel\Prompts\warning;

class MollyCommandsCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:commands
        {--workspace= : Workspace whose command log to read (default: current app)}
        {--ticket= : Show only records for this ticket, such as MME-123}
        {--session= : Show only records for this run ID}
        {--item= : Show only records for this task ID}
        {--unseal : Open sealed payloads with the needs-you health private key on this Mac}
        {--verify : Check that every record matches its hash and links to the one before}
        {--prune : Delete day files older than the retention setting}
        {--json : Print JSON only}';

    protected $description = 'Replay the command log: list each recorded step in order, open sealed payloads, check the hash chain, or prune old days. Reads only, except --prune.';

    public function handle(CommandLog $log): int
    {
        try {
            $workspace = (string) ($this->option('workspace') ?: base_path());

            if ($this->option('prune')) {
                return $this->show(['status' => 'ok', 'removed' => $log->prune($workspace)], fn (array $payload) => note('Removed '.count($payload['removed']).' day file(s).'));
            }

            if ($this->option('verify')) {
                $chain = $log->verify($workspace);

                return $this->show(['status' => $chain['intact'] ? 'ok' : 'error', ...$chain], function (array $payload): void {
                    note("Checked {$payload['checked']} record(s).".($payload['starts_after_pruned'] ? ' The log starts after pruned days.' : ''));
                    foreach ($payload['problems'] as $problem) {
                        warning($problem);
                    }
                }, $chain['intact'] ? self::SUCCESS : self::FAILURE);
            }

            $records = $log->records($workspace, $this->stringOption('ticket'), $this->stringOption('session'), $this->stringOption('item'));
            $privateKey = $this->option('unseal') ? $this->privateKey($log) : null;
            $rows = array_map(fn (CommandRecord $record): array => [
                ...$record->withoutSealed(),
                'sealed' => $record->sealed !== null,
                ...($privateKey !== null ? ['details' => $this->open($record, $privateKey)] : []),
            ], $records);

            return $this->show(['status' => 'ok', 'records' => $rows], function (array $payload): void {
                if ($payload['records'] === []) {
                    note('No commands recorded.');

                    return;
                }
                table(['#', 'Command', 'Result', 'Sent', 'Ticket', 'Session', 'Sealed'], array_map(fn (array $row): array => [
                    $row['sequence'], $row['command'], $row['result'], $row['sent_at'], $row['ticket'] ?? '', $row['session'] ?? '', $row['sealed'] ? 'yes' : 'no',
                ], $payload['records']));
            });
        } catch (Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['status' => 'error', 'error' => $exception->getMessage()]);
        }
    }

    /**
     * @param  array<string, mixed>  $payload
     * @param  callable(array<string, mixed>): void  $render
     */
    private function show(array $payload, callable $render, int $exitCode = self::SUCCESS): int
    {
        if ($this->option('json')) {
            $this->writeJson($payload);
        } else {
            $render($payload);
        }

        return $exitCode;
    }

    private function privateKey(CommandLog $log): string
    {
        $path = $log->hubSettings()->privateKeyFile;
        if (! is_file($path) || ! is_readable($path)) {
            throw new RuntimeException('UNSEAL_KEY_MISSING: no health private key on this Mac. Only the Mac that ran `needs-you health-keygen` can open sealed payloads.');
        }

        return trim((string) file_get_contents($path));
    }

    /** @return array<string, mixed>|null */
    private function open(CommandRecord $record, string $privateKey): ?array
    {
        return $record->sealed === null ? null : SealedEnvelope::open($record->sealed, $privateKey);
    }

    private function stringOption(string $name): ?string
    {
        $value = $this->option($name);

        return is_string($value) && $value !== '' ? $value : null;
    }
}
