<?php

use Illuminate\Support\Str;
use Sifrious\Molly\Execution\Container;

/** A policy whose paths may hold `.`, `..` or repeated slashes, as Sandbox::run writes them for a workspace under /work. */
function unnormalizedPolicy(array $changes = []): array
{
    return [
        'workspace' => '/work/shop',
        'writable' => ['/work/shop/storage/molly/7/pest-a1'],
        'read' => ['/work/shop', '/work/molly/src/Execution'],
        'evidence' => '/work/shop/storage/molly/7/pest-a1',
        'tmp' => '/work/shop/storage/molly/7/pest-a1/sandbox-tmp',
        'command' => ['/opt/homebrew/bin/php', 'vendor/bin/pest', 'tests/Feature/CartTest.php'],
        ...$changes,
    ];
}

/** @return list<string> the --mount values of a docker run command, in their order */
function mountValues(array $command): array
{
    $values = [];
    foreach ($command as $index => $argument) {
        if ($argument === '--mount') {
            $values[] = $command[$index + 1];
        }
    }

    return $values;
}

/** @return list<string> the target of every --mount value, in their order */
function mountTargets(array $command): array
{
    return array_map(
        fn (string $mount): string => substr(current(array_filter(str_getcsv($mount, ',', '"', ''), fn (string $field): bool => str_starts_with($field, 'target='))), 7),
        mountValues($command),
    );
}

it('gives each mount target once when a path with .. names the workspace after normalization', function () {
    $run = Container::run('molly-verifier:local', unnormalizedPolicy([
        'read' => ['/work/shop/../shop', '/work/molly/src/Execution'],
        'writable' => ['/work/x/../shop', '/work/shop/storage/molly/7/../7/pest-a1'],
        'evidence' => '/work/shop/storage/../storage/molly/7/pest-a1',
    ]), '/p.json', [], 501, 20, 60);

    expect(mountValues($run['command']))->toBe([
        'type=bind,"source=/work/molly/src/Execution","target=/work/molly/src/Execution",readonly',
        'type=bind,"source=/work/shop/storage/molly/7/pest-a1","target=/work/shop/storage/molly/7/pest-a1"',
        'type=bind,"source=/work/shop","target=/work/shop"',
    ])
        ->and(mountTargets($run['command']))->toBe(array_unique(mountTargets($run['command'])))
        ->and($run['policy']['workspace'])->toBe('/work/shop')
        ->and($run['policy']['evidence'])->toBe('/work/shop/storage/molly/7/pest-a1');
});

it('normalizes . segments and repeated slashes in every path the mounts and the policy use', function () {
    $run = Container::run('molly-verifier:local', unnormalizedPolicy([
        'workspace' => '/work//shop/.',
        'read' => ['/work/./shop//', '/work/molly//src/./Execution/'],
        'writable' => ['/work//shop/./storage/molly/7/pest-a1/'],
        'evidence' => '/work/shop//storage/./molly/7/pest-a1/',
        'tmp' => '/work/shop/storage//molly/7/pest-a1/./sandbox-tmp',
    ]), '/p.json', [], 501, 20, 60);

    expect(mountValues($run['command']))->toBe([
        'type=bind,"source=/work/shop","target=/work/shop",readonly',
        'type=bind,"source=/work/molly/src/Execution","target=/work/molly/src/Execution",readonly',
        'type=bind,"source=/work/shop/storage/molly/7/pest-a1","target=/work/shop/storage/molly/7/pest-a1"',
    ])
        ->and(array_slice($run['command'], array_search('--workdir', $run['command'], true) + 1, 1))->toBe(['/work/shop'])
        ->and(in_array('PWD=/work/shop', $run['command'], true))->toBeTrue()
        ->and(in_array('HOME=/work/shop/storage/molly/7/pest-a1/sandbox-tmp', $run['command'], true))->toBeTrue()
        ->and($run['policy']['tmp'])->toBe('/work/shop/storage/molly/7/pest-a1/sandbox-tmp');
});

it('keeps a path that only shares a prefix with another path as a separate mount', function () {
    $targets = mountTargets(Container::run('molly-verifier:local', unnormalizedPolicy([
        'read' => ['/work/shop', '/work/shop2/../shop-old'],
        'writable' => ['/work/shop/storage/molly/7/pest-a1/../pest-b'],
        'evidence' => '/work/shop/storage/molly/7/pest-a1',
    ]), '/p.json', [], 501, 20, 60)['command']);

    expect($targets)->toBe(['/work/shop', '/work/shop-old', '/work/shop/storage/molly/7/pest-a1', '/work/shop/storage/molly/7/pest-b'])
        ->and($targets)->toBe(array_unique($targets));
});

it('resolves an existing path through its symbolic link, so a link to the workspace is not a second mount', function () {
    $root = realpath(sys_get_temp_dir()).'/molly-mount-'.Str::uuid();
    mkdir($root.'/shop/storage/molly/7/pest-a1', 0700, true);
    symlink($root.'/shop', $root.'/link');

    try {
        $run = Container::run('molly-verifier:local', unnormalizedPolicy([
            'workspace' => $root.'/shop',
            'read' => [$root.'/link', $root.'/shop'],
            'writable' => [$root.'/link/storage/molly/7/pest-a1'],
            'evidence' => $root.'/link/storage/molly/7/pest-a1',
            'tmp' => $root.'/link/storage/molly/7/pest-a1/sandbox-tmp',
        ]), '/p.json', [], 501, 20, 60);
    } finally {
        unlink($root.'/link');
        exec('rm -rf '.escapeshellarg($root));
    }

    expect(mountTargets($run['command']))->toBe([$root.'/shop', $root.'/shop/storage/molly/7/pest-a1'])
        ->and($run['policy']['evidence'])->toBe($root.'/shop/storage/molly/7/pest-a1');
});

it('leaves a canonical policy with the same paths and the same mounts', function () {
    $root = realpath(sys_get_temp_dir()).'/molly-mount-'.Str::uuid();
    mkdir($root.'/shop/storage/molly/7/pest-a1', 0700, true);

    try {
        $policy = [
            'workspace' => $root.'/shop',
            'writable' => [$root.'/shop/storage/molly/7/pest-a1'],
            'read' => [$root.'/shop', $root.'/shop/vendor'],
            'evidence' => $root.'/shop/storage/molly/7/pest-a1',
            'tmp' => $root.'/shop/storage/molly/7/pest-a1/sandbox-tmp',
            'command' => ['php', 'vendor/bin/pest'],
        ];
        $run = Container::run('molly-verifier:local', $policy, '/p.json', [], 501, 20, 60);
    } finally {
        exec('rm -rf '.escapeshellarg($root));
    }

    expect($run['policy'])->toBe([...$policy, 'network_cut_off' => true, 'command' => ['php', 'vendor/bin/pest']])
        ->and(mountValues($run['command']))->toBe([
            'type=bind,"source='.$root.'/shop","target='.$root.'/shop",readonly',
            'type=bind,"source='.$root.'/shop/vendor","target='.$root.'/shop/vendor",readonly',
            'type=bind,"source='.$root.'/shop/storage/molly/7/pest-a1","target='.$root.'/shop/storage/molly/7/pest-a1"',
        ]);
});

it('names the container of an evidence directory with .. the same as the directory itself', function () {
    expect(Container::name('/work/shop/storage/molly/7/../7/pest-a1'))->toBe(Container::name('/work/shop/storage/molly/7/pest-a1'))
        ->and(Container::name('/work//shop/./storage/molly/7/pest-a1/'))->toBe(Container::name('/work/shop/storage/molly/7/pest-a1'))
        ->and(Container::name('/work/shop/storage/molly/7/pest-b2'))->not->toBe(Container::name('/work/shop/storage/molly/7/pest-a1'));
});
