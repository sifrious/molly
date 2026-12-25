<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\CheckEnvironment;
use Sifrious\Molly\Console\Tui\Status;
use Sifrious\Molly\Console\Tui\StatusRow;

use function Laravel\Prompts\intro;
use function Laravel\Prompts\outro;
use function Laravel\Prompts\spin;
use function Laravel\Prompts\table;

class MollyDoctorCommand extends Command
{
    use ReportsFailures;
    use UsesTui;

    protected $signature = 'molly:doctor {--workspace= : Workspace containing Pest} {--json : Print JSON only}';

    protected $description = 'Check Ollama readiness, Pest, run history, sandbox, and Clever without printing secrets';

    public function handle(CheckEnvironment $check): int
    {
        $workspace = (string) ($this->option('workspace') ?: base_path());
        if (! is_dir($workspace)) {
            $message = 'WORKSPACE_INVALID: '.$workspace.' is not an existing directory. Pass --workspace with your Laravel project root.';

            return $this->reportFailure($message, ['ready' => false, 'status' => 'error', 'error' => $message]);
        }
        $run = fn (): array => $check->handle($workspace);
        if ($this->option('json')) {
            $result = $run();
            $this->writeJson($result);
            if (! $result['ready']) {
                $failed = array_values(array_filter($result['checks'], fn (array $row): bool => $row['status'] === 'failed'));
                $this->reportJsonFailureLine(isset($failed[0])
                    ? strtoupper($failed[0]['code']).': '.$failed[0]['message']
                    : 'DOCTOR_FAILED: Resolve the failed checks before running a task.');
            }
        } elseif (($tui = $this->tui()) !== null) {
            $tui->banner();
            $result = spin($run, 'Checking local requirements');
            $tui->divider('Checks');
            $tui->rows(array_map(fn (array $row): StatusRow => new StatusRow(
                Status::fromCheck($row['status']),
                $row['name'],
                $row['message'],
                $row['status'] === 'passed' ? '' : $row['code'],
            ), $result['checks']));
            $tui->summary(
                $result['ready'] ? Status::Pass : Status::Fail,
                $result['ready'] ? 'Molly is ready.' : 'Resolve the failed checks before running a task.',
                [$this->tally($result['checks'])],
            );
        } else {
            intro('Check Molly');
            $result = spin($run, 'Checking local requirements');
            table(['Check', 'Status', 'Code', 'Details'], array_map(fn (array $row): array => [$row['name'], $row['status'], $row['code'], $row['message']], $result['checks']));
            outro($result['ready'] ? 'Molly is ready.' : 'Resolve the failed checks before running a task.');
        }

        return $result['ready'] ? self::SUCCESS : self::FAILURE;
    }

    /**
     * Count checks by result, so a check that was not verified never reads as a pass.
     *
     * @param  list<array{status: string}>  $checks
     */
    private function tally(array $checks): string
    {
        $counts = array_count_values(array_column($checks, 'status'));

        return ($counts['passed'] ?? 0).' passed, '.($counts['unknown'] ?? 0).' not verified, '.($counts['failed'] ?? 0).' failed.';
    }
}
