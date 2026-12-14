<?php

use Sifrious\Molly\Mcp\MollyTask;

it('keeps MollyTask schema and validation operations in sync from one list', function () {
    $reflection = new ReflectionClass(MollyTask::class);
    $operations = $reflection->getConstant('OPERATIONS');
    expect($operations)->toBeArray()->not->toBeEmpty()
        ->and($operations)->toBe(array_values(array_unique($operations)));

    $source = file_get_contents(dirname(__DIR__, 3).'/src/Mcp/MollyTask.php');
    expect($source)->toContain("'in:'.implode(',', self::OPERATIONS)")
        ->and($source)->toContain('->enum(self::OPERATIONS)')
        ->and($source)->not->toContain("'in:list,show,create");

    foreach ($operations as $operation) {
        expect($source)->toContain("'".$operation."'");
    }
});
