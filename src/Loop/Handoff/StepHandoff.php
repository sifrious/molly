<?php

namespace Sifrious\Molly\Loop\Handoff;

use stdClass;

/**
 * Reads and prints the versioned documents that the loop steps hand to each other.
 *
 * An envelope is `{"step": "statement", "schema_version": 1, "record": {...}}` for an output
 * and `{"step": "fix", "schema_version": 1, "change": {...}, ...}` for an input. The checks
 * and messages are those of `crates/molly-loop/src/handoff`, and read the same checked-in
 * schemas in resources/contracts/molly-loop/steps.
 */
final class StepHandoff
{
    /** The version of every step document that this build writes and reads. */
    public const SCHEMA_VERSION = 1;

    /**
     * Read a step output envelope.
     *
     * @param  array<string, mixed>  $document  decoded JSON
     *
     * @throws HandoffRejected with every field that the schema refuses
     */
    public static function output(array $document): StepOutput
    {
        return self::read('output.schema.json', $document, fn (Step $step): string => $step->output());
    }

    /**
     * Read a step input envelope.
     *
     * @param  array<string, mixed>  $document  decoded JSON
     *
     * @throws HandoffRejected with every field that the schema refuses
     */
    public static function input(array $document): StepInput
    {
        return self::read('input.schema.json', $document, fn (Step $step): string => $step->input());
    }

    /**
     * The envelope of a step document: its `step` tag first, then its fields.
     *
     * @return array<string, mixed>
     */
    public static function envelope(StepInput|StepOutput $handoff): array
    {
        return ['step' => $handoff->step()->value, ...$handoff->toArray()];
    }

    /**
     * Move a saved step record to the current version, as decoded JSON.
     *
     * Version 0 is a record as a run keeps it in a handoff entry: `{"step": ..., fields}`,
     * with no `schema_version`. Version 1 keeps the fields under `record`. Mirrors
     * `upgrade_step_record` in `crates/molly-loop/src/handoff/upgrade.rs`.
     *
     * @return array<string, mixed>
     *
     * @throws HandoffRejected when the record is not an object, or names a version that this
     *                         build does not read, such as one from a newer build
     */
    public static function upgradeRecord(mixed $saved): array
    {
        $isObject = $saved instanceof stdClass || (is_array($saved) && ($saved === [] || ! array_is_list($saved)));
        if (! $isObject) {
            throw new HandoffRejected([new FieldError('', ErrorKind::InvalidType, 'invalid type: '.SchemaCheck::found($saved).', expected an object')]);
        }
        $fields = (array) $saved;
        if (! array_key_exists('schema_version', $fields)) {
            $step = array_key_exists('step', $fields) ? ['step' => $fields['step']] : [];
            unset($fields['step']);

            return [...$step, 'schema_version' => self::SCHEMA_VERSION, 'record' => $fields];
        }
        $version = $fields['schema_version'];
        if ($version === self::SCHEMA_VERSION) {
            return $fields;
        }

        throw new HandoffRejected([is_int($version) && $version >= 0
            ? new FieldError('schema_version', ErrorKind::UnsupportedVersion, 'schema_version '.$version.' is not supported', null, [(string) self::SCHEMA_VERSION])
            : new FieldError('schema_version', ErrorKind::InvalidType, 'invalid type: '.SchemaCheck::found($version).', expected an integer', null, [(string) self::SCHEMA_VERSION])]);
    }

    /**
     * Read a saved step record of any version this build knows.
     *
     * @throws HandoffRejected with every field of the upgraded record that the current schema refuses
     */
    public static function readRecord(mixed $saved): StepOutput
    {
        return self::output(self::upgradeRecord($saved));
    }

    /**
     * Refuse a version that this build does not read. The step documents call it when they are
     * built.
     *
     * @throws HandoffRejected
     */
    public static function supports(int $version): void
    {
        if ($version !== self::SCHEMA_VERSION) {
            throw new HandoffRejected([new FieldError('schema_version', ErrorKind::UnsupportedVersion, 'schema_version '.$version.' is not supported', null, [(string) self::SCHEMA_VERSION])]);
        }
    }

    /**
     * @param  array<string, mixed>  $document
     * @param  callable(Step): class-string  $class
     */
    private static function read(string $schema, array $document, callable $class): object
    {
        $errors = SchemaCheck::against(StepSchemas::file($schema), $document);
        if ($errors !== []) {
            throw new HandoffRejected($errors);
        }
        $fields = $document;
        unset($fields['step']);

        return Mirror::build($class(Step::from($document['step'])), $fields);
    }
}
