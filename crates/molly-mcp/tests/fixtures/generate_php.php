<?php

// Regenerates tests/fixtures/php-tools.json from the PHP tool classes.
// Run from the Molly repository root after `composer install`:
//   php crates/molly-mcp/tests/fixtures/generate_php.php > crates/molly-mcp/tests/fixtures/php-tools.json
require __DIR__.'/../../../../vendor/autoload.php';

$flags = JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE;
$out = ['generated_from' => 'Laravel\\Mcp\\Server\\Tool::toArray on src/Mcp/*.php', 'tools' => []];
foreach (['guide' => 'MollyGuide', 'connections' => 'MollyConnections', 'knowledge' => 'MollyKnowledge', 'plan' => 'MollyPlan', 'verify' => 'MollyVerify'] as $key => $class) {
    $tool = (new ReflectionClass('Sifrious\\Molly\\Mcp\\'.$class))->newInstanceWithoutConstructor();
    $array = $tool->toArray();
    $out['tools'][$key] = [
        'name' => $array['name'],
        'description' => $array['description'],
        'annotations' => $array['annotations'],
        'input_schema' => json_encode($array['inputSchema'], $flags),
    ];
}
echo json_encode($out, JSON_PRETTY_PRINT | $flags), "\n";
