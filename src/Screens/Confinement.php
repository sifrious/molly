<?php

namespace Sifrious\Molly\Screens;

use RuntimeException;
use Symfony\Component\Process\ExecutableFinder;

final readonly class Confinement
{
    private function __construct(public string $kind, private ?string $executable) {}

    public static function detect(bool $allowUnconfined): self
    {
        $executable = PHP_OS_FAMILY === 'Darwin' ? (new ExecutableFinder)->find('sandbox-exec') : null;
        if ($executable === null && ! $allowUnconfined) {
            throw new RuntimeException('SCREEN_SANDBOX_UNAVAILABLE: Molly uses sandbox-exec on macOS to keep a captured app away from the network, its .env file and your checkout, and this host does not have it. Set MOLLY_SANDBOX_ALLOW_UNSAFE=true to capture without it in a checkout you trust.');
        }

        return new self($executable === null ? 'none' : 'sandbox-exec', $executable);
    }

    /**
     * @param  list<string>  $command
     * @return list<string>
     */
    public function wrap(array $command, string $root, string $writable, ?int $port = null): array
    {
        if ($this->executable === null) {
            return $command;
        }
        $quote = fn (string $path): string => '"'.addcslashes($path, '"\\').'"';
        $home = (string) realpath((string) getenv('HOME'));
        $readable = array_map(fn (string $path): string => '(subpath '.$quote($path).')', $this->readable($root, $writable));
        $profile = '(version 1)(allow default)'
            .'(deny network*)'
            .($port === null ? '' : '(allow network-bind (local ip "localhost:'.$port.'"))(allow network-inbound (local ip "localhost:'.$port.'"))')
            .'(deny file-write*)(allow file-write* (subpath '.$quote($writable).') (literal "/dev/null") (literal "/dev/tty") (literal "/dev/dtracehelper"))'
            .($home === '' || $home === '/' ? '' : '(deny file-read-data (subpath '.$quote($home).'))(allow file-read-data '.implode(' ', $readable).')')
            .'(deny file-read-data (regex #"^'.str_replace('"', '', preg_quote($root, '"')).'/\.env(\..*)?$"))';

        return [$this->executable, '-p', $profile, ...$command];
    }

    /**
     * The app, Molly, PHP, and Composer packages linked from elsewhere. The rest of the home directory stays closed.
     *
     * @return list<string>
     */
    private function readable(string $root, string $writable): array
    {
        $linked = array_filter(glob($root.'/vendor/*/*', GLOB_ONLYDIR) ?: [], is_link(...));
        $ini = php_ini_loaded_file();

        return array_values(array_unique(array_filter([
            $root,
            $writable,
            (string) realpath(dirname(__DIR__, 2)),
            (string) realpath(dirname(PHP_BINARY)),
            $ini === false ? '' : dirname((string) realpath($ini)),
            ...array_map(fn (string $path): string => (string) realpath($path), $linked),
        ])));
    }
}
