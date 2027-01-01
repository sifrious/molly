<?php

namespace Sifrious\Molly\Loop\Handoff;

use stdClass;

/**
 * Checks a step document against the checked-in JSON Schema that Rust derives from its type,
 * field by field, and lists every field that the schema refuses.
 *
 * This is the walk of `crates/molly-loop/src/handoff/check.rs` with the same order, rules and
 * messages, so PHP and Rust refuse a document with the same FieldError list.
 * crates/molly-loop/tests/fixtures/handoff-refusals.json holds the cases that both check.
 *
 * One difference comes from PHP: `json_decode($json, true)` reads `{}` and `[]` as the same
 * empty array, so an empty array passes where the schema wants an object and where it wants a
 * list. Rust refuses `[]` for an object.
 */
final class SchemaCheck
{
    private const UINT32_MAX = 4294967295;

    private const UINT64_MAX = '18446744073709551615';

    /** @param  array<string, mixed>  $defs */
    private function __construct(private readonly array $defs) {}

    /**
     * Every field of the document that the schema refuses. A `schema_version` that this build
     * does not read is then the only error, because a document of another version follows
     * other rules.
     *
     * @param  array<string, mixed>  $schema  a schema whose `$ref`s point into its own `$defs`
     * @return list<FieldError>
     */
    public static function against(array $schema, mixed $document): array
    {
        $walk = new self(is_array($schema['$defs'] ?? null) ? $schema['$defs'] : []);
        $errors = [];
        $walk->value($schema, $document, '', $errors);
        foreach ($errors as $error) {
            if ($error->kind === ErrorKind::UnsupportedVersion && $error->path === 'schema_version') {
                return [$error];
            }
        }

        return $errors;
    }

    /** The JSON type of a value, in words. */
    public static function found(mixed $value): string
    {
        return match (true) {
            $value === null => 'null',
            is_bool($value) => 'a boolean',
            is_int($value) => 'an integer',
            is_float($value) => 'a number',
            is_string($value) => 'a string',
            is_array($value) && array_is_list($value) => 'a list',
            default => 'an object',
        };
    }

    /** The schema that a `$ref` names, or the schema itself. */
    private function resolve(mixed $schema): mixed
    {
        $reference = is_array($schema) && is_string($schema['$ref'] ?? null) ? $schema['$ref'] : '';
        $name = str_starts_with($reference, '#/$defs/') ? substr($reference, strlen('#/$defs/')) : null;

        return $name !== null && array_key_exists($name, $this->defs) ? $this->resolve($this->defs[$name]) : $schema;
    }

    /** @param  list<FieldError>  $errors */
    private function value(mixed $schema, mixed $value, string $path, array &$errors): void
    {
        $schema = $this->resolve($schema);
        if (! is_array($schema)) {
            return;
        }
        $alternatives = $schema['oneOf'] ?? $schema['anyOf'] ?? null;
        if (is_array($alternatives)) {
            $this->alternatives($alternatives, $value, $path, $errors);

            return;
        }
        if (array_key_exists('type', $schema) && ! self::hasType($schema['type'], $value)) {
            $errors[] = new FieldError($path, ErrorKind::InvalidType, 'invalid type: '.self::found($value).', expected '.self::expected($schema['type']));

            return;
        }
        if (array_key_exists('const', $schema)) {
            if ($schema['const'] !== $value) {
                $errors[] = self::notConstant($path, $schema['const'], $value);
            }

            return;
        }
        if (is_array($schema['enum'] ?? null)) {
            if (! in_array($value, $schema['enum'], true)) {
                $errors[] = self::notAllowed($path, $schema['enum'], $value);
            }

            return;
        }
        if (self::isObject($value, $schema)) {
            $this->object($schema, (array) $value, $path, $errors);
        } elseif (is_array($value) && array_key_exists('items', $schema)) {
            foreach (array_values($value) as $index => $item) {
                $this->value($schema['items'], $item, $path.'['.$index.']', $errors);
            }
        } elseif (is_int($value)) {
            $error = self::outOfRange($schema, $value, $path);
            if ($error !== null) {
                $errors[] = $error;
            }
        }
    }

    /**
     * `oneOf` and `anyOf`: an optional value, the values of an enum, a tagged object, or else
     * the alternative that fits best.
     *
     * @param  array<int, mixed>  $alternatives
     * @param  list<FieldError>  $errors
     */
    private function alternatives(array $alternatives, mixed $value, string $path, array &$errors): void
    {
        $resolved = array_map($this->resolve(...), $alternatives);
        $others = array_values(array_filter($resolved, fn (mixed $alternative): bool => ! self::isNull($alternative)));
        if ($value === null && count($others) < count($resolved)) {
            return;
        }
        if (count($others) === 1) {
            $this->value($others[0], $value, $path, $errors);

            return;
        }
        $allowed = self::constants($others);
        if ($allowed !== null) {
            if (! in_array($value, $allowed, true)) {
                $errors[] = self::notAllowed($path, $allowed, $value);
            }

            return;
        }
        $tag = self::discriminator($others);
        if ($tag !== null) {
            $this->tagged($others, $tag, $value, $path, $errors);

            return;
        }
        $best = null;
        foreach ($others as $alternative) {
            $found = [];
            $this->value($alternative, $value, $path, $found);
            if ($found === []) {
                return;
            }
            if ($best === null || count($found) < count($best)) {
                $best = $found;
            }
        }
        array_push($errors, ...($best ?? []));
    }

    /**
     * An object whose `$tag` field says which alternative it is.
     *
     * @param  list<array<string, mixed>>  $alternatives
     * @param  list<FieldError>  $errors
     */
    private function tagged(array $alternatives, string $tag, mixed $value, string $path, array &$errors): void
    {
        if (! self::isObject($value, ['type' => 'object'])) {
            $errors[] = new FieldError($path, ErrorKind::InvalidType, 'invalid type: '.self::found($value).', expected an object');

            return;
        }
        $fields = (array) $value;
        $tags = array_map(fn (array $alternative): mixed => $alternative['properties'][$tag]['const'], $alternatives);
        $at = self::join($path, $tag);
        if (! array_key_exists($tag, $fields)) {
            $errors[] = new FieldError($at, ErrorKind::MissingField, 'missing field `'.$tag.'`', null, array_map(self::text(...), $tags));

            return;
        }
        $index = array_search($fields[$tag], $tags, true);
        if ($index === false) {
            $errors[] = self::notAllowed($at, $tags, $fields[$tag]);

            return;
        }
        $this->value($alternatives[$index], $value, $path, $errors);
    }

    /**
     * Unknown fields in the order of the document, then missing fields and the fields that are
     * there, in the order of the schema.
     *
     * @param  array<string, mixed>  $schema
     * @param  array<array-key, mixed>  $fields
     * @param  list<FieldError>  $errors
     */
    private function object(array $schema, array $fields, string $path, array &$errors): void
    {
        $properties = is_array($schema['properties'] ?? null) ? $schema['properties'] : null;
        $names = array_map(strval(...), array_keys($properties ?? []));
        $extra = $schema['additionalProperties'] ?? null;
        foreach ($fields as $key => $field) {
            if ($properties !== null && array_key_exists($key, $properties)) {
                continue;
            }
            if ($extra === false) {
                $errors[] = self::unknownField($path, (string) $key, $names);
            } elseif (is_array($extra)) {
                $this->value($extra, $field, self::join($path, (string) $key), $errors);
            }
        }
        foreach (is_array($schema['required'] ?? null) ? $schema['required'] : [] as $name) {
            if (is_string($name) && ! array_key_exists($name, $fields)) {
                $errors[] = new FieldError(self::join($path, $name), ErrorKind::MissingField, 'missing field `'.$name.'`');
            }
        }
        foreach ($properties ?? [] as $name => $property) {
            if (array_key_exists($name, $fields)) {
                $this->value($property, $fields[$name], self::join($path, (string) $name), $errors);
            }
        }
    }

    private static function join(string $path, string $key): string
    {
        return $path === '' ? $key : $path.'.'.$key;
    }

    private static function isNull(mixed $schema): bool
    {
        return is_array($schema) && ($schema['type'] ?? null) === 'null';
    }

    /**
     * Whether a value is read as a JSON object. An empty array is one where the schema wants an
     * object, since PHP decodes `{}` to it.
     *
     * @param  array<string, mixed>  $schema
     */
    private static function isObject(mixed $value, array $schema): bool
    {
        if ($value instanceof stdClass) {
            return true;
        }
        if (! is_array($value)) {
            return false;
        }
        if ($value !== []) {
            return ! array_is_list($value);
        }
        $types = (array) ($schema['type'] ?? []);

        return in_array('object', $types, true) || array_key_exists('properties', $schema);
    }

    /**
     * The values of an enum whose variants are split over several schemas. `schemars` gives
     * each documented variant a `const` of its own and lists the others in one `enum`.
     *
     * @param  list<mixed>  $alternatives
     * @return list<mixed>|null
     */
    private static function constants(array $alternatives): ?array
    {
        $values = [];
        foreach ($alternatives as $alternative) {
            if (! is_array($alternative) || array_key_exists('properties', $alternative)) {
                return null;
            }
            if (array_key_exists('const', $alternative)) {
                $values[] = $alternative['const'];
            } elseif (is_array($alternative['enum'] ?? null)) {
                array_push($values, ...array_values($alternative['enum']));
            } else {
                return null;
            }
        }

        return $values;
    }

    /**
     * The field whose fixed text tells the alternatives apart.
     *
     * @param  list<mixed>  $alternatives
     */
    private static function discriminator(array $alternatives): ?string
    {
        $first = $alternatives[0] ?? null;
        if (! is_array($first) || ! is_array($first['properties'] ?? null)) {
            return null;
        }
        foreach (array_keys($first['properties']) as $key) {
            $fixed = array_filter($alternatives, fn (mixed $alternative): bool => is_array($alternative) && is_string($alternative['properties'][$key]['const'] ?? null));
            if (count($fixed) === count($alternatives)) {
                return (string) $key;
            }
        }

        return null;
    }

    private static function hasType(mixed $types, mixed $value): bool
    {
        if (! is_string($types) && ! is_array($types)) {
            return true;
        }
        foreach (array_filter((array) $types, is_string(...)) as $name) {
            $is = match ($name) {
                'null' => $value === null,
                'boolean' => is_bool($value),
                'integer' => is_int($value),
                'number' => is_int($value) || is_float($value),
                'string' => is_string($value),
                'array' => is_array($value) && array_is_list($value),
                'object' => $value instanceof stdClass || (is_array($value) && ($value === [] || ! array_is_list($value))),
                default => true,
            };
            if ($is) {
                return true;
            }
        }

        return false;
    }

    /** The JSON types that a schema takes, in words. */
    private static function expected(mixed $types): string
    {
        if (! is_string($types) && ! is_array($types)) {
            return 'a value';
        }

        return implode(' or ', array_map(fn (string $name): string => match ($name) {
            'null' => 'null',
            'boolean' => 'a boolean',
            'integer' => 'an integer',
            'number' => 'a number',
            'string' => 'a string',
            'array' => 'a list',
            'object' => 'an object',
            default => 'a value',
        }, array_values(array_filter((array) $types, is_string(...)))));
    }

    /** A value as a message shows it: text without quotes, anything else as JSON. */
    private static function text(mixed $value): string
    {
        return is_string($value) ? $value : (string) json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION);
    }

    private static function notConstant(string $path, mixed $constant, mixed $value): FieldError
    {
        if ($path === 'schema_version' || str_ends_with($path, '.schema_version')) {
            return new FieldError($path, ErrorKind::UnsupportedVersion, 'schema_version '.self::text($value).' is not supported', null, [self::text($constant)]);
        }

        return self::notAllowed($path, [$constant], $value);
    }

    /**
     * A value that is not one of the allowed texts.
     *
     * @param  array<int, mixed>  $allowed
     */
    private static function notAllowed(string $path, array $allowed, mixed $value): FieldError
    {
        $values = array_map(self::text(...), array_values($allowed));

        return is_string($value)
            ? new FieldError($path, ErrorKind::InvalidVariant, 'unknown variant `'.$value.'`', null, $values)
            : new FieldError($path, ErrorKind::InvalidType, 'invalid type: '.self::found($value).', expected a string', null, $values);
    }

    /** @param  list<string>  $names */
    private static function unknownField(string $path, string $key, array $names): FieldError
    {
        return new FieldError(self::join($path, $key), ErrorKind::UnknownField, 'unknown field `'.$key.'`', self::didYouMean($key, $names), $names);
    }

    /**
     * An integer outside the range of its Rust type.
     *
     * @param  array<string, mixed>  $schema
     */
    private static function outOfRange(array $schema, int $value, string $path): ?FieldError
    {
        $minimum = is_int($schema['minimum'] ?? null) ? $schema['minimum'] : PHP_INT_MIN;
        $format = $schema['format'] ?? null;
        $maximum = match ($format) {
            'uint32' => (string) self::UINT32_MAX,
            'uint64', 'uint' => self::UINT64_MAX,
            default => null,
        };
        if ($maximum === null || ($value >= $minimum && ($format !== 'uint32' || $value <= self::UINT32_MAX))) {
            return null;
        }

        return new FieldError($path, ErrorKind::InvalidValue, 'invalid value: '.$value.', expected an integer from '.$minimum.' to '.$maximum);
    }

    /**
     * The field that an unknown name is probably meant to be: the nearest by edit distance, or
     * one that contains the other. The first of equally near names wins.
     *
     * @param  list<string>  $names
     */
    private static function didYouMean(string $unknown, array $names): ?string
    {
        $nearest = null;
        $nearestDistance = null;
        foreach ($names as $name) {
            $distance = levenshtein($unknown, $name);
            [$short, $long] = strlen($unknown) <= strlen($name) ? [$unknown, $name] : [$name, $unknown];
            $close = $distance <= max(intdiv(strlen($name), 3), 2) || (strlen($short) >= 4 && str_contains($long, $short));
            if ($close && ($nearestDistance === null || $distance < $nearestDistance)) {
                $nearest = $name;
                $nearestDistance = $distance;
            }
        }

        return $nearest;
    }
}
