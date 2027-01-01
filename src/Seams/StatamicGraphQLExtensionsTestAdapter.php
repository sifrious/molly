<?php

namespace Sifrious\Molly\Seams;

final class StatamicGraphQLExtensionsTestAdapter implements TestAdapter
{
    public function renderCase(array $case, bool $baseline = false): string
    {
        $name = var_export('seam '.$case['id'].': '.$case['description'], true);
        $query = var_export($case['query'], true);
        $arguments = var_export($case['arguments'], true);
        $expected = $case[$baseline ? 'before' : 'expected'];
        $output = var_export($expected['output'], true);
        $error = var_export($expected['error'], true);

        return "it({$name}, function () {\n    \$result = app('statamic.graphql')->execute({$query}, {$arguments});\n    expect(\$result['output'])->toBe({$output});\n    expect(\$result['error'])->toBe({$error});\n});";
    }
}
