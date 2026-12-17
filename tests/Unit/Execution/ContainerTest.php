<?php

use Sifrious\Molly\Execution\Container;

/** A policy as Sandbox::run writes it for Pest: the workspace, Molly's own files and the packages to read, Pest's directory to write. */
function containerPolicy(array $changes = []): array
{
    return [
        'workspace' => '/work/shop',
        'writable' => ['/work/shop/storage/molly/7/pest-a1'],
        'read' => ['/work/shop', '/work/molly/src/Execution', '/work/packages'],
        'evidence' => '/work/shop/storage/molly/7/pest-a1',
        'tmp' => '/work/shop/storage/molly/7/pest-a1/sandbox-tmp',
        'command' => ['/opt/homebrew/Cellar/php/8.4.1/bin/php', 'vendor/bin/pest', '--log-junit', '/work/shop/storage/molly/7/pest-a1/junit.xml', 'tests/Feature/CartTest.php'],
        ...$changes,
    ];
}

/** @return list<string> the values of every $option in the arguments, in their order */
function optionValues(array $arguments, string $option): array
{
    $values = [];
    foreach ($arguments as $index => $argument) {
        if ($argument === $option) {
            $values[] = $arguments[$index + 1];
        }
    }

    return $values;
}

/** @return array<string, string> the target of every --mount and the rest of its value */
function mountsByTarget(array $arguments): array
{
    $mounts = [];
    foreach (optionValues($arguments, '--mount') as $mount) {
        $fields = str_getcsv($mount, ',', '"', '');
        $target = substr(current(array_filter($fields, fn (string $field): bool => str_starts_with($field, 'target='))), 7);
        $mounts[$target] = $fields;
    }

    return $mounts;
}

it('builds the whole docker run command for a policy', function () {
    $execution = dirname((new ReflectionClass(Container::class))->getFileName());

    $run = Container::run('molly-verifier:local', containerPolicy(), '/work/shop/storage/molly/7/pest-a1/sandbox-policy-1.json', ['LANG' => 'de_DE.UTF-8', 'TERM' => 'xterm', 'PATH' => '/opt/homebrew/bin', 'APP_KEY' => false], 501, 20, 125);

    expect($run['command'])->toBe([
        'docker', 'run', '--rm', '--init', '--pull', 'never', '--name', Container::name('/work/shop/storage/molly/7/pest-a1'),
        '--pids-limit', '128', '--memory', '768m', '--memory-swap', '768m',
        '--network', 'none', '--read-only', '--cap-drop', 'ALL', '--security-opt', 'no-new-privileges',
        '--user', '501:20', '--workdir', '/work/shop',
        '--env', 'HTTP_PROXY=', '--env', 'HTTPS_PROXY=', '--env', 'FTP_PROXY=', '--env', 'ALL_PROXY=', '--env', 'NO_PROXY=',
        '--env', 'http_proxy=', '--env', 'https_proxy=', '--env', 'ftp_proxy=', '--env', 'all_proxy=', '--env', 'no_proxy=',
        '--env', 'LANG=de_DE.UTF-8', '--env', 'TERM=xterm',
        '--env', 'HOME=/work/shop/storage/molly/7/pest-a1/sandbox-tmp', '--env', 'TMPDIR=/work/shop/storage/molly/7/pest-a1/sandbox-tmp', '--env', 'PWD=/work/shop',
        '--mount', 'type=bind,"source=/work/shop","target=/work/shop",readonly',
        '--mount', 'type=bind,"source=/work/molly/src/Execution","target=/work/molly/src/Execution",readonly',
        '--mount', 'type=bind,"source=/work/packages","target=/work/packages",readonly',
        '--mount', 'type=bind,"source=/work/shop/storage/molly/7/pest-a1","target=/work/shop/storage/molly/7/pest-a1"',
        '--entrypoint', 'timeout', 'molly-verifier:local', '125',
        'php', '-d', 'ffi.enable=1', $execution.'/run-sandboxed.php', '/work/shop/storage/molly/7/pest-a1/sandbox-policy-1.json',
    ]);
});

it('mounts every path read-only except the evidence directory and the writable paths', function (array $policy, array $writable) {
    $mounts = mountsByTarget(Container::run('molly-verifier:local', $policy, $policy['evidence'].'/policy.json', [], 501, 20, 60)['command']);

    expect(array_keys($mounts))->toEqualCanonicalizing(array_values(array_unique([$policy['workspace'], ...$policy['read'], $policy['evidence'], ...$policy['writable']])));
    foreach ($mounts as $target => $fields) {
        expect($fields)->toBe(['type=bind', 'source='.$target, 'target='.$target, ...(in_array($target, $writable, true) ? [] : ['readonly'])]);
    }
})->with([
    'Pest' => [containerPolicy(), ['/work/shop/storage/molly/7/pest-a1']],
    'the writer of a proposal' => [containerPolicy([
        'writable' => ['/work/shop/app/Cart.php', '/work/shop/tests/Feature/CartTest.php'],
        'read' => ['/work/shop', '/work/molly/src/Execution'],
        'evidence' => '/work/shop/storage/molly/8',
        'tmp' => '/work/shop/storage/molly/8/sandbox-tmp',
    ]), ['/work/shop/storage/molly/8', '/work/shop/app/Cart.php', '/work/shop/tests/Feature/CartTest.php']],
    'a workspace that is not among the read paths' => [containerPolicy(['read' => ['/work/molly/src/Execution']]), ['/work/shop/storage/molly/7/pest-a1']],
]);

it('mounts a path once, writable when it is also read', function () {
    $mounts = optionValues(Container::run('molly-verifier:local', containerPolicy([
        'read' => ['/work/shop', '/work/shop', '/work/shop/storage/molly/7/pest-a1', '/work/packages'],
        'writable' => ['/work/shop/storage/molly/7/pest-a1', '/work/shop/storage/molly/7/pest-a1'],
    ]), '/p.json', [], 501, 20, 60)['command'], '--mount');

    expect($mounts)->toBe([
        'type=bind,"source=/work/shop","target=/work/shop",readonly',
        'type=bind,"source=/work/packages","target=/work/packages",readonly',
        'type=bind,"source=/work/shop/storage/molly/7/pest-a1","target=/work/shop/storage/molly/7/pest-a1"',
    ]);
});

it('quotes a path that holds a comma, a quote or a letter outside ASCII', function () {
    $workspace = '/work/Läden, "neu"/shop';
    $mounts = optionValues(Container::run('molly-verifier:local', containerPolicy(['workspace' => $workspace, 'read' => [$workspace]]), '/p.json', [], 501, 20, 60)['command'], '--mount');

    expect($mounts[0])->toBe('type=bind,"source=/work/Läden, ""neu""/shop","target=/work/Läden, ""neu""/shop",readonly')
        ->and(str_getcsv($mounts[0], ',', '"', ''))->toBe(['type=bind', 'source='.$workspace, 'target='.$workspace, 'readonly']);
});

it('passes no variable of this computer but the language, the time zone and the terminal', function () {
    // Sandbox::run hands over the whole environment of the child, host values included; only the policy's env is the caller's.
    $env = optionValues(Container::run('molly-verifier:local', containerPolicy(['env' => [
        'LARAVEL_STORAGE_PATH' => '/work/shop/storage/molly/7/pest-a1/laravel/storage', 'APP_KEY' => false,
    ]]), '/p.json', [
        'PATH' => '/opt/homebrew/bin', 'HOME' => '/Users/ada', 'USER' => 'ada', 'PHPRC' => '/etc/php', 'DOCKER_HOST' => 'unix:///x.sock',
        'HTTPS_PROXY' => 'http://ada:secret@proxy:3128', 'AWS_SECRET_ACCESS_KEY' => 'k', 'APP_KEY' => false,
        'TZ' => 'Europe/Berlin', 'LC_ALL' => 'C.UTF-8', 'LC_CTYPE' => 'C.UTF-8', 'LANG' => false,
        'LARAVEL_STORAGE_PATH' => '/Users/ada/storage',
    ], 501, 20, 60)['command'], '--env');

    expect($env)->toBe([
        'HTTP_PROXY=', 'HTTPS_PROXY=', 'FTP_PROXY=', 'ALL_PROXY=', 'NO_PROXY=',
        'http_proxy=', 'https_proxy=', 'ftp_proxy=', 'all_proxy=', 'no_proxy=',
        'TZ=Europe/Berlin', 'LC_ALL=C.UTF-8', 'LC_CTYPE=C.UTF-8',
        'LARAVEL_STORAGE_PATH=/work/shop/storage/molly/7/pest-a1/laravel/storage',
        'HOME=/work/shop/storage/molly/7/pest-a1/sandbox-tmp', 'TMPDIR=/work/shop/storage/molly/7/pest-a1/sandbox-tmp', 'PWD=/work/shop',
    ])
        ->and($env)->not->toContain('PATH=/opt/homebrew/bin')
        ->and($env)->not->toContain('PHPRC=/etc/php');
});

it('passes the variables of its caller after the allowlisted ones, and keeps its own proxies, HOME, TMPDIR and PWD', function () {
    $env = optionValues(Container::run('molly-verifier:local', containerPolicy(['env' => [
        'LARAVEL_STORAGE_PATH' => '/work/shop/storage/molly/7/pest-a1/laravel/storage',
        'APP_KEY' => false,
        'HTTPS_PROXY' => 'http://proxy.example:3128',
        'no_proxy' => '*',
        'HOME' => '/work/elsewhere',
        'TMPDIR' => '/work/elsewhere',
        'PWD' => '/work/elsewhere',
        'APP_CONFIG_CACHE' => '/work/shop/storage/molly/7/pest-a1/laravel/bootstrap/cache/config.php',
    ]]), '/p.json', ['LANG' => 'de_DE.UTF-8', 'PATH' => '/opt/homebrew/bin', 'PHPRC' => '/etc/php'], 501, 20, 60)['command'], '--env');

    expect($env)->toBe([
        'HTTP_PROXY=', 'HTTPS_PROXY=', 'FTP_PROXY=', 'ALL_PROXY=', 'NO_PROXY=',
        'http_proxy=', 'https_proxy=', 'ftp_proxy=', 'all_proxy=', 'no_proxy=',
        'LANG=de_DE.UTF-8',
        'LARAVEL_STORAGE_PATH=/work/shop/storage/molly/7/pest-a1/laravel/storage',
        'APP_CONFIG_CACHE=/work/shop/storage/molly/7/pest-a1/laravel/bootstrap/cache/config.php',
        'HOME=/work/shop/storage/molly/7/pest-a1/sandbox-tmp', 'TMPDIR=/work/shop/storage/molly/7/pest-a1/sandbox-tmp', 'PWD=/work/shop',
    ]);
});

it('runs the command with the PHP of the image and says that the network is cut off', function () {
    $policy = containerPolicy();

    expect(Container::run('molly-verifier:local', $policy, '/p.json', [], 501, 20, 60)['policy'])->toBe([
        ...$policy,
        'network_cut_off' => true,
        'command' => ['php', 'vendor/bin/pest', '--log-junit', '/work/shop/storage/molly/7/pest-a1/junit.xml', 'tests/Feature/CartTest.php'],
    ]);
});

it('names a container after the evidence directory of its command', function () {
    expect(Container::name('/work/shop/storage/molly/7/pest-a1'))->toBe('molly-'.substr(hash('sha256', '/work/shop/storage/molly/7/pest-a1'), 0, 24))
        ->and(Container::name('/work/shop/storage/molly/7/pest-a1/'))->toBe(Container::name('/work/shop/storage/molly/7/pest-a1'))
        ->and(Container::name('/work/shop/storage/molly/7/pest-b2'))->not->toBe(Container::name('/work/shop/storage/molly/7/pest-a1'))
        ->and(Container::name('/work/shop/storage/molly/7/pest-a1'))->toMatch('/^molly-[0-9a-f]{24}$/');
});
