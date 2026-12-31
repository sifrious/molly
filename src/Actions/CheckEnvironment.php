<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Facades\Schema;
use Illuminate\Support\Str;
use RuntimeException;
use Sifrious\Molly\Agents\LocalOllama;
use Sifrious\Molly\Classification\JevGate;
use Sifrious\Molly\CodedMessage;
use Sifrious\Molly\Complexity\Clever;
use Sifrious\Molly\ModelFit\TrustedModelCatalogue;
use Sifrious\Molly\Native\RustCore;
use Sifrious\Molly\Settings\AllowedProviders;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Workspace\GitBinary;
use Sifrious\Molly\Workspace\ObserveCheckout;
use Symfony\Component\Process\ExecutableFinder;
use Throwable;

class CheckEnvironment
{
    public function __construct(
        private CheckSandbox $checkSandbox,
        private Clever $clever,
        private JevGate $jev,
        private ObserveCheckout $observe,
        private LocalOllama $ollama,
        private RustCore $rustCore,
        private ResolveEffectiveRunConfig $resolveEffectiveRunConfig,
    ) {}

    /**
     * A check passes, fails, or, when Molly could not measure what it checks, is unknown.
     * Only a failed check makes the environment not ready.
     *
     * The database write probe inserts one plan row and rolls it back. Pass
     * $probeDatabaseWrite false to skip that insert. With a Docker image, the sandbox
     * check starts one trial container, which writes below storage/molly; that same
     * flag skips it. Schema, connection and Docker's answers are still checked, and
     * the two probes are then unknown rather than passed.
     *
     * @return array{ready: bool, checks: list<array{name: string, status: string, code: string, message: string}>}
     */
    public function handle(string $workspace, bool $probeDatabaseWrite = true): array
    {
        $checks = [];
        $add = static function (string $name, ?bool $passed, string $code, string $message) use (&$checks): void {
            $checks[] = ['name' => $name, 'status' => match ($passed) {
                true => 'passed',
                false => 'failed',
                null => 'unknown',
            }, 'code' => $code, 'message' => $message];
        };

        $this->checkDatabase($add, $probeDatabaseWrite);
        $workspace = realpath($workspace);
        $this->checkPest($workspace, $add);
        $this->checkGit($add);
        $this->checkGitRepository($workspace, $add);
        $sandbox = $this->checkSandbox->handle($workspace, $probeDatabaseWrite);
        $add('Sandbox', $sandbox['passed'], $sandbox['code'], $sandbox['message']);
        $this->checkParallel($add);
        $this->checkAgent($add);
        $this->checkClever($add);
        $this->checkJev($add);
        $this->checkRustCore($add);

        return ['ready' => ! in_array('failed', array_column($checks, 'status'), true), 'checks' => $checks];
    }

    /** @param  callable(string, ?bool, string, string): void  $add */
    private function checkDatabase(callable $add, bool $probeDatabaseWrite): void
    {
        try {
            $ready = Schema::hasTable('molly_runs') && Schema::hasTable('molly_tasks')
                && Schema::hasColumn('molly_tasks', 'nickname') && Schema::hasColumn('molly_tasks', 'context_snapshot')
                && Schema::hasTable('molly_task_threads') && Schema::hasTable('molly_plans') && Schema::hasTable('molly_lifecycle_events');
            $ready = $ready
                && Schema::hasColumn('molly_tasks', 'test_digest')
                && Schema::hasColumn('molly_tasks', 'allow_test_edits')
                && Schema::hasColumn('molly_runs', 'ended_at')
                && Schema::hasColumn('molly_tasks', 'ticket')
                && Schema::hasTable('molly_ticket_passes');
            if (! $ready) {
                $add('Run history', false, 'migration_missing', 'Run php artisan migrate to update Molly task and run history.');

                return;
            }
            if (! $probeDatabaseWrite) {
                $add('Run history', null, 'database_write_not_probed', 'The readiness page checked that the task and run tables exist and did not write a row. Run php artisan molly:doctor to insert and roll back one plan row.');

                return;
            }
            $unwritable = $this->probeDatabaseWrite();
            $add('Run history', $unwritable === null, $unwritable === null ? 'database_ready' : 'database_unwritable', $unwritable === null
                ? 'Task and run history are ready.'
                : 'Molly could not write to the configured database: '.$unwritable.' Check free disk space and that the database file and its directory are writable.');
        } catch (Throwable) {
            $add('Run history', false, 'database_unavailable', 'Molly could not connect to the configured database.');
        }
    }

    /**
     * Insert one plan inside a transaction and roll it back, so a full disk or a read-only
     * database fails here instead of on the first saved task.
     */
    private function probeDatabaseWrite(): ?string
    {
        $connection = DB::connection();
        try {
            $connection->beginTransaction();
        } catch (Throwable $exception) {
            return $exception->getMessage();
        }

        try {
            $connection->table('molly_plans')->insert([
                'id' => (string) Str::uuid(),
                'description' => 'molly:doctor write check',
                'review_mode' => 'doctor',
                'answers' => '[]',
                'guide_version' => 'doctor',
            ]);

            return null;
        } catch (Throwable $exception) {
            return $exception->getMessage();
        } finally {
            $connection->rollBack();
        }
    }

    /** @param  callable(string, bool, string, string): void  $add */
    private function checkPest(string|false $workspace, callable $add): void
    {
        $pest = $workspace !== false && is_file($workspace.'/vendor/bin/pest');
        $add('Pest', $pest, $pest ? 'pest_ready' : 'pest_missing', $pest
            ? 'Pest is installed in the workspace.'
            : ($workspace === false ? '' : 'No Pest executable was found at '.$workspace.'/vendor/bin/pest. ').'Install Pest in the workspace before running a task.');
    }

    /** @param  callable(string, bool, string, string): void  $add */
    private function checkGit(callable $add): void
    {
        $git = GitBinary::find();
        $add('Git', $git !== null, $git !== null ? 'git_ready' : 'git_missing', $git !== null
            ? 'Git is available at '.$git.'.'
            : 'Molly needs the git executable to create, run, and review tasks, and no git was found on PATH. Install Git or add it to PATH.');
    }

    /**
     * Reads only: a workspace without a repository is reported, never initialized.
     *
     * @param  callable(string, bool, string, string): void  $add
     */
    private function checkGitRepository(string|false $workspace, callable $add): void
    {
        if (GitBinary::find() === null) {
            // Without git, HEAD cannot be read, which is not the same as a repository with no commit.
            $add('Git repository', null, 'git_missing', 'Molly cannot read the repository without the git executable (GIT_MISSING). Install Git or add it to PATH, then run doctor again.');

            return;
        }
        $location = $workspace === false ? ['root' => null, 'ignored_by' => null] : ObserveCheckout::locate($workspace);
        if ($location['ignored_by'] !== null) {
            $add('Git repository', false, 'workspace_not_git', $workspace.' is ignored by the Git repository at '.$location['ignored_by'].', so its files are not in any commit. Stop ignoring it and commit it before creating a task.');

            return;
        }
        if ($location['root'] === null) {
            $add('Git repository', false, 'workspace_not_git', ($workspace === false ? 'The workspace' : $workspace).' is not a Git repository. Molly records the commit each task runs against. Run git init and commit your work before creating a task.');

            return;
        }

        $head = $this->observe->head($workspace);
        if ($head !== null && ! $this->observe->headContainsFiles($workspace)) {
            $add('Git repository', false, 'workspace_revision_missing', ObserveCheckout::untrackedMessage($location['root'], $workspace).' Then create the task.');

            return;
        }
        $add('Git repository', $head !== null, $head !== null ? 'git_repository' : 'workspace_revision_missing', $head !== null
            ? 'The workspace is a Git checkout at commit '.$head.($location['root'] !== $workspace ? ' in the repository at '.$location['root'] : '').'.'
            : $workspace.' is a Git repository with no commit yet. Commit your work before creating a task.');
    }

    /** @param  callable(string, bool, string, string): void  $add */
    private function checkParallel(callable $add): void
    {
        if (config('molly.parallel_checks', true) !== true) {
            return;
        }

        $available = function_exists('posix_setsid') && function_exists('posix_kill');
        $add('Parallel checks', $available, $available ? 'parallel_process_groups_ready' : 'parallel_process_groups_unavailable', $available
            ? 'PHP provides the POSIX functions required to start and stop parallel checks.'
            : 'Parallel checks require posix_setsid and posix_kill. Enable these PHP functions or set molly.parallel_checks to false to run checks serially.');
    }

    /** @param  callable(string, ?bool, string, string): void  $add */
    private function checkAgent(callable $add): void
    {
        try {
            $allowed = AllowedProviders::fromConfig();
        } catch (RuntimeException $exception) {
            $add('Allowed providers', false, 'providers_invalid', CodedMessage::split($exception->getMessage())[1]);

            return;
        }

        try {
            $settings = $this->resolveEffectiveRunConfig->handle();
        } catch (RuntimeException $exception) {
            [, $message] = CodedMessage::split($exception->getMessage());
            $add('Settings', false, 'settings_invalid', $message);

            return;
        }

        if (! in_array($settings->agent, ['amp', 'ollama'], true)) {
            $add('Agent', false, 'agent_invalid', 'Choose amp or ollama for molly.agent.');

            return;
        }

        try {
            $allowed->ensure($settings->agent);
        } catch (RuntimeException $exception) {
            $add('Allowed providers', false, 'provider_not_allowed', CodedMessage::split($exception->getMessage())[1]);

            return;
        }

        if ($settings->agent === 'amp') {
            $this->checkAmp($add);

            return;
        }

        $this->checkOllama($settings, $add);
    }

    /** @param  callable(string, bool, string, string): void  $add */
    private function checkAmp(callable $add): void
    {
        try {
            $available = Process::timeout(15)->run(['amp', 'usage'])->successful();
            $add('Amp account', $available, $available ? 'amp_ready' : 'amp_unavailable', $available
                ? 'The Amp CLI can access the configured account. Model selection is managed by Amp.'
                : 'Install the Amp CLI and sign in with amp login before running tasks.');
        } catch (Throwable) {
            $add('Amp account', false, 'amp_unavailable', 'Molly could not check the Amp account. Install the Amp CLI and sign in with amp login.');
        }
    }

    /** @param  callable(string, ?bool, string, string): void  $add */
    private function checkOllama(RunSettings $settings, callable $add): void
    {
        $url = (string) config('ai.providers.ollama.url', '');
        $model = trim((string) $settings->model);
        $valid = false;
        try {
            LocalOllama::validate($settings->model, $settings->timeoutSeconds);
            $valid = true;
            $add('Local provider and model', true, 'ollama_configured', 'Laravel AI is configured for local Ollama model '.$model.' at '.$url.'.');
            $add('Configured endpoint', true, 'ollama_endpoint', 'Base URL: '.$url.' (loopback HTTP; no API key required for local QuickStart).');
        } catch (Throwable) {
            $code = $model === '' ? 'model_not_configured' : (str_contains($model, 'cloud') ? 'model_not_local' : 'ollama_config_invalid');
            $message = match ($code) {
                'model_not_configured' => 'Set MOLLY_LOCAL_MODEL (or run `php artisan molly:setup --agent=ollama --model=...`) to a name from `ollama list`.',
                'model_not_local' => 'MOLLY_LOCAL_MODEL looks like a cloud model name. Choose a local Ollama model instead.',
                default => 'Ollama QuickStart config is invalid. Use driver=ollama, an HTTP loopback URL such as http://127.0.0.1:11434, MOLLY_LOCAL_MODEL, and a positive molly.timeout. Non-loopback or HTTPS Ollama URLs are refused for the local path.',
            };
            $add('Local provider and model', false, $code, $message);
        }

        if (! $valid) {
            return;
        }

        $installed = false;
        try {
            $response = Http::timeout(5)->withoutRedirecting()->get(rtrim($url, '/').'/api/tags');
            $models = $response->json('models');
            if (! $response->successful() || ! is_array($models)) {
                $add('Ollama', false, 'ollama_response_invalid', 'Ollama at '.$url.' responded, but the model list was invalid. Check the Ollama version and URL path.');
            } else {
                $add('Ollama', true, 'ollama_reachable', 'Ollama is reachable at '.$url.'.');
                if ($model !== '') {
                    $names = array_column($models, 'name');
                    $installed = in_array($model, $names, true) || in_array($model.':latest', $names, true);
                    $add(
                        'Installed model',
                        $installed,
                        $installed ? 'model_ready' : 'model_missing',
                        $installed
                            ? 'Configured model '.$model.' is installed in Ollama.'
                            : $this->missingModelMessage($model),
                    );
                }
            }
        } catch (Throwable) {
            $add(
                'Ollama',
                false,
                'ollama_unreachable',
                'Could not reach Ollama at '.$url.'. '.((new ExecutableFinder)->find('ollama') === null
                    // An absent executable is named, so the advice is not to start a program that is not installed.
                    ? 'No ollama executable was found on PATH ('.(getenv('PATH') ?: 'empty').'). Install Ollama or add it to PATH, then start it with `ollama serve`,'
                    : 'Start Ollama (`ollama serve`)').' or fix ai.providers.ollama.url / OLLAMA_URL. Unreachable is different from a missing model.',
            );
        }

        if ($installed) {
            $this->checkMemory($model, $add);
        }
    }

    /**
     * Point at the installer for an approved model. Molly's installer refuses any other
     * name, so the message never suggests a raw `ollama pull`.
     */
    private function missingModelMessage(string $model): string
    {
        $prefix = 'Ollama is reachable, but model '.$model.' is not installed. This is different from connection refused. ';

        try {
            $catalogue = TrustedModelCatalogue::bundled();
        } catch (Throwable) {
            return $prefix.'Molly could not read its approved model catalogue, so it cannot name an install command. Run `php artisan molly:preflight` to see why.';
        }

        if ($catalogue->approvedEntry($model) !== null) {
            return $prefix.'Run: php artisan molly:install-model '.$model;
        }

        $approved = array_map(
            fn (array $entry): string => $entry['identity']['model_id'],
            $catalogue->approvedEntries(),
        );

        return $prefix.'Model '.$model.' is outside the approved catalogue, so Molly cannot install it. Choose an approved model: '.implode(', ', $approved).'. Set MOLLY_LOCAL_MODEL to one of them, then run `php artisan molly:install-model <model>`.';
    }

    /**
     * Compare the installed model with the memory molly:preflight measures, as a run does
     * before Ollama loads the model. A fact Molly could not measure makes the check
     * unknown, never failed.
     *
     * @param  callable(string, ?bool, string, string): void  $add
     */
    private function checkMemory(string $model, callable $add): void
    {
        try {
            $memory = $this->ollama->memory($model);
        } catch (RuntimeException $exception) {
            [, $message] = CodedMessage::split($exception->getMessage());
            $add('Model memory', false, 'memory_headroom_invalid', $message);

            return;
        }

        [$passed, $code] = match ($memory['status']) {
            'loaded' => [true, 'model_loaded'],
            'fits' => [true, 'model_fits_memory'],
            'exceeds' => [false, 'model_exceeds_memory'],
            default => [null, 'model_memory_unknown'],
        };
        $add('Model memory', $passed, $code, $memory['message']);
    }

    /** @param  callable(string, bool, string, string): void  $add */
    private function checkClever(callable $add): void
    {
        try {
            $enabled = $this->clever->enabled();
            $add('Clever', $enabled, $enabled ? 'clever_ready' : 'clever_disabled', $enabled ? 'Bundled Clever measurements are enabled.' : 'Enable molly-complexity.enabled outside production to measure complexity.');
        } catch (Throwable) {
            $add('Clever', false, 'clever_unavailable', 'Molly could not load the bundled Clever measurements.');
        }
    }

    /**
     * The single Jev gate, reported honestly: off is fine, but an enabled gate
     * that cannot classify is a failed check, never a silent fallback.
     *
     * @param  callable(string, bool, string, string): void  $add
     */
    private function checkJev(callable $add): void
    {
        [$passed, $code, $message] = match ($this->jev->status()) {
            JevGate::DISABLED => [true, 'jev_disabled', 'Jev classification is off (MOLLY_JEV_ENABLED defaults to false). Pest, Tarpit, retries, and completion stay deterministic.'],
            JevGate::UNAVAILABLE => [false, 'jev_capability_missing', 'MOLLY_JEV_ENABLED is true, but the installed laravel/ai has no classification surface. Opt the root application into the accepted Laravel AI commit (see docs/reference/configuration.md, Laravel AI compatibility) or set MOLLY_JEV_ENABLED=false.'],
            JevGate::UNCONFIGURED => [false, 'jev_unconfigured', 'MOLLY_JEV_ENABLED is true and laravel/ai can classify, but ai.providers.typesafe.key is empty. Set TYPESAFE_API_KEY; if config/ai.php was published before laravel/ai gained the typesafe provider, republish it with --force.'],
            JevGate::NOT_ALLOWED => [false, (string) $this->jev->reason(), 'MOLLY_JEV_ENABLED is true. '.CodedMessage::split((string) AllowedProviders::refusal('typesafe'))[1]],
            default => [true, 'jev_ready', 'Jev classification is enabled through Laravel AI (TypeSafe, model '.(is_string(config('molly.jev.model')) ? config('molly.jev.model') : 'unset').'). It stays advisory and cannot override deterministic gates.'],
        };
        $add('Jev', $passed, $code, $message);
    }

    /**
     * The optional Rust core. Off is fine. An opted-in core that cannot answer is not verified:
     * Molly keeps working because every capability falls back to PHP, so it is not a failure.
     *
     * @param  callable(string, ?bool, string, string): void  $add
     */
    private function checkRustCore(callable $add): void
    {
        $status = $this->rustCore->status();

        match ($status['state']) {
            'disabled' => $add('Rust core', true, 'rust_core_disabled', $status['message']),
            'ready' => $add('Rust core', true, 'rust_core_ready', $status['message']),
            default => $add('Rust core', null, (string) $status['reason'], $status['message'].' Molly uses its PHP implementation.'),
        };
    }
}
