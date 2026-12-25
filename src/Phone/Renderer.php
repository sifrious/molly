<?php

namespace Sifrious\Molly\Phone;

use Illuminate\Contracts\Container\Container;
use Illuminate\Events\Dispatcher;
use Illuminate\Filesystem\Filesystem;
use Illuminate\View\Compilers\BladeCompiler;
use Illuminate\View\Engines\CompilerEngine;
use Illuminate\View\Engines\EngineResolver;
use Illuminate\View\Factory;
use Illuminate\View\FileViewFinder;

final class Renderer
{
    private ?Factory $views = null;

    public function __construct(private Filesystem $files, private Container $container) {}

    public function tree(string $partial, array $data): array
    {
        return Tree::parse($this->views()->make($partial, $data)->render());
    }

    public function html(string $partial, array $data): string
    {
        return Html::nodes($this->tree($partial, $data));
    }

    private function views(): Factory
    {
        if ($this->views !== null) {
            return $this->views;
        }
        $path = storage_path('framework/views/molly-phone');
        $this->files->ensureDirectoryExists($path);
        $compiler = new BladeCompiler($this->files, $path);
        $compiler->precompiler(Tree::compile(...));
        $finder = new FileViewFinder($this->files, []);
        $finder->addNamespace('molly', dirname(__DIR__, 2).'/resources/views');
        $engines = new EngineResolver;
        $engines->register('blade', fn () => new CompilerEngine($compiler, $this->files));
        $this->views = new Factory($engines, $finder, new Dispatcher);
        $this->views->setContainer($this->container);

        return $this->views;
    }
}
