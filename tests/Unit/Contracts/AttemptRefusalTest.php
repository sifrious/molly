<?php

use Sifrious\Molly\Contracts\AttemptRefusal;
use Sifrious\Molly\Models\Task;

/*
 * AttemptRefusal::of() is the one rule for another attempt. The claim refuses by it, molly:advice
 * explains it, and Task::authoringNextStep() picks the next step with it. ReadTaskAttempts asks it.
 */

require_once __DIR__.'/../../Support/SourceCode.php';

it('decides whether a task may have another attempt', function (int $used, mixed $limit, int $failures, mixed $budget, ?string $code): void {
    expect(AttemptRefusal::of($used, $limit, $failures, $budget)?->value)->toBe($code);
})->with([
    'no attempt yet' => [0, 3, 0, 3, null],
    'one attempt below the limit' => [2, 3, 0, 3, null],
    'one failure below the budget' => [5, 10, 2, 3, null],
    'the smallest settings' => [0, 1, 0, 1, null],
    'the largest settings' => [9, 10, 9, 10, null],
    'the limit is used' => [3, 3, 0, 3, 'ATTEMPT_LIMIT_REACHED'],
    'more than the limit' => [4, 3, 0, 3, 'ATTEMPT_LIMIT_REACHED'],
    'the budget is used' => [3, 10, 3, 3, 'REPAIR_BUDGET_EXHAUSTED'],
    'more than the budget' => [4, 10, 4, 3, 'REPAIR_BUDGET_EXHAUSTED'],
    'a limit of zero' => [0, 0, 0, 3, 'ATTEMPT_LIMIT_INVALID'],
    'a limit above ten' => [0, 11, 0, 3, 'ATTEMPT_LIMIT_INVALID'],
    'a limit as text' => [0, '3', 0, 3, 'ATTEMPT_LIMIT_INVALID'],
    'no limit' => [0, null, 0, 3, 'ATTEMPT_LIMIT_INVALID'],
    'a budget of zero' => [0, 3, 0, 0, 'REPAIR_BUDGET_INVALID'],
    'a budget above ten' => [0, 3, 0, 11, 'REPAIR_BUDGET_INVALID'],
    'a budget as text' => [0, 3, 0, '3', 'REPAIR_BUDGET_INVALID'],
    'no budget' => [0, 3, 0, null, 'REPAIR_BUDGET_INVALID'],
    'the invalid limit comes first' => [9, 0, 9, 0, 'ATTEMPT_LIMIT_INVALID'],
    'the limit comes before the budget setting' => [3, 3, 3, 0, 'ATTEMPT_LIMIT_REACHED'],
    'the limit comes before the budget' => [3, 3, 3, 3, 'ATTEMPT_LIMIT_REACHED'],
]);

it('says how to correct an invalid setting', function (): void {
    expect(array_map(fn (AttemptRefusal $refusal): ?string => $refusal->correction(), AttemptRefusal::cases()))->toBe([
        'Set molly.max_attempts to an integer from 1 to 10',
        null,
        'Set molly.repair.per_failure to an integer from 1 to 10',
        null,
    ]);
});

// SeamProgress compares the verification requests of one seam step with their own limit, molly-seams.max_step_attempts.
it('is the only place that compares an attempt or a failure with its limit', function (): void {
    expect(mollySourceMatches('/(?:attemptsUsed\(\)|\[\'failures\'\]|\$count|\$used|\$failures) [<>]=? \$(?:limit|budget)/'))->toBe([
        'Contracts/AttemptRefusal.php' => ['$used >= $limit', '$failures >= $budget'],
        'Seams/SeamProgress.php' => ['$used >= $limit'],
    ])
        ->and(array_keys(mollySourceMatches('/Set molly\.(?:max_attempts|repair\.per_failure) to/')))->toBe(['Contracts/AttemptRefusal.php']);
});

it('is asked in one place, which reads the settings and the attempts', function (): void {
    expect(mollyMethodsMatching('/AttemptRefusal::of\(/'))->toBe(['Actions/ReadTaskAttempts.php' => ['handle']])
        ->and(mollyMethodsMatching('/[\'"]molly\.repair(?:\.per_failure)?[\'"]/'))->toBe(['Actions/ReadTaskAttempts.php' => ['handle']]);
});

// The method of the task needs the refusal. Everything else asks ReadTaskAttempts, which knows when to read it.
it('gives the next step of a task its refusal in one place', function (): void {
    expect(mollySourceMatches('/(?<!attempts)(?:->|::)authoringNextStep\(/'))->toBe(['Actions/ReadTaskAttempts.php' => ['->authoringNextStep(']])
        ->and((new ReflectionMethod(Task::class, 'authoringNextStep'))->getNumberOfRequiredParameters())->toBe(2);
});
