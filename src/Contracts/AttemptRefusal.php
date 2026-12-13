<?php

namespace Sifrious\Molly\Contracts;

/**
 * Why a task may not have another attempt; the value is the code of the refused claim.
 */
enum AttemptRefusal: string
{
    case LimitInvalid = 'ATTEMPT_LIMIT_INVALID';
    case LimitReached = 'ATTEMPT_LIMIT_REACHED';
    case BudgetInvalid = 'REPAIR_BUDGET_INVALID';
    case BudgetExhausted = 'REPAIR_BUDGET_EXHAUSTED';

    /**
     * Null when the task may have another attempt. $used counts its attempts against
     * molly.max_attempts. $failures counts how many times its latest failure has happened, against
     * molly.repair.per_failure.
     */
    public static function of(int $used, mixed $limit, int $failures, mixed $budget): ?self
    {
        return match (true) {
            ! self::inRange($limit) => self::LimitInvalid,
            $used >= $limit => self::LimitReached,
            ! self::inRange($budget) => self::BudgetInvalid,
            $failures >= $budget => self::BudgetExhausted,
            default => null,
        };
    }

    /**
     * How a person corrects the invalid setting, without a full stop, or null when both are valid.
     */
    public function correction(): ?string
    {
        return match ($this) {
            self::LimitInvalid => 'Set molly.max_attempts to an integer from 1 to 10',
            self::BudgetInvalid => 'Set molly.repair.per_failure to an integer from 1 to 10',
            self::LimitReached => null,
            self::BudgetExhausted => null,
        };
    }

    private static function inRange(mixed $setting): bool
    {
        return is_int($setting) && $setting >= 1 && $setting <= 10;
    }
}
