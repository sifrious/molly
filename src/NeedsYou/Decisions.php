<?php

namespace Sifrious\Molly\NeedsYou;

use RuntimeException;
use Sifrious\Molly\Redaction\SecretRedactor;
use Sifrious\Molly\Settings\MollyHome;
use Sifrious\Molly\Workspace\Directory;

/**
 * What a person decided about the items of the inbox, one JSON line for each decision. The file is
 * in Molly's home folder, because the loop's runs belong to the machine and not to one application.
 * The last line about an item counts.
 */
final class Decisions
{
    public const CHOICES = ['accepted', 'rejected', 'set_aside', 'reopened'];

    public function __construct(private SecretRedactor $redactor) {}

    public static function path(): string
    {
        return MollyHome::inWebRequest().'/decisions.jsonl';
    }

    /** @return array<string, array{item: string, choice: string, note: string|null, at: int}> by item */
    public function latest(): array
    {
        $latest = [];
        foreach (explode("\n", (string) @file_get_contents(self::path())) as $line) {
            $decision = json_decode($line, true);
            if (is_string($decision['item'] ?? null) && in_array($decision['choice'] ?? null, self::CHOICES, true)) {
                $latest[$decision['item']] = [
                    'item' => $decision['item'],
                    'choice' => $decision['choice'],
                    'note' => is_string($decision['note'] ?? null) ? $decision['note'] : null,
                    'at' => is_int($decision['at'] ?? null) ? $decision['at'] : 0,
                ];
            }
        }

        return array_filter($latest, fn (array $decision): bool => $decision['choice'] !== 'reopened');
    }

    /** @param  list<string>  $items */
    public function record(array $items, string $choice, ?string $note = null): void
    {
        $at = (int) now()->getTimestampMs();
        $lines = array_map(fn (string $item): string => json_encode(
            ['item' => $item, 'choice' => $choice, 'note' => $note === null ? null : $this->redactor->value($note), 'at' => $at],
            JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE,
        )."\n", $items);

        Directory::ensure(dirname(self::path()), 0700);
        $new = ! is_file(self::path());
        if (@file_put_contents(self::path(), implode('', $lines), FILE_APPEND | LOCK_EX) === false) {
            throw new RuntimeException('DECISION_UNWRITABLE: Molly could not write '.self::path().'.');
        }
        if ($new) {
            @chmod(self::path(), 0600);
        }
    }
}
