<?php

/*
 * M02.4, Bloom interface: bin/molly-bloom-plugin-register is stopped with kill -9 partway, and the
 * next run finishes the install. Both tests run the real script against the committed
 * Surfaces.bundle and an empty plugin folder. enabled.json is the marker Bloom reads, so it may
 * list sifrious.molly only when the copy is complete, and it is never left half written.
 */

use Symfony\Component\Process\Exception\ProcessSignaledException;
use Symfony\Component\Process\Process;

function registerBloomPlugin(string $scratch, string $path): Process
{
    $root = dirname(__DIR__, 2);
    $process = new Process(['bash', $root.'/bin/molly-bloom-plugin-register'], $root, [
        'PATH' => $path,
        'BLOOM_APP' => $scratch.'/Bloom Dev.app',
        'BLOOM_PLUGINS_DIR' => $scratch.'/Plugins',
        'HOME' => $scratch,
        'LANG' => 'C',
    ]);
    $process->setTimeout(60);
    try {
        $process->run();
    } catch (ProcessSignaledException) {
        // The caller reads the signal from the process.
    }

    return $process;
}

beforeEach(function (): void {
    $this->scratch = sys_get_temp_dir().'/molly-register-interrupted-'.bin2hex(random_bytes(4));
    mkdir($this->scratch.'/Bloom Dev.app', 0755, true);
    mkdir($this->scratch.'/Plugins', 0755, true);
    mkdir($this->scratch.'/bin', 0755, true);
    $this->enabled = $this->scratch.'/Plugins/enabled.json';
    file_put_contents($this->enabled, "[\n  \"com.example.other\"\n]\n");
});

afterEach(function (): void {
    (new Process(['rm', '-rf', $this->scratch]))->run();
});

it('finishes the Bloom plugin install on the next run after kill -9 while Surfaces.bundle is copied', function (): void {
    $source = dirname(__DIR__, 2).'/bloom-plugin';
    $installed = $this->scratch.'/Plugins/sifrious.molly';
    $path = getenv('PATH') ?: '/usr/bin:/bin';
    $before = file_get_contents($this->enabled);
    // cp stands in for the moment of the kill only: it copies part of the bundle, then sends
    // SIGKILL to the install script, so no trap or cleanup of the script runs.
    file_put_contents($this->scratch.'/bin/cp', <<<'SH'
#!/bin/sh
if [ "$1" = "-R" ]; then
  /bin/mkdir -p "$3/Contents"
  /bin/cp "$2/Contents/Info.plist" "$3/Contents/Info.plist"
  kill -9 "$PPID"
  exit 0
fi
exec /bin/cp "$@"
SH);
    chmod($this->scratch.'/bin/cp', 0755);

    $killed = registerBloomPlugin($this->scratch, $this->scratch.'/bin'.PATH_SEPARATOR.$path);

    expect($killed->hasBeenSignaled())->toBeTrue('The install was not killed while it copied Surfaces.bundle: '.$killed->getErrorOutput())
        ->and($killed->getTermSignal())->toBe(SIGKILL)
        ->and(is_file($installed.'/Surfaces.bundle/Contents/Info.plist'))->toBeTrue()
        ->and(is_file($installed.'/Surfaces.bundle/Contents/MacOS/MollySurfaces'))->toBeFalse()
        ->and(file_get_contents($this->enabled))->toBe($before);

    $again = registerBloomPlugin($this->scratch, $path);

    expect($again->getExitCode())->toBe(0, $again->getErrorOutput())
        ->and(hash_file('sha256', $installed.'/Surfaces.bundle/Contents/MacOS/MollySurfaces'))->toBe(hash_file('sha256', $source.'/Surfaces.bundle/Contents/MacOS/MollySurfaces'))
        ->and(file_get_contents($installed.'/Surfaces.bundle/Contents/Info.plist'))->toBe(file_get_contents($source.'/Surfaces.bundle/Contents/Info.plist'))
        ->and(file_get_contents($installed.'/plugin.json'))->toBe(file_get_contents($source.'/plugin.json'))
        ->and(json_decode(file_get_contents($this->enabled), true))->toBe(['com.example.other', 'sifrious.molly']);
})->skip(PHP_OS_FAMILY !== 'Darwin', 'The Bloom plugin installs on macOS only.');

it('replaces enabled.json by rename, so an interrupted write leaves the previous file whole', function (): void {
    $before = file_get_contents($this->enabled);
    $open = fopen($this->enabled, 'r');

    $process = registerBloomPlugin($this->scratch, getenv('PATH') ?: '/usr/bin:/bin');

    // A handle opened before the write still reads the complete previous file: the script never
    // truncated enabled.json in place, so a kill mid-write cannot leave half a list for Bloom.
    expect($process->getExitCode())->toBe(0, $process->getErrorOutput())
        ->and(stream_get_contents($open))->toBe($before)
        ->and(json_decode(file_get_contents($this->enabled), true))->toBe(['com.example.other', 'sifrious.molly'])
        ->and(array_values(array_diff(scandir($this->scratch.'/Plugins'), ['.', '..'])))->toBe(['enabled.json', 'sifrious.molly']);
    fclose($open);
})->skip(PHP_OS_FAMILY !== 'Darwin', 'The Bloom plugin installs on macOS only.');
