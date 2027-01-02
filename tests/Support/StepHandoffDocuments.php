<?php

use Sifrious\Molly\Loop\Handoff\FieldError;
use Sifrious\Molly\Loop\Handoff\HandoffRejected;
use Sifrious\Molly\Loop\Handoff\StepHandoff;

/** A fixture of crates/molly-loop/tests/fixtures, decoded as PHP reads JSON. */
function stepHandoffFixture(string $name): mixed
{
    return json_decode((string) file_get_contents(dirname(__DIR__, 2).'/crates/molly-loop/tests/fixtures/'.$name), true, 512, JSON_THROW_ON_ERROR);
}

/**
 * The step records of the example run, as version 0 keeps them: tagged, with no version.
 *
 * @return array<string, array<string, mixed>> by step
 */
function stepHandoffSavedRecords(): array
{
    $records = [];
    foreach (stepHandoffFixture('queue-reply.json')['run']['entries'] as $entry) {
        $records[$entry['record']['step']] = $entry['record'];
    }

    return $records;
}

/**
 * The output document of a step, version 1, made from the example's record.
 *
 * @return array<string, mixed>
 */
function stepHandoffOutputDocument(string $step): array
{
    $record = stepHandoffSavedRecords()[$step];
    unset($record['step']);

    return ['schema_version' => StepHandoff::SCHEMA_VERSION, 'record' => $record];
}

/**
 * Set the value at a JSON pointer, as `set` in crates/molly-loop/tests/handoff.rs does. An
 * index one past the end of a list adds to it.
 *
 * @param  array<string, mixed>  $document
 */
function stepHandoffSet(array &$document, string $pointer, mixed $value): void
{
    $keys = array_map(fn (string $key): string => strtr($key, ['~1' => '/', '~0' => '~']), explode('/', substr($pointer, 1)));
    $last = array_pop($keys);
    $parent = &$document;
    foreach ($keys as $key) {
        $parent = &$parent[ctype_digit($key) && array_is_list($parent) ? (int) $key : $key];
    }
    $parent[ctype_digit($last) && array_is_list($parent) ? (int) $last : $last] = $value;
}

/** Decoded JSON as PHP reads it back after printing, so that `{}` and `[]` compare equal. */
function stepHandoffJson(mixed $value): mixed
{
    return json_decode((string) json_encode($value, JSON_THROW_ON_ERROR), true, 512, JSON_THROW_ON_ERROR);
}

/**
 * The errors that a read refuses with, as the JSON that Rust prints for them.
 *
 * @return list<array<string, mixed>>
 */
function stepHandoffRefusal(Closure $read): array
{
    try {
        $read();
    } catch (HandoffRejected $rejected) {
        return array_map(fn (FieldError $error): array => $error->toArray(), $rejected->errors);
    }

    throw new RuntimeException('The document was read, and a refusal was expected.');
}
