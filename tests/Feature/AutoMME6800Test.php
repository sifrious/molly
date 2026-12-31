<?php

use Sifrious\Molly\Seams\InstructionPacks;

test('Statamic Blueprints and validation seam ships a complete bundled instruction pack', function () {
    $packs = app(InstructionPacks::class);
    $ids = array_column($packs->bundledManifests(), 'id');

    expect($ids)->toContain('statamic-cms/statamic-blueprints-and-validation');
});

test('Statamic Blueprints and validation adapter implements the sibling adapter contract', function () {
    $path = dirname(__DIR__, 2).'/'.'src/Seams/StatamicBlueprintsAndValidationTestAdapter.php';
    expect(is_file($path))->toBeTrue('The adapter file must exist: '.$path);
    require_once $path;
    $class = 'Sifrious\\Molly\\Seams\\StatamicBlueprintsAndValidationTestAdapter';
    expect(class_exists($class))->toBeTrue();
    foreach (['Sifrious\\Molly\\Seams\\TestAdapter'] as $interface) {
        expect(is_subclass_of($class, $interface))->toBeTrue();
    }
    $reflection = new ReflectionClass($class);
    foreach (['renderCase'] as $method) {
        expect($reflection->hasMethod($method))->toBeTrue();
        expect($reflection->getMethod($method)->isPublic())->toBeTrue();
        expect($reflection->getMethod($method)->isAbstract())->toBeFalse();
    }
});

test('Statamic Blueprints and validation adapter renders deterministic candidate and baseline tests', function () {
    $root = dirname(__DIR__, 2);
    $adapterPath = $root.'/'.'src/Seams/StatamicBlueprintsAndValidationTestAdapter.php';
    $schemaPath = $root.'/'.'resources/seams/packs/statamic-cms/statamic-blueprints-and-validation/input.schema.json';
    expect(is_file($adapterPath))->toBeTrue('The adapter file must exist.');
    expect(is_file($schemaPath))->toBeTrue('The pack input schema must exist.');
    require_once $adapterPath;
    $class = 'Sifrious\\Molly\\Seams\\StatamicBlueprintsAndValidationTestAdapter';
    expect(class_exists($class))->toBeTrue();

    $schema = json_decode(file_get_contents($schemaPath), true);
    expect($schema)->toBeArray();
    $make = function ($node, string $key = '', int $depth = 0) use (&$make, $schema) {
        if ($depth > 20) {
            return [];
        }
        if ($node === true || ! is_array($node)) {
            return [];
        }
        if (isset($node['$ref']) && is_string($node['$ref']) && str_starts_with($node['$ref'], '#/')) {
            $target = $schema;
            foreach (explode('/', substr($node['$ref'], 2)) as $part) {
                $part = str_replace(['~1', '~0'], ['/', '~'], $part);
                $target = $target[$part] ?? [];
            }

            return $make($target, $key, $depth + 1);
        }
        if (array_key_exists('const', $node)) {
            return $node['const'];
        }
        if (! empty($node['enum'])) {
            return $node['enum'][0];
        }
        if (array_key_exists('default', $node)) {
            return $node['default'];
        }
        if (! empty($node['examples']) && is_array($node['examples'])) {
            return $node['examples'][0];
        }
        foreach (['allOf', 'anyOf', 'oneOf'] as $union) {
            if (! empty($node[$union])) {
                if ($union === 'allOf') {
                    $merged = [];
                    foreach ($node[$union] as $part) {
                        $value = $make($part, $key, $depth + 1);
                        if (is_array($value)) {
                            $merged = array_replace_recursive($merged, $value);
                        }
                    }
                    if (! empty($node['properties'])) {
                        $copy = $node;
                        unset($copy[$union]);
                        $merged = array_replace_recursive($merged, (array) $make($copy, $key, $depth + 1));
                    }

                    return $merged;
                }

                return $make($node[$union][0], $key, $depth + 1);
            }
        }
        $type = $node['type'] ?? null;
        if (is_array($type)) {
            $nonNull = array_values(array_filter($type, fn ($t) => $t !== 'null'));
            $type = $nonNull[0] ?? 'null';
        }
        if ($type === null && isset($node['properties'])) {
            $type = 'object';
        }
        switch ($type) {
            case 'object':
                $value = [];
                foreach (($node['properties'] ?? []) as $property => $definition) {
                    $value[$property] = $make($definition, (string) $property, $depth + 1);
                }

                return $value;
            case 'array':
                $values = [];
                $count = max(0, (int) ($node['minItems'] ?? 0));
                if ($count === 0 && (! isset($node['maxItems']) || $node['maxItems'] > 0)) {
                    $count = 1;
                }
                for ($i = 0; $i < $count; $i++) {
                    $values[] = $make($node['items'] ?? ['type' => 'string'], $key, $depth + 1);
                }

                return $values;
            case 'integer':
                return (int) max($node['minimum'] ?? 1, isset($node['exclusiveMinimum']) ? $node['exclusiveMinimum'] + 1 : ($node['minimum'] ?? 1));
            case 'number':
                return (float) ($node['minimum'] ?? 1);
            case 'boolean':
                return true;
            case 'null':
                return null;
            default:
                if (($node['format'] ?? '') === 'date-time') {
                    return '2026-01-01T00:00:00+00:00';
                }
                if (($node['format'] ?? '') === 'date') {
                    return '2026-01-01';
                }
                if (($node['format'] ?? '') === 'uri' || ($node['format'] ?? '') === 'url') {
                    return 'https://example.test/seam';
                }

                return $key === 'id' ? 'catalogue-behavior-case' : 'sample '.str_replace('_', ' ', $key);
        }
    };

    $node = $schema;
    foreach ([['properties', 'cases'], ['items']] as $path) {
        foreach ($path as $part) {
            if (is_array($node) && isset($node['$ref'])) {
                $target = $schema;
                foreach (explode('/', substr($node['$ref'], 2)) as $ref) {
                    $target = $target[$ref] ?? [];
                }
                $node = $target;
            }
            $node = $node[$part] ?? [];
        }
    }
    $case = $make($node, 'case');
    expect($case)->toBeArray();
    $case['id'] = 'catalogue-behavior-case';
    $case['description'] = 'Distinct catalogue behavior description';

    $adapter = app($class);
    $rendered = $adapter->renderCase($case);
    expect($rendered)->toBeString()->not->toBe('');
    expect($rendered)->toContain($case['id']);
    expect($rendered)->toContain($case['description']);
    expect((bool) preg_match('/\b(?:it|test)\s*\(/', $rendered))->toBeTrue();
    expect($adapter->renderCase($case))->toBe($rendered);

    $baseline = $adapter->renderCase($case, true);
    expect($baseline)->toBeString()->not->toBe('');
    expect($baseline)->toContain($case['id']);
    expect($baseline)->toContain($case['description']);
});
