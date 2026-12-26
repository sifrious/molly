<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\ReportCommandsToHub;
use Throwable;

use function Laravel\Prompts\note;

class MollyHubReportCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:hub-report
        {--workspace= : Workspace whose command log to report (default: current app)}
        {--dry-run : Show what would be sent and what would be sealed, and send nothing}
        {--json : Print JSON only}';

    protected $description = 'Send a sealed summary of the command log to the needs-you hub health endpoint now.';

    public function handle(ReportCommandsToHub $action): int
    {
        try {
            $result = $action->handle((string) ($this->option('workspace') ?: base_path()), (bool) $this->option('dry-run'));
            if ($this->option('json')) {
                $this->writeJson($result);
            } elseif ($result['status'] === 'dry_run') {
                $this->writeJson($result, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE);
            } else {
                note("Sent {$result['reported']} to the hub; details sealed for key {$result['key']}.");
            }

            return self::SUCCESS;
        } catch (Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['status' => 'error', 'error' => $exception->getMessage()]);
        }
    }
}
