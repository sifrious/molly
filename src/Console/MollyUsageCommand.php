<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\GetProviderUsage;
use Throwable;

use function Laravel\Prompts\note;
use function Laravel\Prompts\table;

class MollyUsageCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:usage
        {--cached : Show the last saved snapshot instead of measuring again}
        {--json : Print JSON only}';

    protected $description = 'Show each coding agent and model provider: plan, quota, reset time, recent usage, cost class, availability, and which one Molly would use next. Reads only.';

    public function handle(GetProviderUsage $action): int
    {
        try {
            $payload = ['status' => 'ok', ...$action->handle((bool) $this->option('cached'))];
            if ($this->option('json')) {
                $this->writeJson($payload);

                return self::SUCCESS;
            }

            table(
                ['Provider', 'Cost', 'Availability', 'Used', 'Remaining', 'Resets', 'Freshness', 'Route'],
                array_map(fn (array $record): array => [
                    $record['label'],
                    $record['cost_class'],
                    $record['availability'],
                    self::amount($record['used'], $record['unit']),
                    self::amount($record['remaining'], $record['unit']),
                    $record['resets_at'] ?? '',
                    $record['freshness'],
                    $record['routing']['eligible'] ? '#'.$record['routing']['rank'] : 'no',
                ], $payload['providers']),
            );
            note('Next: '.($payload['recommendation']['next'] ?? 'none').'. '.$payload['recommendation']['reason']);

            return self::SUCCESS;
        } catch (Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['status' => 'error', 'error' => $exception->getMessage()]);
        }
    }

    private static function amount(mixed $value, mixed $unit): string
    {
        if (! is_int($value) && ! is_float($value)) {
            return '';
        }

        return match ($unit) {
            'bytes_memory' => sprintf('%.1f GB', $value / 1_000_000_000),
            'output_tokens' => number_format($value).' output tokens',
            default => (string) $value,
        };
    }
}
