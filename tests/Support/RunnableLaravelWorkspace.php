<?php

use Illuminate\Support\Facades\File;

/**
 * Write a committed Laravel-shaped workspace with its own Pest entry point, so molly:start and
 * molly:run execute the real Pest binary, Git, and the Clever measurements against that path.
 * The one test expects App\Greeting::text() to return Hello, and the class returns Hi.
 */
function runnableLaravelWorkspace(string $workspace): string
{
    $vendor = dirname(__DIR__, 2).'/vendor';
    foreach (['app', 'routes', 'tests/Feature', 'vendor/bin', 'vendor/pestphp/pest/bin'] as $directory) {
        File::ensureDirectoryExists($workspace.'/'.$directory);
    }
    File::put($workspace.'/artisan', "#!/usr/bin/env php\n<?php\n");
    File::put($workspace.'/composer.json', json_encode(['name' => 'example/app', 'require' => ['laravel/framework' => '^12.0']], JSON_PRETTY_PRINT)."\n");
    File::put($workspace.'/composer.lock', json_encode(['packages' => [['name' => 'laravel/framework', 'version' => 'v12.0.0']], 'packages-dev' => []], JSON_PRETTY_PRINT)."\n");
    File::put($workspace.'/.gitignore', "/vendor\n");
    File::put($workspace.'/routes/web.php', '<?php');
    File::put($workspace.'/app/Greeting.php', "<?php\n\nnamespace App;\n\nclass Greeting\n{\n    public function text(): string\n    {\n        return 'Hi';\n    }\n}\n");
    File::put($workspace.'/tests/Feature/GreetingTest.php', "<?php\n\nit('greets', function () {\n    expect((new App\\Greeting)->text())->toBe('Hello');\n});\n");
    File::copy($vendor.'/pestphp/pest/bin/pest', $workspace.'/vendor/pestphp/pest/bin/pest');
    File::put($workspace.'/vendor/bin/pest', "<?php\n\ninclude __DIR__.'/../pestphp/pest/bin/pest';\n");
    File::put($workspace.'/vendor/autoload.php', "<?php\n\n\$loader = require ".var_export($vendor.'/autoload.php', true).";\n\$loader->addPsr4('App\\\\', __DIR__.'/../app/');\n\nreturn \$loader;\n");
    File::put($workspace.'/phpunit.xml', '<?xml version="1.0" encoding="UTF-8"?><phpunit bootstrap="vendor/autoload.php"><testsuites><testsuite name="Workspace"><directory>tests</directory></testsuite></testsuites></phpunit>');
    File::put($workspace.'/tests/Pest.php', "<?php\n");
    commitGitWorkspace($workspace);

    return str_replace('\\', '/', realpath($workspace));
}
