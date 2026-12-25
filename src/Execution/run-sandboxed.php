<?php

use Sifrious\Molly\Execution\Landlock;

require __DIR__.'/Landlock.php';

ini_set('display_errors', 'stderr');
ini_set('log_errors', '0');

$policyPath = $argv[1] ?? '';
if ($policyPath === '' || ! is_file($policyPath)) {
    fwrite(STDERR, "SANDBOX_POLICY_INVALID\n");
    exit(2);
}

$policy = json_decode((string) file_get_contents($policyPath), true);
if (! is_array($policy) || ! is_string($policy['workspace'] ?? null) || ! is_array($policy['command'] ?? null)) {
    fwrite(STDERR, "SANDBOX_POLICY_INVALID\n");
    exit(2);
}

// Only Molly's container without network sets the flag, and with an interface that is up the flag counts for nothing.
$cutOff = ($policy['network_cut_off'] ?? false) === true
    && ! array_reduce(
        array_filter(
            (array) (function_exists('net_get_interfaces') ? net_get_interfaces() : false),
            fn ($info, $name) => $name !== 'lo',
            ARRAY_FILTER_USE_BOTH
        ),
        fn ($carry, $info) => $carry || (is_array($info) && ($info['up'] ?? false) === true),
        false,
    );

if (! $cutOff) {
    if (! function_exists('pcntl_unshare') || ! defined('CLONE_NEWUSER') || ! defined('CLONE_NEWNET') || ! @pcntl_unshare(CLONE_NEWUSER | CLONE_NEWNET)) {
        fwrite(STDERR, "SANDBOX_NAMESPACE_UNAVAILABLE\n");
        exit(2);
    }
}

$paths = [];
foreach (['/usr', '/bin', '/lib', '/lib64', '/etc', '/dev', '/proc'] as $host) {
    if (file_exists($host)) {
        $paths[] = ['path' => $host, 'access' => 'ro'];
    }
}
$paths[] = ['path' => $policy['workspace'], 'access' => 'ro'];
foreach ($policy['read'] ?? [] as $read) {
    if (is_string($read) && file_exists($read)) {
        $paths[] = ['path' => $read, 'access' => 'ro'];
    }
}
foreach ([$policy['evidence'] ?? null, $policy['tmp'] ?? null] as $writableDir) {
    if (is_string($writableDir) && is_dir($writableDir)) {
        $paths[] = ['path' => $writableDir, 'access' => 'rw'];
    }
}
foreach ($policy['writable'] ?? [] as $writable) {
    if (! is_string($writable) || $writable === '') {
        continue;
    }
    $absolute = $writable[0] === '/' ? $writable : $policy['workspace'].'/'.$writable;
    if (file_exists($absolute)) {
        $paths[] = ['path' => $absolute, 'access' => 'rw'];
    }
}

Landlock::restrict($paths);

$command = array_values($policy['command']);
$binary = array_shift($command);
if (! is_string($binary) || $binary === '') {
    fwrite(STDERR, "SANDBOX_POLICY_INVALID\n");
    exit(2);
}

$process = proc_open(
    array_merge([$binary], $command),
    [0 => STDIN, 1 => STDOUT, 2 => STDERR],
    $pipes,
    $policy['workspace'],
);
if (! is_resource($process)) {
    fwrite(STDERR, "SANDBOX_EXEC_FAILED\n");
    exit(2);
}

exit(proc_close($process));
