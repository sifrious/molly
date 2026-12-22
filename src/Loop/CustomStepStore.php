<?php

namespace Sifrious\Molly\Loop;

/**
 * Reads and writes Molly custom agentic loop steps in the exact JSON format
 * shared with molly-run and molly-core dashboard (<state>/loop-steps.json).
 */
class CustomStepStore
{
    public const FILENAME = 'loop-steps.json';

    /** @var list<string> */
    public const HOOKS = [
        'before_implement',
        'during_implement',
        'after_verify',
        'before_repair',
        'custom_stage',
    ];

    /** @var list<string> */
    public const SCOPE_KINDS = [
        'install',
        'project',
        'subset',
    ];

    public function path(): string
    {
        $configured = config('molly.loop.steps_path');
        if (is_string($configured) && $configured !== '') {
            return $configured;
        }

        $stateDir = config('molly.state_dir');
        if (! is_string($stateDir) || $stateDir === '') {
            $stateDir = getenv('MOLLY_STATE_DIR') ?: '';
        }
        if (is_string($stateDir) && $stateDir !== '') {
            return rtrim($stateDir, '/').'/'.self::FILENAME;
        }

        return storage_path('molly/state/'.self::FILENAME);
    }

    /** @return list<array<string, mixed>> */
    public function all(): array
    {
        $path = $this->path();
        if (! is_file($path)) {
            return [];
        }

        $raw = file_get_contents($path);
        if (! is_string($raw) || trim($raw) === '') {
            return [];
        }

        $decoded = json_decode($raw, true);
        if (! is_array($decoded)) {
            return [];
        }

        $rows = isset($decoded['steps']) && is_array($decoded['steps']) ? $decoded['steps'] : $decoded;
        $steps = [];
        foreach ($rows as $row) {
            if (! is_array($row)) {
                continue;
            }
            $steps[] = $this->coerceExisting($row);
        }

        usort($steps, fn (array $a, array $b): int => ($a['order'] <=> $b['order']) ?: strcmp((string) $a['id'], (string) $b['id']));

        return array_values($steps);
    }

    /** @param list<array<string, mixed>> $steps */
    public function save(array $steps): void
    {
        $path = $this->path();
        $dir = dirname($path);
        if (! is_dir($dir)) {
            mkdir($dir, 0755, true);
        }

        // Write a bare JSON array matching crates/molly-run/src/custom_steps.rs
        $payload = json_encode(array_values($steps), JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES);
        $tmp = $path.'.tmp';
        file_put_contents($tmp, ($payload ?: '[]')."\n");
        rename($tmp, $path);
    }

    /** @param array<string, mixed> $input @return array<string, mixed> */
    public function create(array $input): array
    {
        $steps = $this->all();
        $now = (int) round(microtime(true) * 1000);
        $defaultOrder = count($steps) > 0 ? ((int) max(array_column($steps, 'order')) + 10) : 10;
        $step = $this->normalize($input, 'step-'.bin2hex(random_bytes(4)), $defaultOrder, $now, $now);
        $steps[] = $step;
        $this->save($steps);

        return $step;
    }

    /** @param array<string, mixed> $input @return array<string, mixed>|null */
    public function replaceStep(string $id, array $input): ?array
    {
        $steps = $this->all();
        $updated = null;
        $now = (int) round(microtime(true) * 1000);
        foreach ($steps as $index => $existing) {
            if (($existing['id'] ?? null) === $id) {
                $createdAt = (int) ($existing['created_at_ms'] ?? $now);
                $fallbackOrder = (int) ($existing['order'] ?? (($index + 1) * 10));
                $updated = $this->normalize($input, $id, $fallbackOrder, $createdAt, $now);
                $steps[$index] = $updated;
                break;
            }
        }
        if ($updated !== null) {
            $this->save($steps);
        }

        return $updated;
    }

    public function toggle(string $id): bool
    {
        $steps = $this->all();
        $found = false;
        $now = (int) round(microtime(true) * 1000);
        foreach ($steps as $index => $existing) {
            if (($existing['id'] ?? null) === $id) {
                $steps[$index]['enabled'] = ! (bool) ($existing['enabled'] ?? true);
                $steps[$index]['updated_at_ms'] = $now;
                $found = true;
                break;
            }
        }
        if ($found) {
            $this->save($steps);
        }

        return $found;
    }

    public function move(string $id, string $direction): bool
    {
        $steps = $this->all();
        $idx = null;
        foreach ($steps as $i => $step) {
            if (($step['id'] ?? null) === $id) {
                $idx = $i;
                break;
            }
        }
        if ($idx === null) {
            return false;
        }

        $target = $direction === 'up' ? $idx - 1 : $idx + 1;
        if ($target < 0 || $target >= count($steps)) {
            return false;
        }

        [$steps[$idx], $steps[$target]] = [$steps[$target], $steps[$idx]];
        $now = (int) round(microtime(true) * 1000);
        foreach ($steps as $i => &$step) {
            $step['order'] = ($i + 1) * 10;
            $step['updated_at_ms'] = $now;
        }
        unset($step);

        $this->save($steps);

        return true;
    }

    public function delete(string $id): bool
    {
        $steps = $this->all();
        $filtered = array_values(array_filter($steps, fn (array $s): bool => ($s['id'] ?? null) !== $id));
        if (count($filtered) === count($steps)) {
            return false;
        }
        $this->save($filtered);

        return true;
    }

    /**
     * Resolve steps matching the given project, task ID, changed files, and attempt type,
     * matching crates/molly-run/src/custom_steps.rs semantics.
     *
     * @param  list<array<string, mixed>>  $steps
     * @param  list<string>  $files
     * @return list<array<string, mixed>>
     */
    public function resolve(array $steps, string $project, string $taskId = '', array $files = [], ?bool $isRepair = null): array
    {
        $matched = [];
        foreach ($steps as $step) {
            if (! (bool) ($step['enabled'] ?? true)) {
                continue;
            }

            $hook = (string) ($step['hook'] ?? 'before_implement');
            if ($isRepair !== null && ! $this->hookApplies($hook, $isRepair)) {
                continue;
            }

            if (! $this->scopeMatches($step, $project, $taskId, $files)) {
                continue;
            }

            $matched[] = $step;
        }

        $rank = fn (array $s): int => match ($s['scope_kind'] ?? 'install') {
            'install' => 0,
            'project' => 1,
            default => 2,
        };

        usort($matched, function (array $a, array $b) use ($rank): int {
            $r = $rank($a) <=> $rank($b);
            if ($r !== 0) {
                return $r;
            }

            return ((int) ($a['order'] ?? 0) <=> (int) ($b['order'] ?? 0))
                ?: strcmp((string) ($a['id'] ?? ''), (string) ($b['id'] ?? ''));
        });

        return $matched;
    }

    private function hookApplies(string $hook, bool $isRepair): bool
    {
        return match ($hook) {
            'before_implement', 'during_implement', 'custom_stage' => true,
            'before_repair', 'after_verify' => $isRepair,
            default => true,
        };
    }

    /** @param array<string, mixed> $step @param list<string> $files */
    private function scopeMatches(array $step, string $project, string $taskId, array $files): bool
    {
        $kind = (string) ($step['scope_kind'] ?? 'install');
        $val = trim((string) ($step['scope_value'] ?? ''));

        if ($kind === 'install') {
            return true;
        }

        if ($kind === 'project') {
            if ($val === '') {
                return true;
            }
            $base = basename(rtrim($project, '/'));

            return strcasecmp($project, $val) === 0
                || strcasecmp($base, $val) === 0
                || str_ends_with(strtolower($project), '/'.strtolower($val));
        }

        // subset: matches task prefix/id or file path glob/substring
        if ($val === '') {
            return true;
        }
        if ($taskId !== '' && (strcasecmp($taskId, $val) === 0 || str_starts_with(strtolower($taskId), strtolower($val)))) {
            return true;
        }

        $needle = trim($val, '*');
        foreach ($files as $file) {
            if ($this->globMatch($val, $file) || ($needle !== '' && str_contains($file, $needle))) {
                return true;
            }
        }

        return false;
    }

    private function globMatch(string $pattern, string $text): bool
    {
        $regex = '#^'.str_replace(['\*\*', '\*', '\?'], ['.*', '[^/]*', '.'], preg_quote($pattern, '#')).'$#i';

        return (bool) preg_match($regex, $text);
    }

    /** @param array<string, mixed> $row @return array<string, mixed> */
    private function coerceExisting(array $row): array
    {
        $scopeKind = (string) ($row['scope_kind'] ?? ($row['scope']['type'] ?? 'install'));
        if (! in_array($scopeKind, self::SCOPE_KINDS, true)) {
            $scopeKind = 'install';
        }
        $scopeValue = (string) ($row['scope_value'] ?? '');
        if ($scopeValue === '' && isset($row['scope']) && is_array($row['scope'])) {
            $scopeValue = (string) ($row['scope']['repo'] ?? $row['scope']['task_id'] ?? ($row['scope']['path_globs'][0] ?? ''));
        }
        $hook = (string) ($row['hook'] ?? match ($row['stage'] ?? 'all') {
            'repair' => 'before_repair',
            default => 'before_implement',
        });
        if (! in_array($hook, self::HOOKS, true)) {
            $hook = 'before_implement';
        }

        $out = [
            'id' => (string) ($row['id'] ?? ('step-'.bin2hex(random_bytes(4)))),
            'name' => trim((string) ($row['name'] ?? 'Untitled step')),
            'enabled' => (bool) ($row['enabled'] ?? true),
            'order' => (int) ($row['order'] ?? ($row['priority'] ?? 10)),
            'hook' => $hook,
            'scope_kind' => $scopeKind,
            'scope_value' => trim($scopeValue),
            'instructions' => trim((string) ($row['instructions'] ?? ($row['instruction'] ?? ''))),
            'created_at_ms' => (int) ($row['created_at_ms'] ?? 0),
            'updated_at_ms' => (int) ($row['updated_at_ms'] ?? 0),
        ];
        if (isset($row['model']) && is_string($row['model']) && trim($row['model']) !== '') {
            $out['model'] = trim($row['model']);
        }

        return $out;
    }

    /** @param array<string, mixed> $input @return array<string, mixed> */
    private function normalize(array $input, string $id, int $defaultOrder, int $createdAtMs, int $updatedAtMs): array
    {
        $scopeKind = (string) ($input['scope_kind'] ?? ($input['scope_type'] ?? 'install'));
        if (! in_array($scopeKind, self::SCOPE_KINDS, true)) {
            $scopeKind = 'install';
        }

        $scopeValue = trim((string) ($input['scope_value'] ?? ''));
        if ($scopeKind === 'install') {
            $scopeValue = '';
        }

        $hook = (string) ($input['hook'] ?? 'before_implement');
        if (! in_array($hook, self::HOOKS, true)) {
            $hook = 'before_implement';
        }

        $out = [
            'id' => $id,
            'name' => trim((string) ($input['name'] ?? 'Untitled step')),
            'enabled' => array_key_exists('enabled', $input) ? (bool) $input['enabled'] : true,
            'order' => (int) ($input['order'] ?? $defaultOrder),
            'hook' => $hook,
            'scope_kind' => $scopeKind,
            'scope_value' => $scopeValue,
            'instructions' => trim((string) ($input['instructions'] ?? ($input['instruction'] ?? ''))),
            'created_at_ms' => $createdAtMs,
            'updated_at_ms' => $updatedAtMs,
        ];

        $model = trim((string) ($input['model'] ?? ''));
        if ($model !== '') {
            $out['model'] = $model;
        }

        return $out;
    }
}
