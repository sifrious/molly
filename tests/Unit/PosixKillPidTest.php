<?php

/**
 * Return the posix_kill calls in $code whose first argument can be null or 0. Such a call signals process 0,
 * which is every process in the caller's process group, Pest included. A pid is safe when it is passed through
 * livePid(), which fails the test instead of sending the signal.
 *
 * @return list<string> one "file:line: call" entry per unsafe call
 */
function posixKillUnsafeCalls(string $code, string $file): array
{
    $tokens = array_values(array_filter(
        token_get_all($code),
        fn (string|array $token): bool => ! is_array($token) || ! in_array($token[0], [T_WHITESPACE, T_COMMENT, T_DOC_COMMENT], true),
    ));
    $text = fn (string|array $token): string => is_array($token) ? $token[1] : $token;

    // Variables assigned from getPid() without livePid(), such as `$pid = $process->getPid();`.
    $unsafeVariables = [];
    foreach ($tokens as $index => $token) {
        if (! is_array($token) || $token[0] !== T_VARIABLE || ($tokens[$index + 1] ?? null) !== '=') {
            continue;
        }
        $value = [];
        for ($next = $index + 2; $next < count($tokens) && $tokens[$next] !== ';'; $next++) {
            $value[] = $tokens[$next];
        }
        $expression = implode('', array_map($text, $value));
        if (str_contains($expression, 'getPid(') && ! str_starts_with($expression, 'livePid(')) {
            $unsafeVariables[$token[1]] = true;
        }
    }

    $findings = [];
    foreach ($tokens as $index => $token) {
        if (! is_array($token) || ! in_array($token[0], [T_STRING, T_NAME_FULLY_QUALIFIED], true)
            || strtolower(ltrim($token[1], '\\')) !== 'posix_kill' || ($tokens[$index + 1] ?? null) !== '(') {
            continue;
        }

        // Split the arguments of the call at its top-level commas.
        $arguments = [[]];
        $depth = 0;
        for ($next = $index + 2; $next < count($tokens); $next++) {
            $current = $tokens[$next];
            if ($depth === 0 && $current === ')') {
                break;
            }
            if (in_array($current, ['(', '[', '{'], true) || (is_array($current) && $current[0] === T_CURLY_OPEN)) {
                $depth++;
            } elseif (in_array($current, [')', ']', '}'], true)) {
                $depth--;
            } elseif ($depth === 0 && $current === ',') {
                $arguments[] = [];

                continue;
            }
            $arguments[array_key_last($arguments)][] = $current;
        }

        $first = $arguments[0];
        $expression = implode('', array_map($text, $first));
        $readsGetPid = array_filter($first, fn (string|array $argumentToken): bool => is_array($argumentToken) && $argumentToken[0] === T_STRING && $argumentToken[1] === 'getPid') !== [];

        $unsafe = match (true) {
            str_starts_with($expression, 'livePid(') || str_starts_with($expression, '-livePid(') => false,
            $readsGetPid => true,
            in_array(strtolower(ltrim($expression, '-+')), ['0', 'null'], true) => true,
            count($first) === 1 && is_array($first[0]) && $first[0][0] === T_VARIABLE => isset($unsafeVariables[$first[0][1]]),
            default => false,
        };

        if ($unsafe) {
            $findings[] = sprintf('%s:%d: posix_kill(%s, ...)', $file, $token[2], $expression);
        }
    }

    return $findings;
}

it('lists the posix_kill calls under tests/ whose pid can be null or 0', function (): void {
    $findings = [];
    $tests = new RecursiveIteratorIterator(new RecursiveDirectoryIterator(dirname(__DIR__), FilesystemIterator::SKIP_DOTS));
    foreach ($tests as $file) {
        if ($file->getExtension() !== 'php') {
            continue;
        }
        $path = $file->getPathname();
        $relative = 'tests/'.substr($path, strlen(dirname(__DIR__)) + 1);
        $findings = [...$findings, ...posixKillUnsafeCalls((string) file_get_contents($path), $relative)];
    }

    expect(implode("\n", $findings))->toBe('', 'Pass the pid through livePid() so a process that already ended fails the test instead of signalling process 0.');
});

it('flags a posix_kill pid that can be null or 0', function (string $call): void {
    expect(posixKillUnsafeCalls("<?php\n{$call};\n", 'tests/Example.php'))->toHaveCount(1);
})->with([
    'getPid directly' => ['posix_kill($process->getPid(), SIGKILL)'],
    'getPid cast to int' => ['posix_kill((int) $process->getPid(), SIGKILL)'],
    'group from getPid' => ['posix_kill(-$process->getPid(), SIGINT)'],
    'literal zero' => ['posix_kill(0, SIGKILL)'],
    'negative zero' => ['posix_kill(-0, SIGINT)'],
    'null' => ['posix_kill(null, SIGKILL)'],
    'variable from getPid' => ["\$pid = \$process->getPid();\nposix_kill(\$pid, SIGKILL)"],
    'qualified name' => ['\posix_kill($process->getPid(), SIGKILL)'],
]);

it('accepts a posix_kill pid that livePid() checks, or that cannot be null', function (string $call): void {
    expect(posixKillUnsafeCalls("<?php\n{$call};\n", 'tests/Example.php'))->toBe([]);
})->with([
    'livePid around getPid' => ['posix_kill(livePid($process->getPid(), \'the process\'), SIGKILL)'],
    'livePid group' => ['posix_kill(-livePid($command[\'pid\'], \'the group\'), SIGINT)'],
    'own process' => ['posix_kill(getmypid(), SIGKILL)'],
    'probe of a known pid' => ['posix_kill($pid, 0)'],
    'variable from livePid' => ["\$pid = livePid(\$process->getPid(), 'the process');\nposix_kill(\$pid, SIGKILL)"],
]);
