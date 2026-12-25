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
                adapter: $decision->adapter,
                action: $decision->action,
                confidence: $decision->confidence,
                evidenceRefs: $decision->evidenceRefs,
                deterministicFollowUp: 'keep_failed',
                provider: $decision->provider,
                model: $decision->model,
                laravelAiVersion: $decision->laravelAiVersion,
                question: $decision->question,
                result: $decision->result,
                probability: $decision->probability,
                threshold: $decision->threshold,
                fallbackReason: $decision->fallbackReason,
                provenanceStatus: $decision->provenanceStatus,
            );
        }

        return $decision;
    }
}
