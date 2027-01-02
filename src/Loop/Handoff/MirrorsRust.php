<?php

namespace Sifrious\Molly\Loop\Handoff;

/**
 * fromArray() and toArray() for a class that mirrors a Rust type of the step documents. The
 * constructor parameters are the fields, in the order of the Rust struct; the JSON name of each
 * is its snake_case form.
 */
trait MirrorsRust
{
    /**
     * Check the data against the checked-in schema of the Rust type, then build the object.
     *
     * @param  array<string, mixed>  $data  decoded JSON
     *
     * @throws HandoffRejected with every field that the schema refuses
     */
    public static function fromArray(array $data): static
    {
        return Mirror::read(static::class, $data);
    }

    /**
     * The JSON object that Rust prints for the same value. An empty map is a `stdClass`, so
     * `json_encode` prints it as `{}`.
     *
     * @return array<string, mixed>
     */
    public function toArray(): array
    {
        return Mirror::export($this);
    }
}
