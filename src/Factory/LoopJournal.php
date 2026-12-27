<?php

namespace Sifrious\Molly\Factory;

/**
 * The journal of one molly-core run, checked the way crates/molly-run/src/entry.rs checks its
 * order: every line is a JSON object, its seq is its place in the file, and its prev_sha256 is the
 * SHA-256 of the line before it. Only the entries before the first damaged line are used.
 */
final readonly class LoopJournal
{
    public const INTACT = 'intact';

    public const TORN = 'torn';

    public const CORRUPT = 'corrupt';

    /**
     * @param  list<array<string, mixed>>  $entries  the entries that passed the check, in order
     * @param  string|null  $why  what is wrong with the journal, when something is
     */
    private function __construct(public array $entries, public string $integrity, public ?string $why) {}

    /** @param  list<array<string, mixed>>  $lines  loop_journal_line records of one run, in any order */
    public static function read(array $lines): self
    {
        usort($lines, fn (array $a, array $b): int => $a['line'] <=> $b['line']);

        $entries = [];
        $previous = '';
        foreach ($lines as $index => $line) {
            $last = $index === count($lines) - 1;
            if ($line['line'] !== $index) {
                return new self($entries, self::CORRUPT, 'Line '.$index.' is missing.');
            }

            $entry = json_decode((string) $line['raw'], true);
            $complete = $line['complete'] === true && is_array($entry) && ! array_is_list($entry);
            if (! $complete) {
                return $last && $line['complete'] !== true
                    ? new self($entries, self::TORN, 'The last line was cut off after '.strlen((string) $line['raw']).' bytes.')
                    : new self($entries, self::CORRUPT, 'Line '.$index.' is not a complete JSON record.');
            }
            if (($entry['seq'] ?? null) !== $index) {
                return new self($entries, self::CORRUPT, 'Line '.$index.' has the wrong sequence number.');
            }
            if (($entry['prev_sha256'] ?? null) !== $previous) {
                return new self($entries, self::CORRUPT, 'Line '.$index.' does not follow the line before it.');
            }
            if (! is_string($entry['phase'] ?? null)) {
                return new self($entries, self::CORRUPT, 'Line '.$index.' names no phase.');
            }

            $previous = hash('sha256', (string) $line['raw']);
            $entries[] = $entry;
        }

        return new self($entries, self::INTACT, null);
    }

    /** @return array<string, mixed>|null the last entry of a phase, and of a command when one is given */
    public function last(string $phase, ?string $command = null): ?array
    {
        foreach (array_reverse($this->entries) as $entry) {
            if ($entry['phase'] === $phase && ($command === null || ($entry['command'] ?? null) === $command)) {
                return $entry;
            }
        }

        return null;
    }

    /** The verdict of the run, or null while it has not concluded. */
    public function verdict(): ?string
    {
        $verdict = $this->last('result', 'conclude')['result']['verdict'] ?? null;

        return is_string($verdict) ? $verdict : null;
    }

    /** Whether the run waits for a person's consent: its last consent entry asks and none answers. */
    public function awaitsApproval(): bool
    {
        foreach (array_reverse($this->entries) as $entry) {
            if (in_array($entry['phase'], ['awaiting_approval', 'approved'], true)) {
                return $entry['phase'] === 'awaiting_approval';
            }
        }

        return false;
    }

    /** The highest patch attempt the journal names. */
    public function attempt(): ?int
    {
        $attempts = array_filter(array_map(fn (array $entry): mixed => $entry['inputs']['attempt'] ?? null, $this->entries), is_int(...));

        return $attempts === [] ? null : max($attempts);
    }
}
