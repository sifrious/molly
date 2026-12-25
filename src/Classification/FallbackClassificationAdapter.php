<?php

namespace Sifrious\Molly\Classification;

use Sifrious\Molly\Inference\InferenceTrace;

final class FallbackClassificationAdapter implements ClassificationAdapter
{
    public function __construct(private JevGate $gate) {}

    public function name(): string
    {
        return 'molly.fallback';
    }

    public function available(): bool
    {
        return true;
    }

    public function classify(array $evidence): ClassificationDecision
    {
        InferenceTrace::notRequested('deterministic_classification');
        $status = $evidence['verification']['status'] ?? null;
        $action = $status === 'passed' ? 'inspect' : 'retry';

        return new ClassificationDecision(
            $this->name(),
            $action,
            null,
            array_values(array_filter([
                isset($evidence['run_id']) ? 'run:'.$evidence['run_id'] : null,
                isset($evidence['verification']['junit']) ? 'junit' : null,
            ])),
            $status === 'passed' ? 'complete_if_required_gates_pass' : 'keep_failed',
            fallbackReason: $this->gate->enabled() && ! $this->gate->ready() ? $this->gate->reason() : null,
        );
    }
}
