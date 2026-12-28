<?php

namespace Sifrious\Molly\Factory;

use InvalidArgumentException;

/**
 * One durable record as the Factory reads it: its kind, the fields Molly saved, and a digest of
 * both. The Factory never writes a record.
 */
final readonly class FactoryRecord
{
    public string $key;

    public string $digest;

    /** @param  array<string, mixed>  $data */
    public function __construct(public FactoryRecordKind $kind, public array $data)
    {
        foreach ($kind->required() as $field) {
            if (! array_key_exists($field, $data)) {
                throw new InvalidArgumentException('FACTORY_RECORD_INVALID: A '.$kind->value.' record needs '.$field.'.');
            }
        }

        $identity = array_map(fn (string $field): string => self::text($data[$field]), $kind->identity());
        $this->key = $kind->value.':'.implode(':', $identity);
        $this->digest = hash('sha256', $kind->value."\n".self::canonical($data));
    }

    /** The value that orders two versions of the same record. Empty when the kind has none. */
    public function version(): string
    {
        $field = $this->kind->versionField();

        return $field === null ? '' : self::text($this->data[$field] ?? '');
    }

    /** @return array{kind: string, data: array<string, mixed>} */
    public function toArray(): array
    {
        return ['kind' => $this->kind->value, 'data' => $this->data];
    }

    /** @param  array<string, mixed>  $record */
    public static function fromArray(array $record): self
    {
        $kind = FactoryRecordKind::tryFrom(is_string($record['kind'] ?? null) ? $record['kind'] : '');
        if ($kind === null || ! is_array($record['data'] ?? null)) {
            throw new InvalidArgumentException('FACTORY_RECORD_INVALID: A record needs a known kind and a data object.');
        }

        return new self($kind, $record['data']);
    }

    /** The same data always gives the same text, whatever order its keys were saved in. */
    public static function canonical(mixed $value): string
    {
        return json_encode(self::sorted($value), JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION);
    }

    private static function sorted(mixed $value): mixed
    {
        if (! is_array($value)) {
            return $value;
        }
        if (! array_is_list($value)) {
            ksort($value, SORT_STRING);
        }

        return array_map(self::sorted(...), $value);
    }

    private static function text(mixed $value): string
    {
        return is_scalar($value) ? (string) $value : self::canonical($value);
    }
}
