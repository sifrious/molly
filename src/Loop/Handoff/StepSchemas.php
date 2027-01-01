<?php

namespace Sifrious\Molly\Loop\Handoff;

/**
 * The JSON Schemas of the step documents that Rust generates from its types, as checked in under
 * resources/contracts/molly-loop/steps, and beside them in results the schemas of what the Tarpit
 * check and the verifier hand over. `MOLLY_WRITE_SCHEMAS=1 cargo test -p molly-loop --test
 * dto_schema_drift` writes them again.
 */
final class StepSchemas
{
    public const DIRECTORY = 'resources/contracts/molly-loop/steps';

    /** The documents that are not a step's, in the results folder. */
    public const RESULTS = ['tarpit.schema.json', 'verification.schema.json'];

    /** @var array<string, array<string, mixed>> the decoded files by name; they do not change while PHP runs */
    private static array $files = [];

    public static function path(string $file): string
    {
        $directory = in_array($file, self::RESULTS, true) ? dirname(self::DIRECTORY).'/results' : self::DIRECTORY;

        return dirname(__DIR__, 3).'/'.$directory.'/'.$file;
    }

    /**
     * One schema file, such as `statement.output.schema.json`.
     *
     * @return array<string, mixed>
     */
    public static function file(string $name): array
    {
        return self::$files[$name] ??= json_decode((string) file_get_contents(self::path($name)), true, 512, JSON_THROW_ON_ERROR);
    }

    /**
     * Every type that a document uses, by its Rust name: the `$defs` of the input and the output
     * envelope, and of the results.
     *
     * @return array<string, array<string, mixed>>
     */
    public static function definitions(): array
    {
        $files = ['input.schema.json', 'output.schema.json', ...self::RESULTS];

        return array_merge(...array_map(fn (string $file): array => self::file($file)['$defs'], $files));
    }

    /**
     * The schema of one type, with the types it refers to.
     *
     * @return array<string, mixed>
     */
    public static function definition(string $name): array
    {
        return ['$ref' => '#/$defs/'.$name, '$defs' => self::definitions()];
    }
}
