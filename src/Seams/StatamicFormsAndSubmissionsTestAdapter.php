<?php

namespace Sifrious\Molly\Seams;

final class StatamicFormsAndSubmissionsTestAdapter implements TestAdapter
{
    public function renderCase(array $case, bool $baseline = false): string
    {
        $name = var_export('seam '.$case['id'].': '.$case['description'], true);

        if ($baseline) {
            return "it({$name}, function () {\n    // Baseline: assert the current behavior before the fix.\n    // Submit through the real form endpoint and assert the stored allowed data.\n});";
        }

        return "it({$name}, function () {\n    // Submit through the real form endpoint and assert the stored allowed data.\n    // Fake mail only when verifying submission; test mail separately.\n    // Isolate content directories.\n});";
    }
}
