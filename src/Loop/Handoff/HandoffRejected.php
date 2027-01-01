<?php

namespace Sifrious\Molly\Loop\Handoff;

use InvalidArgumentException;

/**
 * A step document that its schema refuses. It carries every refused field, so one answer can
 * fix them all.
 */
final class HandoffRejected extends InvalidArgumentException
{
    /** @param  non-empty-list<FieldError>  $errors */
    public function __construct(public readonly array $errors)
    {
        parent::__construct(implode("\n", array_map(
            fn (FieldError $error): string => ($error->path === '' ? 'The document' : $error->path).': '.$error->message,
            $errors,
        )));
    }

    /** The prompt that asks a model to fix the document. `$document` names it, such as `statement output`. */
    public function toRepairPrompt(string $document): string
    {
        return RepairPrompt::format($document, $this->errors);
    }
}
