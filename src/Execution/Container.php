<?php

namespace Sifrious\Molly\Execution;

/** The container for one command of the sandbox: what it is called, what it sees and what it may do. */
final class Container
{
    private const MEMORY_LIMIT = '768m';

    private const PIDS_LIMIT = '128';

    private const ENV_ALLOWLIST = ['LANG', 'LC_ALL', 'LC_CTYPE', 'TZ', 'TERM'];

    /** Docker's client copies the proxies of its own settings into every container unless the command names them, so the command names each of them, in upper case and in lower case, with an empty value. */
    private const PROXIES = ['HTTP_PROXY', 'HTTPS_PROXY', 'FTP_PROXY', 'ALL_PROXY', 'NO_PROXY'];

    /** Whoever knows the evidence directory of a command can end its container. */
    public static function name(string $evidenceDirectory): string
    {
        return 'molly-'.substr(hash('sha256', self::canonical($evidenceDirectory)), 0, 24);
    }

    /**
     * `docker run` for a policy. run-sandboxed.php leaves out its own network namespace only because
     * the policy here says that this command has cut the network off, so both stand in one place.
     *
     * @param  array<string, mixed>  $policy
     * @param  array<string, string|false>  $env
     * @return array{policy: array<string, mixed>, command: list<string>}
     */
    public static function run(string $image, array $policy, string $policyPath, array $env, int $uid, int $gid, int $seconds): array
    {
        // Docker compares mount targets as text after it resolves `..`, so every path that becomes a mount, a workdir or a
        // variable is canonical here. The policy carries the same paths into the container, so it gets the same values.
        $policy = [
            ...$policy,
            'workspace' => self::canonical($policy['workspace']),
            'writable' => array_map(self::canonical(...), $policy['writable']),
            'read' => array_map(self::canonical(...), $policy['read']),
            'evidence' => self::canonical($policy['evidence']),
            'tmp' => self::canonical($policy['tmp']),
            'network_cut_off' => true,
            'command' => ['php', ...array_slice($policy['command'], 1)],
        ];

        $proxies = array_fill_keys([...self::PROXIES, ...array_map('strtolower', self::PROXIES)], '');
        $own = ['HOME' => $policy['tmp'], 'TMPDIR' => $policy['tmp'], 'PWD' => $policy['workspace']];

        $env = [
            ...$proxies,
            ...array_filter(array_intersect_key($env, array_flip(self::ENV_ALLOWLIST)), 'is_string'),
            ...array_diff_key(
                array_filter(($policy['env'] ?? []), 'is_string'),
                array_flip([...array_keys($proxies), ...array_keys($own)])
            ),
            ...$own,
        ];

        $writes = array_values(array_unique([$policy['evidence'], ...$policy['writable']]));
        $reads = array_values(array_diff(array_unique([$policy['workspace'], ...$policy['read']]), $writes));

        $command = [
            'docker', 'run', '--rm', '--init', '--pull', 'never', '--name', self::name($policy['evidence']),
            '--pids-limit', self::PIDS_LIMIT, '--memory', self::MEMORY_LIMIT, '--memory-swap', self::MEMORY_LIMIT,
            '--network', 'none', '--read-only', '--cap-drop', 'ALL', '--security-opt', 'no-new-privileges',
            '--user', "$uid:$gid", '--workdir', $policy['workspace'],
            ...self::pairs('--env', array_map(fn ($name, $value) => "$name=$value", array_keys($env), array_values($env))),
            ...self::pairs('--mount', array_map(fn ($path) => self::mount($path).',readonly', $reads)),
            ...self::pairs('--mount', array_map(fn ($path) => self::mount($path), $writes)),
            '--entrypoint', 'timeout', $image, (string) $seconds, 'php', '-d', 'ffi.enable=1', __DIR__.'/run-sandboxed.php', $policyPath,
        ];

        return ['policy' => $policy, 'command' => $command];
    }

    /**
     * @param  list<string>  $values
     * @return list<string>
     */
    private static function pairs(string $option, array $values): array
    {
        $result = [];
        foreach ($values as $value) {
            $result[] = $option;
            $result[] = $value;
        }

        return $result;
    }

    /**
     * The absolute path that names the same folder without `.`, `..` or repeated slashes. A path that exists
     * resolves through realpath(), which also follows symbolic links. For a path that does not exist yet, the
     * existing ancestor resolves through realpath() and the missing names are normalized lexically.
     */
    private static function canonical(string $path): string
    {
        $existing = rtrim($path, '/') ?: '/';
        $missing = [];
        while (($real = realpath($existing)) === false && dirname($existing) !== $existing) {
            array_unshift($missing, basename($existing));
            $existing = dirname($existing);
        }
        if ($real === false) {
            return $path;
        }

        $segments = [];
        foreach ([...explode('/', $real), ...$missing] as $segment) {
            if ($segment === '' || $segment === '.') {
                continue;
            }
            if ($segment === '..') {
                array_pop($segments);

                continue;
            }
            $segments[] = $segment;
        }

        return '/'.implode('/', $segments);
    }

    private static function mount(string $path): string
    {
        $escaped = str_replace('"', '""', $path);

        return 'type=bind,"source='.$escaped.'","target='.$escaped.'"';
    }
}
