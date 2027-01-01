<?php

namespace Sifrious\Molly\Seams;

final class StatamicSearchIndexesTestAdapter implements TestAdapter
{
    public function renderCase(array $case, bool $baseline = false): string
    {
        $name = var_export('seam '.$case['id'].': '.$case['description'], true);
        $fixture = var_export($case['fixture_id'], true);
        $operation = var_export($case['operation'], true);
        $expected = $case[$baseline ? 'before' : 'expected'];
        $results = var_export($expected['results'], true);

        return "it({$name}, function () {\n    // fixture: {$fixture}\n    // operation: {$operation}\n    \$index = Search::index({$fixture});\n    expect(\$index)->not->toBeNull();\n    expect(\$index->results())->toBe({$results});\n});";
    }
}
