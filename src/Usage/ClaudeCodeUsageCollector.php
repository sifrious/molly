<?php

namespace Sifrious\Molly\Usage;

use Closure;
use DateTimeImmutable;
use DateTimeZone;

/**
 * Claude Code: a subscription whose request logs live on this machine under
 * `~/.claude/projects/<project>/<session>.jsonl`. Molly sums the token usage those logs
 * record for the last five hours and the last seven days, and estimates when the current
 * five-hour session block resets. The logs do not hold the plan tier or the remaining
 * quota, so those stay null. When a log records "usage limit reached" with a reset time
 * still in the future, the provider reads as exhausted until then.
 *
 * Files are read as a stream. A line longer than MAX_LINE_BYTES is skipped and counted,
 * never held in memory. Unreadable folders and files are skipped and counted; their paths
 * are never copied into the record. Totals are aggregated as the file is read, so a large
 * 7-day log does not keep one row per request.
 *
 * Synthetic entries Claude Code writes locally, which never reached the model, are
 * skipped. Message text is never copied into the record.
 */
final class ClaudeCodeUsageCollector implements UsageCollector
{
    public const BLOCK_SECONDS = 5 * 3600;

    public const WINDOW_SECONDS = 7 * 86400;

    /** Lines longer than this are skipped. A normal usage line is a few kilobytes. */
    public const MAX_LINE_BYTES = 65536;

    /** @param  (Closure(string): (string|false|null))|null  $env */
    public function __construct(private ?Closure $env = null) {}

    public function collect(DateTimeImmutable $now, array $settings): array
    {
        $directory = $this->directory($settings);
        $projects = $directory === null ? null : $directory.'/projects';

        if ($projects === null || ! is_dir($projects)) {
            return [$this->record($now, ProviderUsage::NOT_CONFIGURED, notes: [
                'No Claude Code logs were found. Molly reads ~/.claude/projects, $CLAUDE_CONFIG_DIR/projects, or the folder in usage.claude_code_dir.',
            ])];
        }

        $since = $now->getTimestamp() - self::WINDOW_SECONDS;
        $nowTs = $now->getTimestamp();
        [$files, $unreadable] = $this->logFiles($projects, $since);

        $ids = ClaudeCodeIdSet::withCapacity($this->expectedEntries($files));
        $timeline = '';
        $limitReset = null;
        $last5h = self::emptyTotals();
        $last7d = self::emptyTotals();
        $models = [];
        $latest = null;
        $overlong = 0;
        $truncated = false;
        $fiveHoursAgo = $nowTs - 5 * 3600;

        foreach ($files as $file) {
            $handle = @fopen($file, 'rb');
            if ($handle === false) {
                $unreadable++;

                continue;
            }
            while (($line = fgets($handle, self::MAX_LINE_BYTES + 1)) !== false) {
                if (! str_ends_with($line, "\n") && ! feof($handle)) {
                    $overlong++;
                    $this->drainLine($handle);

                    continue;
                }
                $limited = str_contains($line, 'usage limit reached');
                if (! $limited && ! str_contains($line, '"usage"')) {
                    continue;
                }
                if ($limited && preg_match('/usage limit reached\|(\d{9,11})/', $line, $match) === 1) {
                    $reset = (int) $match[1];
                    if ($reset > $nowTs) {
                        $limitReset = max($limitReset ?? 0, $reset);
                    }
                }
                $row = json_decode($line, true);
                unset($line);
                if (! is_array($row)) {
                    continue;
                }
                $time = ProviderUsage::parse($row['timestamp'] ?? null)?->getTimestamp();
                if ($time === null || $time < $since || $time > $nowTs + 60) {
                    continue;
                }
                $message = $row['message'] ?? null;
                if (($row['type'] ?? null) !== 'assistant' || ! is_array($message) || ! is_array($message['usage'] ?? null)) {
                    continue;
                }
                if (($message['model'] ?? null) === '<synthetic>') {
                    continue;
                }
                $id = (string) ($message['id'] ?? $row['requestId'] ?? $row['uuid'] ?? hash('sha256', (string) ($message['usage']['output_tokens'] ?? '').$time));
                unset($row);
                if ($ids->seen($id)) {
                    continue;
                }
                if ($ids->full) {
                    $truncated = true;
                }
                $usage = $message['usage'];
                $tokens = [
                    'input_tokens' => (int) ($usage['input_tokens'] ?? 0),
                    'output_tokens' => (int) ($usage['output_tokens'] ?? 0),
                    'cache_read_input_tokens' => (int) ($usage['cache_read_input_tokens'] ?? 0),
                    'cache_creation_input_tokens' => (int) ($usage['cache_creation_input_tokens'] ?? 0),
                ];
                $model = is_string($message['model'] ?? null) ? $message['model'] : 'unknown';
                unset($message, $usage);
                self::addTotals($last7d, $tokens);
                if ($time >= $fiveHoursAgo) {
                    self::addTotals($last5h, $tokens);
                }
                $models[$model] = ($models[$model] ?? 0) + 1;
                $latest = $latest === null ? $time : max($latest, $time);
                $timeline .= pack('V2', $time, max(0, $tokens['output_tokens']));
            }
            fclose($handle);
        }

        ksort($models);
        [$blockStart, $active, $used] = self::activeBlock($timeline, $nowTs);
        unset($timeline);

        $notes = ['The plan tier and remaining quota are not written to local logs, so they are not reported. The reset time is estimated from five-hour session blocks.'];
        if ($limitReset !== null) {
            $availability = ProviderUsage::EXHAUSTED;
            $resetsAt = (new DateTimeImmutable('@'.$limitReset))->setTimezone(new DateTimeZone('UTC'));
            $notes[] = 'Claude Code reported that the usage limit was reached.';
        } else {
            $availability = ProviderUsage::AVAILABLE;
            $resetsAt = $active && $blockStart !== null
                ? (new DateTimeImmutable('@'.($blockStart + self::BLOCK_SECONDS)))->setTimezone(new DateTimeZone('UTC'))
                : null;
        }
        if ($last7d['requests'] === 0) {
            $notes[] = 'No Claude Code requests in the last seven days.';
        }
        if ($unreadable > 0) {
            $notes[] = $unreadable === 1
                ? 'Skipped 1 unreadable folder or file.'
                : "Skipped {$unreadable} unreadable folders or files.";
        }
        if ($overlong > 0) {
            $notes[] = $overlong === 1
                ? 'Skipped 1 line longer than 64 KB.'
                : "Skipped {$overlong} lines longer than 64 KB.";
        }
        if ($truncated) {
            $notes[] = 'The log was large enough that some request ids could not be recorded for de-duplication; recent totals may be incomplete.';
        }

        return [$this->record(
            $now,
            $availability,
            used: $active ? $used : 0,
            resetsAt: $resetsAt,
            dataAsOf: $latest === null ? null : (new DateTimeImmutable('@'.$latest))->setTimezone(new DateTimeZone('UTC')),
            recent: ['last_5h' => $last5h, 'last_7d' => $last7d],
            notes: $notes,
            details: array_filter([
                'models_last_7d' => $models === [] ? (object) [] : $models,
                'skipped_unreadable' => $unreadable ?: null,
                'skipped_overlong_lines' => $overlong ?: null,
                'truncated' => $truncated ?: null,
            ], fn (mixed $value): bool => $value !== null),
        )];
    }

    public function failure(DateTimeImmutable $now, array $settings): array
    {
        return [$this->record($now, ProviderUsage::UNAVAILABLE, notes: [
            'The collector failed. The error was omitted because it may contain a local path.',
        ])];
    }

    /**
     * @param  array<string, mixed>  $recent
     * @param  list<string>  $notes
     * @param  array<string, mixed>  $details
     */
    private function record(
        DateTimeImmutable $now,
        string $availability,
        ?int $used = null,
        ?DateTimeImmutable $resetsAt = null,
        ?DateTimeImmutable $dataAsOf = null,
        array $recent = [],
        array $notes = [],
        array $details = [],
    ): ProviderUsage {
        return new ProviderUsage(
            provider: 'claude-code',
            label: 'Claude Code',
            costClass: ProviderUsage::COST_SUBSCRIPTION,
            availability: $availability,
            source: 'Local Claude Code logs (~/.claude/projects/*/*.jsonl)',
            observedAt: $now,
            plan: $availability === ProviderUsage::NOT_CONFIGURED ? null : 'Subscription (tier not in local logs)',
            unit: 'output_tokens',
            used: $used,
            resetsAt: $resetsAt,
            dataAsOf: $dataAsOf,
            confidence: 'estimated',
            recent: $recent,
            notes: $notes,
            details: $details,
        );
    }

    /** @param  array<string, mixed>  $settings */
    private function directory(array $settings): ?string
    {
        $env = $this->env ?? fn (string $name): string|false => getenv($name);
        $configured = $settings['claude_code_dir'] ?? null;
        $home = $env('HOME');
        $candidate = match (true) {
            is_string($configured) && $configured !== '' => $configured,
            is_string($env('CLAUDE_CONFIG_DIR')) && $env('CLAUDE_CONFIG_DIR') !== '' => $env('CLAUDE_CONFIG_DIR'),
            is_string($home) && $home !== '' => $home.'/.claude',
            default => null,
        };
        if ($candidate === null) {
            return null;
        }
        if (str_starts_with($candidate, '~/') && is_string($home)) {
            $candidate = $home.substr($candidate, 1);
        }

        return rtrim($candidate, '/');
    }

    /**
     * @return array{0: list<string>, 1: int}
     */
    private function logFiles(string $projects, int $since): array
    {
        $files = [];
        $unreadable = 0;
        $this->walkLogs($projects, $since, $files, $unreadable);
        sort($files);

        return [$files, $unreadable];
    }

    /** @param  list<string>  $files */
    private function walkLogs(string $directory, int $since, array &$files, int &$unreadable): void
    {
        $handle = @opendir($directory);
        if ($handle === false) {
            $unreadable++;

            return;
        }
        while (($name = readdir($handle)) !== false) {
            if ($name === '.' || $name === '..') {
                continue;
            }
            $path = $directory.'/'.$name;
            if (@is_link($path)) {
                continue;
            }
            if (@is_dir($path)) {
                $this->walkLogs($path, $since, $files, $unreadable);

                continue;
            }
            if (! str_ends_with($name, '.jsonl')) {
                continue;
            }
            $mtime = @filemtime($path);
            if ($mtime !== false && $mtime >= $since && @is_file($path)) {
                $files[] = $path;
            }
        }
        closedir($handle);
    }

    /** @param  list<string>  $files */
    private function expectedEntries(array $files): int
    {
        $bytes = 0;
        foreach ($files as $file) {
            $bytes += (int) @filesize($file);
        }

        return max(1024, intdiv($bytes, 200));
    }

    /** @param  resource  $handle */
    private function drainLine($handle): void
    {
        while (($chunk = fgets($handle, 8192)) !== false) {
            if (str_ends_with($chunk, "\n") || feof($handle)) {
                return;
            }
        }
    }

    /**
     * Sorts the packed (time, output) timeline in place and walks it one record at a
     * time, so hundreds of thousands of requests never become two PHP arrays.
     *
     * @return array{0: ?int, 1: bool, 2: int}
     */
    private static function activeBlock(string $timeline, int $now): array
    {
        $count = intdiv(strlen($timeline), 8);
        if ($count === 0) {
            return [null, false, 0];
        }
        $sorted = self::sortPacked($timeline);
        $blockStart = null;
        for ($i = 0; $i < $count; $i++) {
            $time = unpack('V', $sorted, $i * 8)[1];
            if ($blockStart === null || $time >= $blockStart + self::BLOCK_SECONDS) {
                $blockStart = intdiv($time, 3600) * 3600;
            }
        }
        $active = $blockStart !== null && $now < $blockStart + self::BLOCK_SECONDS;
        $used = 0;
        if ($active) {
            for ($i = 0; $i < $count; $i++) {
                $row = unpack('Vtime/Voutput', $sorted, $i * 8);
                if ($row['time'] >= $blockStart) {
                    $used += $row['output'];
                }
            }
        }

        return [$blockStart, $active, $used];
    }

    /** LSD radix sort of 8-byte little-endian (time, output) records by time. */
    private static function sortPacked(string $data): string
    {
        $count = intdiv(strlen($data), 8);
        if ($count <= 1) {
            return $data;
        }
        $src = $data;
        $dst = $data;
        for ($byte = 0; $byte < 4; $byte++) {
            $tally = array_fill(0, 256, 0);
            for ($i = 0; $i < $count; $i++) {
                $tally[ord($src[$i * 8 + $byte])]++;
            }
            $start = 0;
            for ($bucket = 0; $bucket < 256; $bucket++) {
                $size = $tally[$bucket];
                $tally[$bucket] = $start;
                $start += $size;
            }
            for ($i = 0; $i < $count; $i++) {
                $from = $i * 8;
                $to = $tally[ord($src[$from + $byte])]++ * 8;
                for ($k = 0; $k < 8; $k++) {
                    $dst[$to + $k] = $src[$from + $k];
                }
            }
            $swap = $src;
            $src = $dst;
            $dst = $swap;
        }

        return $src;
    }

    private static function emptyTotals(): array
    {
        return [
            'requests' => 0,
            'input_tokens' => 0,
            'output_tokens' => 0,
            'cache_read_input_tokens' => 0,
            'cache_creation_input_tokens' => 0,
        ];
    }

    /**
     * @param  array{requests: int, input_tokens: int, output_tokens: int, cache_read_input_tokens: int, cache_creation_input_tokens: int}  $totals
     * @param  array{input_tokens: int, output_tokens: int, cache_read_input_tokens: int, cache_creation_input_tokens: int}  $usage
     */
    private static function addTotals(array &$totals, array $usage): void
    {
        $totals['requests']++;
        $totals['input_tokens'] += $usage['input_tokens'];
        $totals['output_tokens'] += $usage['output_tokens'];
        $totals['cache_read_input_tokens'] += $usage['cache_read_input_tokens'];
        $totals['cache_creation_input_tokens'] += $usage['cache_creation_input_tokens'];
    }
}

/**
 * Exact presence set of request ids, stored as packed 64-bit hashes. Lookup is in-place
 * on one string, so hundreds of thousands of ids stay within a few megabytes.
 */
final class ClaudeCodeIdSet
{
    public const MAX_SLOTS = 1_048_576;

    public function __construct(private string $slots, private int $mask, private int $used = 0, public bool $full = false) {}

    public static function withCapacity(int $n): self
    {
        $slots = 1024;
        $need = max(1024, $n) * 2;
        while ($slots < $need && $slots < self::MAX_SLOTS) {
            $slots <<= 1;
        }
        $slots = min($slots, self::MAX_SLOTS);

        return new self(str_repeat("\0", $slots * 8), $slots - 1);
    }

    /** True when this id was already present. A full table stops recording new ids. */
    public function seen(string $id): bool
    {
        $hash = unpack('J', substr(hash('sha256', $id, true), 0, 8))[1] & PHP_INT_MAX;
        if ($hash === 0) {
            $hash = 1;
        }
        $packed = pack('J', $hash);
        $empty = "\0\0\0\0\0\0\0\0";
        $slot = $hash & $this->mask;
        for ($n = 0; $n <= $this->mask; $n++) {
            $offset = $slot * 8;
            $current = substr($this->slots, $offset, 8);
            if ($current === $empty) {
                if ($this->full) {
                    return false;
                }
                for ($byte = 0; $byte < 8; $byte++) {
                    $this->slots[$offset + $byte] = $packed[$byte];
                }
                $this->used++;
                if ($this->used >= intdiv($this->mask + 1, 2) + intdiv($this->mask + 1, 4)) {
                    $this->full = true;
                }

                return false;
            }
            if ($current === $packed) {
                return true;
            }
            $slot = ($slot + 1) & $this->mask;
        }
        $this->full = true;

        return false;
    }
}
