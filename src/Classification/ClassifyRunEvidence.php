<?php

namespace Sifrious\Molly\Classification;

use Sifrious\Molly\Verification\VerificationState;

final class ClassifyRunEvidence
{
    public function __construct(private ResolveClassificationAdapter $resolve) {}

    /**
     * @param  array<string, mixed>  $evidence
     */
    public function handle(array $evidence): ClassificationDecision
    {
        $decision = $this->resolve->handle()->classify($evidence);
        $state = VerificationState::fromObserved($evidence['verification']['status'] ?? null);
        if ($state === VerificationState::Fail) {
            $decision = new ClassificationDecision(
                $decision->adapter,
                $decision->action,
                $decision->confidence,
                $decision->evidenceRefs,
                'keep_failed',
            );
        }

        return $decision;
    }
}
