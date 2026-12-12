<?php

namespace Sifrious\Molly\Actions;

use DateTimeImmutable;
use DateTimeZone;
use Illuminate\Http\Client\Factory as HttpFactory;
use RuntimeException;
use Sifrious\Molly\CommandLog\CommandLog;
use Sifrious\Molly\CommandLog\CommandRecord;
use Sifrious\Molly\CommandLog\SealedEnvelope;
use Throwable;

class ReportCommandsToHub
{
    public const string AGENT = 'molly';

    public function __construct(private CommandLog $log, private HttpFactory $http) {}

    /** @return array<string, mixed> */
    public function handle(string $workspace, bool $dryRun = false): array
    {
        $settings = $this->log->hubSettings();
        if ($settings->publicKey === null) {
            throw new RuntimeException('HUB_KEY_MISSING: there is no health public key, so the details cannot be sealed and nothing was sent. Run `needs-you health-trust nyuhpk1_...` on this Mac.');
        }

        $now = new DateTimeImmutable('now', new DateTimeZone('UTC'));
        $details = $this->details($workspace, $now);
        $body = array_filter([
            'reporter' => (string) config('molly.command_log.hub.reporter', 'molly'),
            'agent' => self::AGENT,
            'model' => config('molly.model'),
            'sent_at' => $details['sent_at'],
            'kind' => 'service',
            'status' => $details['status'],
            'interval_seconds' => $this->interval(),
            'sealed' => SealedEnvelope::seal($settings->publicKey, $details),
        ], fn (mixed $value): bool => $value !== null);

        if ($dryRun) {
            return ['status' => 'dry_run', 'would_send' => $body, 'sealed_details' => $details];
        }

        if (! $settings->canSend()) {
            throw new RuntimeException('HUB_NOT_CONFIGURED: missing '.implode(', ', $settings->missing()).'. Run `needs-you setup --url URL --token TOKEN`.');
        }

        $response = $this->http->withToken((string) $settings->token)
            ->acceptJson()
            ->timeout((int) config('molly.command_log.hub.timeout_seconds', 5))
            ->post($settings->url.'/api/v1/health', $body);
        if (! $response->successful()) {
            throw new RuntimeException('HUB_REFUSED: the hub answered HTTP '.$response->status().'.');
        }

        $this->markReported($workspace, $now);

        return ['status' => 'sent', 'hub_status' => $response->json('status'), 'reported' => $body['status'], 'key' => $body['sealed']['kid']];
    }

    public function afterRecord(string $workspace): void
    {
        if (! config('molly.command_log.hub.send_on_record', true) || ! $this->log->hubSettings()->canSend() || ! $this->due($workspace)) {
            return;
        }

        try {
            $this->handle($workspace);
        } catch (Throwable) {
            $this->markReported($workspace, new DateTimeImmutable('now', new DateTimeZone('UTC')));
        }
    }

    /** @return array<string, mixed> */
    private function details(string $workspace, DateTimeImmutable $now): array
    {
        $records = $this->log->records($workspace);
        $chain = $this->log->verify($workspace);
        $last = $records === [] ? null : $records[array_key_last($records)];
        $hourAgo = $now->modify('-1 hour')->format(DATE_ATOM);
        $failedLastHour = count(array_filter($records, fn (CommandRecord $record): bool => $record->result === CommandRecord::RESULT_FAILED && $record->sentAt >= $hourAgo));
        $tail = (int) config('molly.command_log.hub.recent_commands', 20);

        return [
            'reporter' => (string) config('molly.command_log.hub.reporter', 'molly'),
            'agent' => self::AGENT,
            'sent_at' => $now->format('Y-m-d\TH:i:sP'),
            'status' => ($last?->result === CommandRecord::RESULT_FAILED || ! $chain['intact']) ? 'warn' : 'ok',
            'summary' => $last === null
                ? 'No commands recorded yet.'
                : sprintf('%d commands; last %s %s at %s; %d failed in the last hour', count($records), $last->command, $last->result, $last->sentAt, $failedLastHour),
            'metrics' => [
                'commands_total' => count($records),
                'failed_last_hour' => $failedLastHour,
                'last_sequence' => $last?->sequence,
                'chain_intact' => $chain['intact'],
            ],
            'commands' => array_map(fn (CommandRecord $record): array => $record->withoutSealed(), array_slice($records, -max($tail, 0))),
        ];
    }

    private function due(string $workspace): bool
    {
        $marker = $this->marker($workspace);

        return ! is_file($marker) || time() - (int) filemtime($marker) >= $this->interval();
    }

    private function markReported(string $workspace, DateTimeImmutable $at): void
    {
        touch($this->marker($workspace), $at->getTimestamp());
    }

    private function marker(string $workspace): string
    {
        return $this->log->directory($workspace).'/.last-hub-report';
    }

    private function interval(): int
    {
        return max(60, (int) config('molly.command_log.hub.interval_seconds', 300));
    }
}
