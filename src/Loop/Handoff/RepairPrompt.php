<?php

namespace Sifrious\Molly\Loop\Handoff;

/**
 * The prompt that asks a model to fix a refused step document.
 *
 * Mirrors `format_repair_prompt` in `crates/molly-loop/src/handoff/repair.rs` and writes the
 * same text for the same errors.
 */
final class RepairPrompt
{
    /**
     * Name each refused field and the change it needs. `$document` says what was refused, such
     * as `statement output`.
     *
     * @param  list<FieldError>  $errors
     */
    public static function format(string $document, array $errors): string
    {
        $prompt = 'The '.$document.' was refused. Fix '.count($errors).' '.(count($errors) === 1 ? 'field' : 'fields')." and send the whole document again:\n";
        foreach ($errors as $error) {
            $prompt .= '- '.self::line($error)."\n";
        }

        return $prompt.'Keep every other field as it is.';
    }

    private static function line(FieldError $error): string
    {
        $at = $error->path === '' ? 'The document' : '`'.$error->path.'`';
        $values = implode(', ', array_map(fn (string $value): string => '`'.$value.'`', $error->allowedValues));
        $action = match (true) {
            $error->kind === ErrorKind::UnknownField && $error->suggestion !== null => ' Rename it to `'.$error->suggestion.'`.',
            $error->kind === ErrorKind::UnknownField && $values === '' => ' Remove it.',
            $error->kind === ErrorKind::UnknownField => ' Remove it. Valid fields: '.$values.'.',
            $error->kind === ErrorKind::UnsupportedVersion => ' Write the document in version '.$values.'.',
            $error->kind === ErrorKind::MissingField && $values === '' => ' Add it.',
            $values === '' => '',
            default => ' Use one of: '.$values.'.',
        };

        return $at.': '.$error->message.'.'.$action;
    }
}
