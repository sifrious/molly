<?php

namespace Sifrious\Molly\Contracts;

/**
 * The status of a saved task, as molly_tasks.status stores it.
 */
enum TaskStatus: string
{
    case Pending = 'pending';
    case Running = 'running';
    case Completed = 'completed';
    case Failed = 'failed';
    case Stopped = 'stopped';

    /**
     * The status a finished attempt gives its task.
     */
    public static function ofAttempt(bool $stopRequested, ?string $runStatus): self
    {
        return match (true) {
            $stopRequested || $runStatus === self::Stopped->value => self::Stopped,
            $runStatus === self::Completed->value => self::Completed,
            default => self::Failed,
        };
    }

    /**
     * The status words whose task still holds the Orb it was placed on.
     *
     * @return list<string>
     */
    public static function holdingOrb(): array
    {
        return array_column(
            array_filter(
                self::cases(),
                fn (self $case): bool => $case->value !== self::Completed->value
            ),
            'value'
        );
    }
}
