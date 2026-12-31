<?php

namespace Sifrious\Molly\Seams;

final class TimeTestAdapter implements TestAdapter
{
    public function renderCase(array $case, bool $baseline = false): string
    {
        $name = var_export('seam '.$case['id'].': '.$case['description'], true);
        $freeze = var_export($case['freeze'] ?? null, true);
        $travel = var_export($case['travel'] ?? null, true);
        $expected = $case[$baseline ? 'before' : 'expected'];
        $assertion = $expected['assertion'] ?? null;
        $value = var_export($expected['value'] ?? null, true);

        $lines = ["it({$name}, function () {"];
        if ($case['freeze'] ?? null) {
            $lines[] = "    \$this->freezeTime({$freeze});";
        }
        if ($case['travel'] ?? null) {
            $lines[] = "    \$this->travelTo({$travel});";
        }
        if ($assertion) {
            $lines[] = "    expect({$assertion})->toBe({$value});";
        }
        $lines[] = '});';

        $restore = '';
        if ($case['freeze'] ?? null || $case['travel'] ?? null) {
            $restore = "\n\nafterEach(function () {\n    \$this->travelBack();\n});";
        }

        return implode("\n", $lines).$restore;
    }
}
