<?php

namespace Sifrious\Molly\Loop\Handoff;

/**
 * One field of a refused step document.
 *
 * Mirrors `FieldError` in `crates/molly-loop/src/handoff/check.rs`; toArray() prints the same
 * JSON as Rust.
 */
final readonly class FieldError
{
    /**
     * @param  string  $path  where the field is, such as `record.plan.review.checks_run[0]`; empty for the document
     * @param  ?string  $suggestion  for an unknown field: the field with the closest name, when one is close enough
     * @param  list<string>  $allowedValues  the fields of the object, the accepted values, or the version this build reads
     */
    public function __construct(
        public string $path,
        public ErrorKind $kind,
        public string $message,
        public ?string $suggestion = null,
        public array $allowedValues = [],
    ) {}

    /** @return array{path: string, kind: string, message: string, suggestion: ?string, allowed_values: list<string>} */
    public function toArray(): array
    {
        return [
            'path' => $this->path,
            'kind' => $this->kind->value,
            'message' => $this->message,
            'suggestion' => $this->suggestion,
            'allowed_values' => $this->allowedValues,
        ];
    }
}
