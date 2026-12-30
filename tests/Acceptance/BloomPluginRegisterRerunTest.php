<?php

/*
 * M02.3 for Bloom: bin/molly-bloom-plugin-register is the plugin's setup entry point. Running it
 * a second time must exit 0 and leave the installed plugin, enabled.json, and every other plugin
 * as the first run left them. The test runs the real script with the committed Surfaces.bundle
 * and the real otool, strings, and PlistBuddy, so it needs macOS.
 */

use Symfony\Component\Process\Process;

it('exits 0 on a second run and leaves the installed plugin and enabled.json unchanged', function () {
    $root = dirname(__DIR__, 2);
    $scratch = sys_get_temp_dir().'/molly-register-rerun-'.bin2hex(random_bytes(4));
    $plugins = $scratch.'/Plugins';
    mkdir($scratch.'/Bloom Dev.app', 0755, true);
    mkdir($plugins.'/bloom.hello', 0755, true);
    file_put_contents($plugins.'/bloom.hello/plugin.json', '{"id": "bloom.hello"}');
    file_put_contents($plugins.'/enabled.json', '["bloom.hello"]');

    $register = function () use ($root, $scratch, $plugins): Process {
        $process = new Process(['bash', $root.'/bin/molly-bloom-plugin-register'], $root, [
            'BLOOM_APP' => $scratch.'/Bloom Dev.app',
            'BLOOM_PLUGINS_DIR' => $plugins,
            'HOME' => $scratch,
            'LANG' => 'C',
        ]);
        $process->setTimeout(60);
        $process->run();

        return $process;
    };
    $installed = function () use ($plugins): array {
        $files = [];
        foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator($plugins, FilesystemIterator::SKIP_DOTS)) as $file) {
            $files[substr($file->getPathname(), strlen($plugins) + 1)] = hash_file('sha256', $file->getPathname());
        }
        ksort($files);

        return $files;
    };

    try {
        $first = $register();
        expect($first->getExitCode())->toBe(0, $first->getErrorOutput());
        $before = $installed();

        $second = $register();
        expect($second->getExitCode())->toBe(0, $second->getErrorOutput())
            ->and($second->getOutput())->toContain('sifrious.molly was already listed in '.$plugins.'/enabled.json')
            ->and($installed())->toBe($before)
            ->and(json_decode(file_get_contents($plugins.'/enabled.json'), true))->toBe(['bloom.hello', 'sifrious.molly'])
            ->and(file_get_contents($plugins.'/bloom.hello/plugin.json'))->toBe('{"id": "bloom.hello"}')
            ->and(array_keys($before))->toBe([
                'bloom.hello/plugin.json',
                'enabled.json',
                'sifrious.molly/Surfaces.bundle/Contents/Info.plist',
                'sifrious.molly/Surfaces.bundle/Contents/MacOS/MollySurfaces',
                'sifrious.molly/plugin.json',
            ])
            ->and($before['sifrious.molly/plugin.json'])->toBe(hash_file('sha256', $root.'/bloom-plugin/plugin.json'));
    } finally {
        (new Process(['rm', '-rf', $scratch]))->run();
    }
})->skip(PHP_OS_FAMILY !== 'Darwin', 'Bloom and the tools that read its Mach-O bundle exist on macOS only.');
