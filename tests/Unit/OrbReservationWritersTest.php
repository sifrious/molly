<?php

/*
 * Whether an Orb is held is worked out from its reservation and from the task's attempt number and
 * status. That holds only while the attempt number moves with a claim and nothing else, and while no
 * path that ends an attempt tries to free an Orb itself.
 */

require_once __DIR__.'/../Support/SourceCode.php';

it('raises the attempt number in a claim and lowers it only when a claim is given back', function (): void {
    // Every place that gives the column a value. The cast in the Task model is no value.
    expect(mollySourceMatches('/\'attempt_number\' => (?!\'integer\')[^,\]]+/'))->toBe(['AgentBus/LocalAgentBus.php' => ['\'attempt_number\' => $task->attempt_number + 1']])
        ->and(mollySourceMatches('/->attempt_number\s*(?:=(?!=|>)|\+\+|--|[-+]=)[^;]*;|(?:in|de)crement(?:Each|Quietly)?\([^;]*attempt_number[^;]*;/'))->toBe([])
        // A refused start keeps the claim columns from before the claim and gives them to the Release transition, which it alone uses.
        ->and(array_keys(mollySourceMatches('/CLAIM_COLUMNS = \[[^\]]*\'attempt_number\'/')))->toBe(['Actions/StartTask.php'])
        ->and(mollyMethodsMatching('/->only\(self::CLAIM_COLUMNS\)/'))->toBe(['Actions/StartTask.php' => ['handle']])
        ->and(mollyMethodsMatching('/handle\([^;]*TaskTransition::Release\b/'))->toBe(['Actions/StartTask.php' => ['endWithoutResult']]);
});

it('takes a reservation back only where its attempt has not begun', function (): void {
    // Not where an attempt ends: StartTask::finishRun and settle, StopTask::settleInterrupted, and LocalAgentBus::recover.
    expect(mollyMethodsMatching('/(?:Orb::|\$this->)withdraw\(/'))->toBe([
        'Actions/QueueTask.php' => ['request'],
        'Actions/StartTask.php' => ['handle', 'claim', 'endWithoutResult', 'withdraw'],
        'Actions/StopTask.php' => ['handle'],
        'Execution/LocalOrbProvider.php' => ['revoke'],
    ]);
});

it('writes the reservation of an Orb in one place and clears it in one place', function (): void {
    expect(mollyMethodsMatching('/\'(?:current_task_id|reserved_attempt|reserved_at|reserved_prompt_sha256)\' => (?!\'(?:integer|datetime)\'|\$orb->)/'))->toBe([
        'Execution/LocalOrbProvider.php' => ['takeReservation'],
        'Models/Orb.php' => ['withdraw'],
    ]);
});
