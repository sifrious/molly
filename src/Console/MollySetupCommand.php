<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Illuminate\Support\Facades\Process;
use RuntimeException;
use Sifrious\Molly\Actions\ConfigureAgent;
use Sifrious\Molly\Console\Tui\Status;
use Sifrious\Molly\Console\Tui\Step;
use Sifrious\Molly\Settings\AllowedProviders;
use Sifrious\Molly\Workspace\GitBinary;
use Sifrious\Molly\Workspace\PhpExtensions;
use Symfony\Component\Process\ExecutableFinder;
use Symfony\Component\Process\Process as SymfonyProcess;
use Throwable;

use function Laravel\Prompts\select;

class MollySetupCommand extends Command
{
    use ReportsFailures;
    use UsesTui;

    protected $signature = 'molly:setup {--agent= : amp or ollama} {--model= : Installed local Ollama model} {--no-login : Configure Amp without opening its login flow} {--json : Print setup results without interactive prompts}';

    protected $description = 'Choose an agent and connect Amp to Molly or select a local Ollama model';

    public function handle(ConfigureAgent $configure, ExecutableFinder $finder, PhpExtensions $extensions): int
    {
        try {
            // Molly cannot create or run tasks without Git, so refuse before writing .env.
            GitBinary::require();
            // Molly's stores are SQLite databases, so refuse a PHP without the required extensions too.
            $extensions->require();
            $interactive = $this->input->isInteractive() && ! $this->option('json');
            $tui = $this->tui();
            $tui?->banner();
            $agent = $this->option('agent');
            if ($agent === null && $interactive) {
                $allowed = AllowedProviders::fromConfig();
                $agents = array_filter(['amp' => 'Amp account', 'ollama' => 'Local Ollama'], $allowed->allows(...), ARRAY_FILTER_USE_KEY);
                if ($agents === []) {
                    $allowed->ensure('ollama');
                }
                $agent = select('Which agent would you like to use?', $agents);
            }
            if (! in_array($agent, ['amp', 'ollama'], true)) {
                throw new RuntimeException('Provide --agent=amp or --agent=ollama.');
            }
            // Refuse before Amp's login and MCP commands run, which come before the settings are saved.
            AllowedProviders::fromConfig()->ensure($agent);
            $model = $this->option('model');
            $next = [];
            if ($agent === 'amp') {
                if ($model !== null) {
                    throw new RuntimeException('--model selects a local Ollama model. Omit it for Amp.');
                }
                $amp = $finder->find('amp');
                if ($amp === null) {
                    throw new RuntimeException('Amp is not on PATH. Install the official CLI from https://ampcode.com, then run setup again.');
                }
                $login = [$amp, 'login'];
                if (! $this->option('no-login') && $interactive && defined('STDIN') && stream_isatty(STDIN) && SymfonyProcess::isTtySupported()) {
                    if (! Process::path(base_path())->forever()->tty()->run($login)->successful()) {
                        throw new RuntimeException('Amp login did not finish. Run amp login in your terminal and try setup again.');
                    }
                } else {
                    $next[] = (new SymfonyProcess($login))->getCommandLine();
                }
                $command = [$amp, 'mcp', 'add', 'molly', '--workspace', '--', PHP_BINARY, base_path('artisan'), 'mcp:start', 'molly'];
                if (! Process::path(base_path())->timeout(30)->run($command)->successful()) {
                    throw new RuntimeException('Amp could not save the workspace MCP connection. Run amp mcp add --help for configuration options.');
                }
                $next[] = 'amp mcp approve molly';
                $next[] = 'amp mcp doctor molly';
            } elseif ($model === null && $interactive) {
                $models = $configure->models();
                if ($models === []) {
                    throw new RuntimeException('No local Ollama models are installed. Pull a model with Ollama, then run setup again.');
                }
                $model = select('Which installed model should Molly use?', $models);
            }
            $configure->handle($agent, $model);
            if (app()->configurationIsCached()) {
                $next[] = 'php artisan config:clear';
            }
            $result = ['status' => 'configured', 'agent' => $agent, 'model' => $model, 'next_commands' => $next];
            if ($this->option('json')) {
                $this->writeJson($result);
            } elseif ($tui !== null) {
                $tui->divider('Agent');
                $tui->panel([['Agent', $agent === 'amp' ? 'Amp account' : 'Local Ollama'], ['Model', $model ?? 'Chosen by Amp']]);
                if ($next !== []) {
                    $tui->divider('Next');
                    $tui->steps(array_map(fn (string $command, int $index): Step => new Step(
                        $this->describeNextCommand($command),
                        $index === 0 ? Status::Info : Status::Skip,
                        [$command],
                    ), $next, array_keys($next)));
                }
                if ($agent === 'amp') {
                    $tui->callout(Status::Info, 'Amp manages your login. Use molly:chat to open its terminal interface with Molly connected.');
                }
                $tui->summary(Status::Pass, 'Saved the '.$agent.' configuration.');
            } else {
                $this->info('Saved the '.$agent.' configuration.');
                foreach ($next as $command) {
                    $this->line($command);
                }
                if ($agent === 'amp') {
                    $this->line('Amp manages your login. Use molly:chat to open its terminal interface with Molly connected.');
                }
            }

            return self::SUCCESS;
        } catch (Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['status' => 'failed', 'error' => $exception->getMessage()]);
        }
    }

    /** Name what a next command does, for the step list. */
    private function describeNextCommand(string $command): string
    {
        return match (true) {
            str_contains($command, ' login') => 'Log in to Amp',
            str_contains($command, 'mcp approve') => 'Approve the Molly connection',
            str_contains($command, 'mcp doctor') => 'Check the connection',
            str_contains($command, 'config:clear') => 'Clear the cached configuration',
            default => 'Run this command',
        };
    }
}
