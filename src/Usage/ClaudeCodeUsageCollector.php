<?php

namespace Sifrious\Molly\Usage;

use Closure;
use DateTimeImmutable;
use DateTimeZone;
use FilesystemIterator;
use RecursiveDirectoryIterator;
use RecursiveIteratorIterator;
use SplFileInfo;

/**
 * Claude Code: a subscription whose request logs live on this machine under
 * `~/.claude/projects/<project>/<session>.jsonl`. Molly sums the token usage those logs
 * record for the last five hours and the last seven days, and estimates when the current
 * five-hour session block resets. The logs do not hold the plan tier or the remaining
 * quota, so those stay null. When a log records "usage limit reached" with a reset time
 * still in the future, the provider reads as exhausted until then.
 *
 * Only files changed in the last seven days are read, line by line, and only lines that
 * mention usage are decoded. Synthetic entries Claude Code writes locally, which never
 * reached the model, are skipped. Message text is never copied into the record.
 */
final class ClaudeCodeUsageCollector implements UsageCollector
{
    public const BLOCK_SECONDS = 5 * 3600;

    public const WINDOW_SECONDS = 7 * 86400;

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
        $entries = [];
        $limitResets = [];
        $seen = [];

        foreach ($this->logFiles($projects, $since) as $file) {
            $handle = @fopen($file, 'rb');
            if ($handle === false) {
                continue;
            }
            while (($line = fgets($handle)) !== false) {
                $limited = str_contains($line, 'usage limit reached');
                if (! $limited && ! str_contains($line, '"usage"')) {
                    continue;
                }
                $row = json_decode($line, true);
                if (! is_array($row)) {
                    continue;
                }
                $time = ProviderUsage::parse($row['timestamp'] ?? null)?->getTimestamp();
                if ($time === null || $time < $since || $time > $now->getTimestamp() + 60) {
                    continue;
                }
                if ($limited && preg_match('/usage limit reached\|(\d{9,11})/', $line, $match) === 1) {
                    $limitResets[] = (int) $match[1];
                }
                $message = $row['message'] ?? null;
                if (($row['type'] ?? null) !== 'assistant' || ! is_array($message) || ! is_array($message['usage'] ?? null)) {
                    continue;
                }
                if (($message['model'] ?? null) === '<synthetic>') {
                    continue;
                }
                $id = (string) ($message['id'] ?? $row['requestId'] ?? $row['uuid'] ?? md5($line));
                if (isset($seen[$id])) {
                    continue;
                }
                $seen[$id] = true;
                $usage = $message['usage'];
                $entries[] = [
                    'time' => $time,
                    'model' => is_string($message['model'] ?? null) ? $message['model'] : 'unknown',
                    'input_tokens' => (int) ($usage['input_tokens'] ?? 0),
                    'output_tokens' => (int) ($usage['output_tokens'] ?? 0),
                    'cache_read_input_tokens' => (int) ($usage['cache_read_input_tokens'] ?? 0),
                    'cache_creation_input_tokens' => (int) ($usage['cache_creation_input_tokens'] ?? 0),
                ];
            }
            fclose($handle);
        }

        usort($entries, fn (array $a, array $b): int => $a['time'] <=> $b['time']);

        $blockStart = null;
        foreach ($entries as $entry) {
            if ($blockStart === null || $entry['time'] >= $blockStart + self::BLOCK_SECONDS) {
                $blockStart = intdiv($entry['time'], 3600) * 3600;
            }
        }
        $activeBlock = $blockStart !== null && $now->getTimestamp() < $blockStart + self::BLOCK_SECONDS;
        $blockEntries = $activeBlock ? array_filter($entries, fn (array $entry): bool => $entry['time'] >= $blockStart) : [];

        $models = [];
        foreach ($entries as $entry) {
            $models[$entry['model']] = ($models[$entry['model']] ?? 0) + 1;
        }
        ksort($models);

        $futureLimit = array_values(array_filter($limitResets, fn (int $reset): bool => $reset > $now->getTimestamp()));
        $notes = ['The plan tier and remaining quota are not written to local logs, so they are not reported. The reset time is estimated from five-hour session blocks.'];
        if ($futureLimit !== []) {
            $availability = ProviderUsage::EXHAUSTED;
            $resetsAt = (new DateTimeImmutable('@'.max($futureLimit)))->setTimezone(new DateTimeZone('UTC'));
            $notes[] = 'Claude Code reported that the usage limit was reached.';
        } else {
            $availability = ProviderUsage::AVAILABLE;
            $resetsAt = $activeBlock ? (new DateTimeImmutable('@'.($blockStart + self::BLOCK_SECONDS)))->setTimezone(new DateTimeZone('UTC')) : null;
        }
        if ($entries === []) {
            $notes[] = 'No Claude Code requests in the last seven days.';
        }

        $last = $entries === [] ? null : end($entries);

        return [$this->record(
            $now,
            $availability,
            used: $activeBlock ? array_sum(array_column($blockEntries, 'output_tokens')) : 0,
            resetsAt: $resetsAt,
            dataAsOf: $last === null ? null : (new DateTimeImmutable('@'.$last['time']))->setTimezone(new DateTimeZone('UTC')),
            recent: [
                'last_5h' => self::totals($entries, $now->getTimestamp() - 5 * 3600),
                'last_7d' => self::totals($entries, $since),
            ],
            notes: $notes,
            details: ['models_last_7d' => $models === [] ? (object) [] : $models],
        )];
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

    /** @return list<string> */
    private function logFiles(string $projects, int $since): array
    {
        $files = [];
        $iterator = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($projects, FilesystemIterator::SKIP_DOTS));
        /** @var SplFileInfo $file */
        foreach ($iterator as $file) {
            if ($file->isFile() && $file->getExtension() === 'jsonl' && $file->getMTime() >= $since) {
                $files[] = $file->getPathname();
            }
        }
        sort($files);

        return $files;
    }

    /**
     * @param  list<array<string, mixed>>  $entries
     * @return array<string, int>
     */
    private static function totals(array $entries, int $since): array
    {
        $window = array_filter($entries, fn (array $entry): bool => $entry['time'] >= $since);

        return [
            'requests' => count($window),
            'input_tokens' => array_sum(array_column($window, 'input_tokens')),
            'output_tokens' => array_sum(array_column($window, 'output_tokens')),
            'cache_read_input_tokens' => array_sum(array_column($window, 'cache_read_input_tokens')),
            'cache_creation_input_tokens' => array_sum(array_column($window, 'cache_creation_input_tokens')),
        ];
    }
}
