<?php

namespace Sifrious\Molly\Seams;

final class StatamicBlueprintsAndValidationTestAdapter implements TestAdapter
{
    public function renderCase(array $case, bool $baseline = false): string
    {
        $name = var_export('seam '.$case['id'].': '.$case['description'], true);
        $blueprint = var_export($case['blueprint'], true);
        $field = var_export($case['field'], true);
        $expected = $case[$baseline ? 'before' : 'expected'];
        $valid = var_export($expected['valid'], true);
        $message = var_export($expected['message'], true);

        return "it({$name}, function () {\n    \$blueprint = \\Statamic\\Facades\\Blueprint::find({$blueprint});\n    expect(\$blueprint)->not->toBeNull();\n    \$field = \$blueprint->field({$field});\n    expect(\$field)->not->toBeNull();\n    expect(\$field->isValid())->toBe({$valid});\n    expect(\$field->validationMessage())->toBe({$message});\n});";
    }
}
