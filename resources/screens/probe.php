<?php

namespace Sifrious\Molly\Screens\Probe;

use Carbon\Carbon;
use Carbon\CarbonImmutable;
use Closure;
use Faker\Generator as FakerGenerator;
use Illuminate\Contracts\Debug\ExceptionHandler;
use Illuminate\Contracts\Foundation\Application;
use Illuminate\Cookie\Middleware\AddQueuedCookiesToResponse;
use Illuminate\Cookie\Middleware\EncryptCookies;
use Illuminate\Database\Connection;
use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Foundation\Console\ClosureCommand;
use Illuminate\Foundation\Exceptions\Handler as FoundationExceptionHandler;
use Illuminate\Foundation\Http\Events\RequestHandled;
use Illuminate\Hashing\BcryptHasher;
use Illuminate\Hashing\HashManager;
use Illuminate\Http\Client\Factory as HttpFactory;
use Illuminate\Http\Request;
use Illuminate\Routing\Events\RouteMatched;
use Illuminate\Routing\Route as RoutingRoute;
use Illuminate\Routing\RouteCollectionInterface;
use Illuminate\Session\Middleware\StartSession;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Event;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Facades\Vite;
use Illuminate\Support\ServiceProvider;
use Illuminate\Support\Str;
use Illuminate\View\View;
use Ramsey\Uuid\Uuid;
use ReflectionClass;
use ReflectionFunction;
use RuntimeException;
use SensitiveParameter;
use Symfony\Component\Finder\Finder;
use Symfony\Component\Uid\Ulid;
use Throwable;

class ScreenProbe extends ServiceProvider
{
    /** @var array<string, true> */
    private array $views = [];

    private const GENERATED = ['.molly/', 'bootstrap/cache/', 'node_modules/', 'storage/', 'vendor/'];

    /** @var array<string, true> */
    private array $viewFiles = [];

    /** @var array<string, array{connection: Connection, tables: array<string, true>}> */
    private array $queried = [];

    /** @var list<string>|null */
    private ?array $loadedBeforeRoute = null;

    private ?string $trace = null;

    private ?Throwable $exception = null;

    public function register(): void
    {
        $clock = CarbonImmutable::parse((string) getenv('MOLLY_SCREEN_CLOCK'));
        Carbon::setTestNow($clock);
        CarbonImmutable::setTestNow($clock);
        mt_srand(1);
        $this->requirePrivateDatabase();
        $this->app->runningInConsole() ? $this->repeatRandomValues() : $this->repeatRequestIdentifiers();
        $this->app->afterResolving(HttpFactory::class, fn (HttpFactory $http) => $http->preventStrayRequests());
    }

    private function repeatRequestIdentifiers(): void
    {
        $uri = (string) ($_SERVER['REQUEST_URI'] ?? '');
        $file = storage_path('molly-requests/'.hash('sha256', $uri));
        is_dir(dirname($file)) || mkdir(dirname($file), 0700, true);
        $number = (int) @file_get_contents($file) + 1;
        file_put_contents($file, (string) $number);
        $this->trace = hash('sha256', $uri).'-'.$number.'.json';
        $bytes = $this->repeatableBytes('request '.$number.' '.$uri);
        $this->repeatIdentifiers($bytes);
        $this->repeatStrings($bytes);
    }

    private function repeatableBytes(string $scope): Closure
    {
        $counter = 0;

        return function (string $purpose) use (&$counter, $scope): string {
            return hash('sha256', $scope.':'.$purpose.':'.$counter++, true);
        };
    }

    private function repeatIdentifiers(Closure $bytes): void
    {
        $issued = 0;
        $ordered = function (string $purpose) use ($bytes, &$issued): string {
            return substr(pack('J', Carbon::getTestNow()->getTimestampMs() + $issued++), 2).substr($bytes($purpose), 0, 10);
        };
        Str::createUuidsUsing(fn () => Uuid::fromBytes(substr_replace(substr_replace($ordered('uuid'), "\x77", 6, 1), "\x87", 8, 1)));
        Str::createUlidsUsing(fn () => Ulid::fromBinary($ordered('ulid')));
    }

    private function repeatStrings(Closure $bytes): void
    {
        Str::createRandomStringsUsing(function (int $length) use ($bytes): string {
            $characters = '';
            while (strlen($characters) < $length) {
                $characters .= bin2hex($bytes('string'));
            }

            return substr($characters, 0, $length);
        });
    }

    private function repeatRandomValues(): void
    {
        $bytes = $this->repeatableBytes('state');
        $this->repeatIdentifiers($bytes);
        $this->repeatStrings($bytes);
        $this->app->afterResolving(FakerGenerator::class, fn (FakerGenerator $faker) => $faker->seed(1));
        $this->app->afterResolving('hash', fn (HashManager $hash) => $hash->extend('bcrypt', fn () => new class(['rounds' => 4]) extends BcryptHasher
        {
            public function make(#[SensitiveParameter] $value, array $options = [])
            {
                return crypt($value, '$2y$04$'.substr(strtr(base64_encode(hash('sha256', $value, true)), '+=', './'), 0, 21).'.');
            }
        }));
    }

    private function requirePrivateDatabase(): void
    {
        $config = $this->app->make('config');
        $default = (string) $config->get('database.default');
        $expected = (string) getenv('DB_DATABASE');
        if ($expected === '' || $config->get("database.connections.$default.driver") !== 'sqlite' || $config->get("database.connections.$default.database") !== $expected) {
            throw new RuntimeException('SCREEN_DATABASE_NOT_PRIVATE: config/database.php does not use DB_CONNECTION and DB_DATABASE, so this app would open its own database. Molly stopped before running anything.');
        }
        foreach ((array) $config->get('database.connections') as $name => $connection) {
            if (($connection['driver'] ?? null) !== 'sqlite') {
                $config->set("database.connections.$name", [...$connection, 'url' => null, 'host' => '127.0.0.1', 'port' => 9]);
            }
        }
    }

    public function boot(): void
    {
        $this->app->booted(function (): void {
            $this->useBuiltAssets();
            $this->recordViews();
            $this->recordSources();
            $this->describeResponses();
            $this->registerProbeRoutes();
            $this->registerInventoryCommand();
        });
    }

    private function useBuiltAssets(): void
    {
        Vite::useHotFile(storage_path('molly-no-hot-file'));
    }

    private function recordViews(): void
    {
        Event::listen('composing: *', function (string $event, array $payload): void {
            $this->views[$this->relativeName(substr($event, strlen('composing: ')))] = true;
            if (($payload[0] ?? null) instanceof View) {
                $this->viewFiles[$payload[0]->getPath()] = true;
            }
        });
    }

    private function recordSources(): void
    {
        Event::listen(RouteMatched::class, function (): void {
            $this->loadedBeforeRoute ??= get_included_files();
        });
        DB::listen(function (QueryExecuted $query): void {
            if ($this->loadedBeforeRoute === null || preg_match_all('/\b(?:from|join|into|update)\s+"([^"]+)"/i', $query->sql, $matches) === 0) {
                return;
            }
            $this->queried[$query->connectionName] ??= ['connection' => $query->connection, 'tables' => []];
            $this->queried[$query->connectionName]['tables'] += array_fill_keys($matches[1], true);
        });
    }

    private function writeTrace(?RoutingRoute $route): void
    {
        if ($this->trace === null) {
            return;
        }
        $directory = storage_path('molly-requests/traces');
        is_dir($directory) || mkdir($directory, 0700, true);
        $roles = ['controller' => $this->handlerFiles($route), 'view' => array_keys($this->viewFiles)];
        $roles['class'] = array_diff(get_included_files(), $this->loadedBeforeRoute ?? get_included_files(), ...array_values($roles));
        file_put_contents($directory.'/'.$this->trace, json_encode([
            'files' => array_map($this->projectFiles(...), $roles),
            'tables' => $this->queriedTables(),
        ], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES));
    }

    /** @return list<string> */
    private function handlerFiles(?RoutingRoute $route): array
    {
        $uses = $route?->getAction('uses');
        $file = match (true) {
            $uses instanceof Closure => (new ReflectionFunction($uses))->getFileName(),
            is_string($uses) && class_exists($class = Str::before($uses, '@')) => (new ReflectionClass($class))->getFileName(),
            default => false,
        };

        return $file === false ? [] : [$file];
    }

    /**
     * @param  array<string>  $files
     * @return list<string>
     */
    private function projectFiles(array $files): array
    {
        $base = realpath($this->app->basePath()).'/';
        $paths = [];
        foreach ($files as $file) {
            $real = (string) realpath($file);
            $path = str_starts_with($real, $base) ? substr($real, strlen($base)) : '';
            if ($path !== '' && ! Str::startsWith($path, self::GENERATED)) {
                $paths[$path] = true;
            }
        }
        ksort($paths, SORT_STRING);

        return array_map(strval(...), array_keys($paths));
    }

    /** @return list<string> */
    private function queriedTables(): array
    {
        $tables = [];
        foreach ($this->queried as ['connection' => $connection, 'tables' => $names]) {
            $existing = $connection->getPdo()->query("select name from sqlite_master where type = 'table'")->fetchAll(\PDO::FETCH_COLUMN);
            $tables += array_intersect_key($names, array_flip($existing));
        }
        ksort($tables, SORT_STRING);

        return array_map(strval(...), array_keys($tables));
    }

    private function relativeName(string $view): string
    {
        $file = str_contains($view, '/') ? realpath($view) : false;

        return $file === false ? $view : ltrim(str_replace((string) realpath($this->app->basePath()), '', $file), '/');
    }

    private function describeResponses(): void
    {
        Event::listen(RequestHandled::class, function (RequestHandled $handled): void {
            $route = $handled->request->route();
            $views = array_keys($this->views);
            sort($views);
            $this->views = [];
            $this->writeTrace($route instanceof RoutingRoute ? $route : null);
            $handled->response->headers->set('X-Molly-Trace', (string) $this->trace);
            $handled->response->headers->set('X-Molly-Route', $route instanceof RoutingRoute ? rawurlencode(self::routeId($route)) : '');
            $handled->response->headers->set('X-Molly-Views', implode(',', array_map(rawurlencode(...), $views)));
            $handled->response->headers->set('X-Molly-Exception', $this->exception === null ? '' : rawurlencode($this->describeException($this->exception)));
            $this->exception = null;
        });
        $this->callAfterResolving(ExceptionHandler::class, function (ExceptionHandler $handler): void {
            if ($handler instanceof FoundationExceptionHandler) {
                $handler->reportable(function (Throwable $exception): void {
                    $this->exception = $exception;
                });
            }
        });
    }

    private function describeException(Throwable $exception): string
    {
        $paths = [storage_path() => 'storage', (string) realpath($this->app->basePath()) => '.', $this->app->basePath() => '.'];
        $message = strtr(Str::limit(Str::squish($exception->getMessage()), 300), $paths);

        return $exception::class.' at '.strtr($exception->getFile(), $paths).':'.$exception->getLine().($message === '' ? '' : ': '.$message);
    }

    private static function registeredRoutes(Application $app): RouteCollectionInterface
    {
        $app->make('url');

        return $app->make('routes');
    }

    private function registerProbeRoutes(): void
    {
        $session = [EncryptCookies::class, AddQueuedCookiesToResponse::class, StartSession::class];
        Route::middleware($session)->get('/__molly/sign-in', function (Request $request) {
            $user = Auth::guard((string) $request->query('guard'))->loginUsingId($request->query('user'));

            return response()->json(['signed_in' => $user !== false && $user !== null]);
        });
        Route::get('/__molly/match', function (Request $request) {
            $matches = [];
            foreach ((array) json_decode((string) $request->query('urls'), true) as $url) {
                $matches[$url] = $this->match($request, (string) $url);
            }

            return response()->json((object) $matches);
        });
    }

    private function match(Request $current, string $url): ?string
    {
        try {
            $candidate = Request::create($current->getSchemeAndHttpHost().$url, 'GET');

            return self::routeId(self::registeredRoutes($this->app)->match($candidate));
        } catch (Throwable) {
            return null;
        }
    }

    private function registerInventoryCommand(): void
    {
        if (! $this->app->runningInConsole()) {
            return;
        }
        Artisan::command('molly-probe:inventory {output}', function (Application $app): int {
            /** @var ClosureCommand $this */
            file_put_contents((string) $this->argument('output'), json_encode([
                'routes' => ScreenProbe::routes($app),
                'views' => ScreenProbe::viewFiles($app),
            ], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES));

            return 0;
        });
        Artisan::command('molly-probe:urls {input} {output}', function (): int {
            /** @var ClosureCommand $this */
            $urls = [];
            foreach (json_decode((string) file_get_contents((string) $this->argument('input')), true, flags: JSON_THROW_ON_ERROR) as $index => $binding) {
                try {
                    $urls[$index] = route($binding['route'], $binding['parameters'], false);
                } catch (Throwable) {
                    $urls[$index] = null;
                }
            }
            file_put_contents((string) $this->argument('output'), json_encode($urls, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES));

            return 0;
        });
    }

    public static function routeId(RoutingRoute $route): string
    {
        $name = $route->getName();

        return is_string($name) && $name !== '' && ! str_ends_with($name, '.') && ! str_starts_with($name, 'generated::')
            ? $name
            : '/'.ltrim($route->uri(), '/');
    }

    /** @return list<array<string, mixed>> */
    public static function routes(Application $app): array
    {
        $routes = [];
        foreach (self::registeredRoutes($app) as $route) {
            if (! in_array('GET', $route->methods(), true) || str_starts_with($route->uri(), '__molly/')) {
                continue;
            }
            $routes[] = [
                'id' => self::routeId($route),
                'name' => $route->getName(),
                'uri' => $route->uri(),
                'domain' => $route->getDomain(),
                'action' => $route->getActionName(),
                'middleware' => array_values(array_filter($route->gatherMiddleware(), is_string(...))),
                'parameters' => $route->parameterNames(),
                'required_parameters' => array_values(array_diff($route->parameterNames(), array_keys($route->toSymfonyRoute()->getDefaults()))),
            ];
        }

        return $routes;
    }

    /** @return array<string, string> */
    public static function viewFiles(Application $app): array
    {
        $finder = $app->make('view')->getFinder();
        $roots = array_map(fn (string $path): array => ['', $path], $finder->getPaths());
        foreach ($finder->getHints() as $namespace => $paths) {
            foreach ((array) $paths as $path) {
                $roots[] = [$namespace.'::', $path];
            }
        }
        $views = [];
        foreach ($roots as [$prefix, $path]) {
            $real = realpath($path);
            $base = realpath($app->basePath());
            if ($real === false || ! str_starts_with($real, $base.'/') || str_starts_with($real, $base.'/vendor/')) {
                continue;
            }
            foreach (Finder::create()->files()->in($real)->name('*.blade.php')->sortByName() as $file) {
                $name = $prefix.str_replace('/', '.', substr($file->getRelativePathname(), 0, -strlen('.blade.php')));
                $views[$name] ??= substr($file->getPathname(), strlen($base) + 1);
            }
        }
        ksort($views);

        return $views;
    }
}
