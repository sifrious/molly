<?php

namespace Sifrious\Molly\Redaction;

use RuntimeException;

/**
 * Mask secrets in what Molly sends to a model, and refuse a returned file that holds a mask.
 *
 * A model returns whole files. If it saw `[redacted:APP_KEY]` in place of a value, its copy of
 * the file has that text too, and writing it would replace the value in the workspace.
 */
final class ModelInput
{
    private const MASK = '/\[redacted:[^\]\r\n]+\]/';

    public function __construct(private SecretRedactor $redactor) {}

    /**
     * @param  array<string, mixed>  $input
     * @return array<string, mixed>
     */
    public function mask(array $input, ?string $workspace = null): array
    {
        // With a .env that cannot be read safely, the redactor replaces every string.
        if ($this->redactor->text('-', $workspace) !== '-') {
            throw new RuntimeException('SECRETS_UNREADABLE: Molly could not read the workspace .env file, so it cannot tell which values to hide from the model. Nothing was sent. Correct the .env file, then try again.');
        }

        return $this->redactor->value($input, $workspace);
    }

    /** @param  ?string  $original  the file as it is in the workspace, or null for a new file */
    public function assertNoMask(string $path, string $content, ?string $original): void
    {
        preg_match_all(self::MASK, $content, $matches);
        foreach (array_unique($matches[0]) as $mask) {
            if (! str_contains($original ?? '', $mask)) {
                throw new RuntimeException('SECRET_MASKED: '.$path.' holds a secret that Molly hid from the model, so the returned file would lose it. Nothing was written. Move the value to .env, or change this file by hand.');
            }
        }
    }
}
