<?php

namespace Sifrious\Molly\Usage;

use DateTimeImmutable;
use DateTimeInterface;
use DateTimeZone;

/**
 * One coding agent or model provider as Molly last observed it: its plan, quota, reset
 * time, recent usage, cost class and availability.
 *
 * Every record says where its numbers came from (`source`), when Molly read them
 * (`observed_at`), how old the newest underlying data point is (`data_as_of`), and
 * whether a number was measured or estimated (`confidence`). A number Molly cannot read
 * stays null. Records never hold credentials or absolute local paths.
 */
final class ProviderUsage
{
    public const SCHEMA = 'molly.provider-usage/1';

    public const COST_LOCAL = 'local';

    public const COST_SUBSCRIPTION = 'subscription';

    public const COST_METERED = 'metered';

    public const AVAILABLE = 'available';

    public const BUSY = 'busy';

    public const EXHAUSTED = 'exhausted';

    public const UNAVAILABLE = 'unavailable';

    public const NOT_CONFIGURED = 'not_configured';

    public const DISABLED_BY_POLICY = 'disabled_by_policy';

    /** Records observed this recently read as live. */
    public const LIVE_SECONDS = 300;

    /** Records older than live but observed this recently read as recent; older ones are stale. */
    public const RECENT_SECONDS = 3600;

    /**
     * @param  array<string, mixed>  $recent  Usage totals per window, such as `last_5h` and `last_7d`.
     * @param  list<string>  $notes
     * @param  array<string, mixed>  $details
     */
    public function __construct(
        public readonly string $provider,
        public readonly string $label,
        public readonly string $costClass,
        public readonly string $availability,
        public readonly string $source,
        public readonly DateTimeImmutable $observedAt,
        public readonly ?string $plan = null,
        public readonly ?string $unit = null,
        public readonly int|float|null $used = null,
        public readonly int|float|null $remaining = null,
        public readonly int|float|null $limit = null,
        public readonly ?DateTimeImmutable $resetsAt = null,
        public readonly ?DateTimeImmutable $dataAsOf = null,
        public readonly string $confidence = 'measured',
        public readonly array $recent = [],
        public readonly array $notes = [],
        public readonly array $details = [],
    ) {}

    public static function now(): DateTimeImmutable
    {
        return new DateTimeImmutable('now', new DateTimeZone('UTC'));
    }

    public static function iso(?DateTimeInterface $time): ?string
    {
        return $time === null
            ? null
            : DateTimeImmutable::createFromInterface($time)->setTimezone(new DateTimeZone('UTC'))->format('Y-m-d\TH:i:s\Z');
    }

    public static function parse(mixed $time): ?DateTimeImmutable
    {
        if (! is_string($time) || $time === '') {
            return null;
        }

        try {
            return (new DateTimeImmutable($time))->setTimezone(new DateTimeZone('UTC'));
        } catch (\Exception) {
            return null;
        }
    }

    /** `live`, `recent`, `stale`, or `unknown` when the observation time is missing. */
    public static function freshness(?DateTimeImmutable $observedAt, DateTimeImmutable $now): string
    {
        if ($observedAt === null) {
            return 'unknown';
        }

        $age = $now->getTimestamp() - $observedAt->getTimestamp();

        return match (true) {
            $age <= self::LIVE_SECONDS => 'live',
            $age <= self::RECENT_SECONDS => 'recent',
            default => 'stale',
        };
    }

    /** @return array<string, mixed> */
    public function toArray(DateTimeImmutable $now): array
    {
        return [
            'provider' => $this->provider,
            'label' => $this->label,
            'plan' => $this->plan,
            'cost_class' => $this->costClass,
            'availability' => $this->availability,
            'unit' => $this->unit,
            'used' => $this->used,
            'remaining' => $this->remaining,
            'limit' => $this->limit,
            'resets_at' => self::iso($this->resetsAt),
            'recent' => $this->recent === [] ? (object) [] : $this->recent,
            'source' => $this->source,
            'confidence' => $this->confidence,
            'observed_at' => self::iso($this->observedAt),
            'data_as_of' => self::iso($this->dataAsOf),
            'freshness' => self::freshness($this->observedAt, $now),
            'notes' => $this->notes,
            'details' => $this->details === [] ? (object) [] : $this->details,
        ];
    }
}
