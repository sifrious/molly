<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\ReportTicketPasses;
use Sifrious\Molly\Models\TicketPass;
use Sifrious\Molly\NeedsYou\HubSettings;
use Throwable;

use function Laravel\Prompts\info;
use function Laravel\Prompts\note;
use function Laravel\Prompts\warning;

class MollyTicketPassesCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:ticket-passes {--json : Print JSON only}';

    protected $description = 'Send the ticket passes the hub has not accepted yet';

    public function handle(ReportTicketPasses $passes): int
    {
        try {
            $enabled = HubSettings::load()->enabled();
            $counts = $passes->handle(onlyDue: false);
            $waiting = TicketPass::where('state', TicketPass::PENDING)->count();
            $result = ['enabled' => $enabled, ...$counts, 'waiting' => $waiting];

            if ($this->option('json')) {
                $this->writeJson($result);
            } elseif (! $enabled) {
                warning('Ticket passes are off. Set url and token in '.config('molly.hub.settings').', or set MOLLY_HUB_URL and MOLLY_HUB_TOKEN.');
            } else {
                info('Sent '.$counts['sent'].', refused '.$counts['refused'].'.');
                note($waiting === 0 ? 'No pass is waiting.' : $waiting.' pass'.($waiting === 1 ? ' is' : 'es are').' waiting for the hub. The log says why.');
            }

            return $counts['kept'] === 0 ? self::SUCCESS : self::FAILURE;
        } catch (Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['status' => 'error', 'error' => $exception->getMessage()]);
        }
    }
}
