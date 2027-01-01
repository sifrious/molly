<?php

namespace Sifrious\Molly\Loop\Handoff;

use BackedEnum;
use Illuminate\Support\Str;
use ReflectionClass;
use ReflectionNamedType;
use ReflectionParameter;

/**
 * Builds the PHP mirror of a step document from decoded JSON, and prints it back.
 *
 * A class names its schema in one of three ways. A step input or output has a SCHEMA constant
 * with its file name. A variant of a tagged union has a VARIANT constant and is checked against
 * that alternative of the union. Any other class is checked against the `$defs` entry of its
 * short name, or of its DEFINITION constant when PHP cannot use the Rust name, as for `Case`.
 */
final class Mirror
{
    /**
     * Check the data against the schema of the class, then build the object.
     *
     * @template T of object
     *
     * @param  class-string<T>  $class
     * @return T
     *
     * @throws HandoffRejected with every field that the schema refuses
     */
    public static function read(string $class, mixed $data): object
    {
        $errors = SchemaCheck::against(self::schema($class), $data);
        if ($errors !== []) {
            throw new HandoffRejected($errors);
        }

        return self::build($class, $data);
    }

    /**
     * The checked-in schema that a class mirrors, with its `$defs`.
     *
     * @param  class-string  $class
     * @return array<string, mixed>
     */
    public static function schema(string $class): array
    {
        if (defined($class.'::SCHEMA')) {
            return StepSchemas::file(constant($class.'::SCHEMA'));
        }
        $union = self::union($class);
        if ($union === null) {
            return StepSchemas::definition(self::definition($class));
        }
        $definitions = StepSchemas::definitions();
        $alternatives = array_filter(
            $definitions[self::definition($union)]['oneOf'],
            fn (array $alternative): bool => $alternative['properties'][$union::TAG]['const'] === $class::VARIANT,
        );

        return [...reset($alternatives), '$defs' => $definitions];
    }

    /**
     * The name of the Rust type under `$defs`.
     *
     * @param  class-string  $class
     */
    public static function definition(string $class): string
    {
        return defined($class.'::DEFINITION') ? constant($class.'::DEFINITION') : (new ReflectionClass($class))->getShortName();
    }

    /**
     * The tagged-union interface of a variant class, or null for any other class.
     *
     * @param  class-string  $class
     * @return class-string|null
     */
    public static function union(string $class): ?string
    {
        if (! defined($class.'::VARIANT')) {
            return null;
        }
        $unions = array_filter(class_implements($class), fn (string $interface): bool => defined($interface.'::TAG'));

        return reset($unions) ?: null;
    }

    /**
     * Build the object from data that its schema accepted.
     *
     * @template T of object
     *
     * @param  class-string<T>  $class
     * @return T
     */
    public static function build(string $class, mixed $data): object
    {
        $fields = (array) $data;
        if (interface_exists($class)) {
            return self::build($class::VARIANTS[$fields[$class::TAG]], $fields);
        }
        $reflection = new ReflectionClass($class);
        $arguments = [];
        foreach ($reflection->getConstructor()?->getParameters() ?? [] as $parameter) {
            $key = Str::snake($parameter->getName());
            if (array_key_exists($key, $fields)) {
                $arguments[$parameter->getName()] = self::import($parameter, $fields[$key]);
            }
        }

        return $reflection->newInstanceArgs($arguments);
    }

    /**
     * The JSON object of a mirror, with the fields in the order of the Rust struct. A variant
     * starts with its tag, as serde writes it.
     *
     * @return array<string, mixed>
     */
    public static function export(object $mirror): array
    {
        $union = self::union($mirror::class);
        $fields = $union === null ? [] : [$union::TAG => $mirror::VARIANT];
        foreach ((new ReflectionClass($mirror))->getConstructor()?->getParameters() ?? [] as $parameter) {
            $value = $mirror->{$parameter->getName()};
            if ($value === null && $parameter->getAttributes(OmitWhenNull::class) !== []) {
                continue;
            }
            $fields[Str::snake($parameter->getName())] = self::exportValue($value, $parameter->getAttributes(MapOf::class) !== []);
        }

        return $fields;
    }

    /** One value as JSON data. A map with no names, empty or not, is an object so it prints as `{}`. */
    public static function exportValue(mixed $value, bool $map = false): mixed
    {
        return match (true) {
            $value instanceof BackedEnum => $value->value,
            is_object($value) => self::export($value),
            is_array($value) && $map && array_is_list($value) => (object) array_map(self::exportValue(...), $value),
            is_array($value) => array_map(self::exportValue(...), $value),
            default => $value,
        };
    }

    private static function import(ReflectionParameter $parameter, mixed $value): mixed
    {
        $type = $parameter->getType();
        $name = $type instanceof ReflectionNamedType ? $type->getName() : 'mixed';
        if ($value === null || $name !== 'array') {
            return self::convert($name, $value);
        }
        $list = $parameter->getAttributes(ListOf::class)[0] ?? null;
        $map = $parameter->getAttributes(MapOf::class)[0] ?? null;
        $items = (array) $value;
        $itemType = ($list ?? $map)?->newInstance()->type;
        if ($itemType !== null) {
            $items = array_map(fn (mixed $item): mixed => self::convert($itemType, $item), $items);
        }

        return $list === null ? $items : array_values($items);
    }

    private static function convert(string $type, mixed $value): mixed
    {
        return match (true) {
            $value === null, in_array($type, ['string', 'int', 'bool', 'mixed'], true) => $value,
            is_subclass_of($type, BackedEnum::class) => $type::from($value),
            default => self::build($type, $value),
        };
    }
}
