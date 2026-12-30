<?php

namespace Sifrious\Molly\Screens;

use Illuminate\Support\Facades\File;
use RuntimeException;
use Sifrious\Molly\Workspace\Directory;
use Symfony\Component\Process\Process;

final readonly class TargetApp
{
    private const PASSED_THROUGH = ['PATH', 'USER', 'LOGNAME', 'SHELL', 'SystemRoot'];

    private const RESERVED = [
        'APP_ENV', 'APP_KEY', 'APP_URL', 'APP_DEBUG', 'DB_CONNECTION', 'DB_DATABASE', 'DB_URL', 'DATABASE_URL', 'DB_HOST',
        'APP_CONFIG_CACHE', 'APP_EVENTS_CACHE', 'APP_PACKAGES_CACHE', 'APP_ROUTES_CACHE', 'APP_SERVICES_CACHE',
        'LARAVEL_STORAGE_PATH', 'VIEW_COMPILED_PATH', 'SESSION_DRIVER', 'SESSION_EXPIRE_ON_CLOSE', 'SESSION_SECURE_COOKIE', 'SESSION_DOMAIN', 'TMPDIR',
        'HTTP_PROXY', 'HTTPS_PROXY', 'http_proxy', 'https_proxy', 'PHP_INI_SCAN_DIR', 'PATH', 'HOME',
    ];

    public function __construct(
        public string $root,
        public string $directory,
        private ScreenPlan $plan,
        private Confinement $confinement,
    ) {}

    public static function reserves(string $name): bool
    {
        return in_array($name, self::RESERVED, true) || str_starts_with($name, 'MOLLY_');
    }

    public function prepare(): void
    {
        foreach (['cache', 'tmp', 'home', 'storage/app/public', 'storage/app/private', 'storage/logs', 'storage/framework/views', 'storage/framework/cache/data', 'storage/framework/sessions'] as $path) {
            Directory::ensure($this->directory.'/'.$path);
        }
        File::put($this->database(), '');
        $this->artisan(['package:discover']);
        $this->addProbe();
    }

    public function copyTo(string $directory): self
    {
        File::deleteDirectory($directory);
        File::copyDirectory($this->directory, $directory) || throw new RuntimeException('SCREEN_STATE_COPY_FAILED: Molly could not copy '.$this->directory.' to '.$directory.'.');
        $copy = new self($this->root, $directory, $this->plan, $this->confinement);
        File::delete([$directory.'/cache/packages.php', $directory.'/cache/services.php']);
        File::cleanDirectory($directory.'/storage/framework/views');
        File::copy($this->directory.'/cache/packages.php', $directory.'/cache/packages.php');

        return $copy;
    }

    public function database(): string
    {
        return $this->directory.'/database.sqlite';
    }

    /** @param  list<string>  $arguments */
    public function artisan(array $arguments, int $timeout = 600): string
    {
        $process = new Process(
            $this->confinement->wrap([...$this->php(), 'artisan', ...$arguments, '--no-interaction', '--no-ansi'], $this->root, $this->directory),
            $this->root,
            $this->environment(null),
            timeout: $timeout,
        );
        $process->run();
        if (! $process->isSuccessful()) {
            $output = trim($process->getErrorOutput()."\n".$process->getOutput());
            throw new RuntimeException('SCREEN_COMMAND_FAILED: php artisan '.implode(' ', $arguments).' exited '.$process->getExitCode().' in '.$this->root.'. '.mb_substr($output, 0, 2000));
        }

        return $process->getOutput();
    }

    /** @return array{command: list<string>, cwd: string, env: array<string, string>, port: int} */
    public function server(int $port): array
    {
        $router = $this->root.'/vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php';
        $environment = $this->environment($port);
        foreach (self::PASSED_THROUGH as $name) {
            $environment[$name] ??= getenv($name);
        }

        return [
            'command' => $this->confinement->wrap([...$this->php(), '-S', '127.0.0.1:'.$port, $router], $this->root, $this->directory, $port),
            'cwd' => $this->root.'/public',
            'env' => array_filter($environment, is_string(...)),
            'port' => $port,
        ];
    }

    /** Another program can hold the loopback port a visit would serve the app on. */
    public static function requireFreePort(int $port): void
    {
        $socket = @stream_socket_server('tcp://127.0.0.1:'.$port);
        if ($socket === false) {
            throw new RuntimeException('SCREEN_PORT_BUSY: Another program holds 127.0.0.1:'.$port.'. Choose another range with --port.');
        }
        fclose($socket);
    }

    public static function url(int $port): string
    {
        return 'http://127.0.0.1:'.$port;
    }

    private function addProbe(): void
    {
        $path = $this->directory.'/cache/packages.php';
        $manifest = trim((string) @file_get_contents($path));
        $prefix = '<?php return ';
        str_starts_with($manifest, $prefix) && str_ends_with($manifest, ';') || throw new RuntimeException('SCREEN_PROBE_FAILED: '.$this->root.' did not write a package manifest Molly can extend. Molly supports Laravel 12 and 13.');
        $probe = var_export(dirname(__DIR__, 2).'/resources/screens/probe.php', true);
        File::put($path, '<?php require_once '.$probe.'; return array_merge('.substr($manifest, strlen($prefix), -1).", ['sifrious/molly-screen-probe' => ['providers' => ['Sifrious\\\\Molly\\\\Screens\\\\Probe\\\\ScreenProbe']]]);");
    }

    /** @return list<string> */
    private function php(): array
    {
        return [PHP_BINARY, '-d', 'variables_order=EGPCS', '-d', 'memory_limit=1G', '-d', 'sys_temp_dir='.$this->directory.'/tmp', '-d', 'upload_tmp_dir='.$this->directory.'/tmp', '-d', 'opcache.lockfile_path='.$this->directory.'/tmp', '-d', 'opcache.validate_timestamps=1', '-d', 'opcache.revalidate_freq=0'];
    }

    /** @return array<string, string|false> */
    private function environment(?int $port): array
    {
        $inherited = array_fill_keys(array_keys([...$_SERVER, ...$_ENV, ...getenv()]), false);
        foreach (self::PASSED_THROUGH as $name) {
            unset($inherited[$name]);
        }
        $inherited = array_filter($inherited, fn (string|int $name): bool => is_string($name), ARRAY_FILTER_USE_KEY);

        return [
            ...$inherited,
            'CACHE_STORE' => 'array',
            'QUEUE_CONNECTION' => 'sync',
            'MAIL_MAILER' => 'array',
            'BROADCAST_CONNECTION' => 'null',
            'LOG_CHANNEL' => 'single',
            'FILESYSTEM_DISK' => 'local',
            'BCRYPT_ROUNDS' => '4',
            ...$this->plan->environment,
            'APP_ENV' => 'testing',
            'APP_DEBUG' => 'false',
            'APP_KEY' => 'base64:'.base64_encode(hash('sha256', 'molly-screens', true)),
            'APP_URL' => self::url($port ?? 80),
            'DB_CONNECTION' => 'sqlite',
            'DB_DATABASE' => $this->database(),
            'DB_URL' => '',
            'DATABASE_URL' => '',
            'DB_HOST' => '127.0.0.1',
            'APP_CONFIG_CACHE' => $this->directory.'/cache/config.php',
            'APP_EVENTS_CACHE' => $this->directory.'/cache/events.php',
            'APP_PACKAGES_CACHE' => $this->directory.'/cache/packages.php',
            'APP_ROUTES_CACHE' => $this->directory.'/cache/routes.php',
            'APP_SERVICES_CACHE' => $this->directory.'/cache/services.php',
            'LARAVEL_STORAGE_PATH' => $this->directory.'/storage',
            'VIEW_COMPILED_PATH' => $this->directory.'/storage/framework/views',
            'SESSION_DRIVER' => 'file',
            'SESSION_EXPIRE_ON_CLOSE' => 'true',
            'SESSION_SECURE_COOKIE' => 'false',
            'SESSION_DOMAIN' => '',
            'HOME' => $this->directory.'/home',
            'TMPDIR' => $this->directory.'/tmp',
            'HTTP_PROXY' => 'http://127.0.0.1:9',
            'HTTPS_PROXY' => 'http://127.0.0.1:9',
            'http_proxy' => 'http://127.0.0.1:9',
            'https_proxy' => 'http://127.0.0.1:9',
            'MOLLY_SCREEN_CLOCK' => $this->plan->clock,
        ];
    }
}
