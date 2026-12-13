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
     * Decide from the saved attempts and two settings whether another attempt is allowed; null means another attempt is allowed.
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
     * How a person corrects the refused setting, or null when the setting is fine.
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
