<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Settings\AllowedProviders;
use Throwable;

use function Laravel\Prompts\note;

class MollyProvidersCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:providers {--json : Print JSON only}';

    protected $description = 'Show the model providers MOLLY_PROVIDERS allows in this application';

    public function handle(): int
    {
        try {
            $providers = AllowedProviders::fromConfig();
            $payload = ['status' => 'ok', 'limited' => $providers->restricts(), 'allowed' => $providers->names()];
            if ($this->option('json')) {
                $this->writeJson($payload);
            } else {
                note($payload['limited']
                    ? 'MOLLY_PROVIDERS allows '.implode(', ', $payload['allowed']).'.'
                    : 'MOLLY_PROVIDERS is not set or names every provider, so Molly may use any.');
            }

            return self::SUCCESS;
        } catch (Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['status' => 'error', 'error' => $exception->getMessage()]);
        }
    }
}
