<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Illuminate\Support\Facades\File;
use RuntimeException;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Console\Tui\Status;
use Sifrious\Molly\Console\Tui\Step;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Workspace;
use Sifrious\Molly\Workspace\Directory;
use Sifrious\Molly\Workspace\GitBinary;
use Sifrious\Molly\Workspace\ObserveCheckout;
use Throwable;

use function Laravel\Prompts\note;

class MollyDemoCommand extends Command
{
    use ReportsFailures;
    use UsesTui;

    public const TASK_NAME = 'demo-greeting';

    public const PROMPT = 'Return Hello from the greeting helper.';

    public const IMPLEMENTATION_PATH = 'app/Greeting.php';

    public const TEST_PATH = 'tests/Feature/GreetingTest.php';

    protected $signature = 'molly:demo {--workspace= : Host Laravel app root} {--json : Print JSON only}';

    protected $description = 'Scaffold the first greeting demo task for Terminal and Bloom';

    public function handle(CreateTask $create, ObserveCheckout $observe): int
    {
        try {
            $workspace = (string) ($this->option('workspace') ?: base_path());
            $files = new Workspace($workspace);
            $root = $files->path;
            // Creating the task needs Git and a committed checkout; check both before writing the demo files.
            GitBinary::require();
            $observe->requireCommit($root);

            $this->ensureMollyGitignored($root);
            $createdGreeting = $this->ensureGreetingStub($root);
            $createdTest = $this->ensureGreetingTest($root);

            $existing = Task::findByReference(self::TASK_NAME);
            if ($existing instanceof Task) {
                $task = $existing;
                $createdTask = false;
            } else {
                $task = $create->handle(
                    self::PROMPT,
                    $root,
                    [self::IMPLEMENTATION_PATH],
                    self::TEST_PATH,
                    nickname: self::TASK_NAME,
                    allowTestEdits: false,
                );
                $createdTask = true;
            }

            $payload = [
                'status' => 'ready',
                'task' => $task->reference(),
                'task_id' => $task->id,
                'prompt' => self::PROMPT,
                'allowed_write_paths' => [self::IMPLEMENTATION_PATH],
                'protected_paths' => [self::TEST_PATH],
                'created' => [
                    'greeting' => $createdGreeting,
                    'test' => $createdTest,
                    'task' => $createdTask,
                ],
                'next' => [
                    // Quoted when the path has spaces, quotes, or other characters a shell would split or expand.
                    'php artisan molly:doctor --workspace='.(preg_match('~\A[A-Za-z0-9_/.:=@%+,-]+\z~', $root) === 1 ? $root : escapeshellarg($root)),
                    'php artisan molly:start '.self::TASK_NAME,
                    'In Bloom: Open existing branch… then run php artisan molly:bloom-contract '.self::TASK_NAME.' --workspace-id=UUID --branch=BRANCH --base-sha=40CHARSHA',
                ],
            ];

            if ($this->option('json')) {
                $this->writeJson($payload);
            } elseif (($tui = $this->tui()) !== null) {
                $tui->banner();
                $tui->divider('Demo task');
                $tui->panel([
                    ['Task', self::TASK_NAME],
                    ['Request', self::PROMPT],
                    ['Molly may change', self::IMPLEMENTATION_PATH],
                    ['Protected Pest test', self::TEST_PATH],
                ]);
                $tui->divider('Flow');
                $tui->steps([
                    new Step(($createdGreeting ? 'Wrote ' : 'Kept ').self::IMPLEMENTATION_PATH.' and '.self::TEST_PATH, Status::Pass),
                    new Step($createdTask ? 'Saved the demo-greeting task' : 'Found the saved demo-greeting task', Status::Pass),
                    new Step('Check the workspace', Status::Info, ['php artisan molly:doctor']),
                    new Step('Start the demo in Terminal', Status::Skip, ['php artisan molly:start '.self::TASK_NAME]),
                    new Step('Or open an existing Bloom branch, then print the contract (Bloom supplies the three values)', Status::Skip, ['php artisan molly:bloom-contract '.self::TASK_NAME.' --workspace-id=… --branch=… --base-sha=…']),
                ]);
                $tui->callout(Status::Info, 'Molly never creates a Bloom worktree and never calls cloud from this command.');
                $tui->summary(Status::Pass, 'Molly demo task "'.self::TASK_NAME.'" is ready.');
            } else {
                note('Molly demo task "'.self::TASK_NAME.'" is ready.');
                note('Request: '.self::PROMPT);
                note('Molly may change: '.self::IMPLEMENTATION_PATH);
                note('Protected Pest test: '.self::TEST_PATH);
                $this->newLine();
                $this->line('Next steps (plain language):');
                $this->line('1. Check the workspace: php artisan molly:doctor');
                $this->line('2. Start the demo in Terminal: php artisan molly:start '.self::TASK_NAME);
                $this->line('3. Or open an existing Bloom branch, then print the contract (Bloom supplies the three values):');
                $this->line('   php artisan molly:bloom-contract '.self::TASK_NAME.' --workspace-id=… --branch=… --base-sha=…');
                $this->line('Molly never creates a Bloom worktree and never calls cloud from this command.');
            }

            return self::SUCCESS;
        } catch (Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['status' => 'error', 'error' => $exception->getMessage()]);
        }
    }

    private function ensureMollyGitignored(string $root): void
    {
        $gitignore = $root.'/.gitignore';
        $needle = '.molly/';
        if (! is_file($gitignore)) {
            $this->write('GITIGNORE_UNWRITABLE', $gitignore, $needle.PHP_EOL);

            return;
        }

        $contents = File::get($gitignore);
        if (preg_match('/(^|\\n)\\s*\\.molly\\/?\\s*($|\\n)/', $contents) === 1) {
            return;
        }

        $this->write('GITIGNORE_UNWRITABLE', $gitignore, (str_ends_with($contents, "\n") ? '' : "\n").$needle."\n", FILE_APPEND);
    }

    private function ensureGreetingStub(string $root): bool
    {
        $path = $root.'/'.self::IMPLEMENTATION_PATH;
        if (is_file($path)) {
            return false;
        }

        Directory::ensure(dirname($path));
        $this->write('DEMO_FILE_UNWRITABLE', $path, <<<'PHP'
<?php

namespace App;

class Greeting
{
    public static function message(): string
    {
        // Molly fills this in so the protected Pest test can pass.
        return '';
    }
}

PHP);

        return true;
    }

    private function ensureGreetingTest(string $root): bool
    {
        $path = $root.'/'.self::TEST_PATH;
        if (is_file($path)) {
            return false;
        }

        Directory::ensure(dirname($path));
        $this->write('DEMO_FILE_UNWRITABLE', $path, <<<'PHP'
<?php

use App\Greeting;

it('returns Hello from the greeting helper', function () {
    expect(Greeting::message())->toBe('Hello');
});

PHP);

        return true;
    }

    /** Write a demo file, or fail with $code, the path, and the reason the system gave. */
    private function write(string $code, string $path, string $contents, int $flags = 0): void
    {
        [$written, $reason] = Directory::attempt(fn (): int|false => file_put_contents($path, $contents, $flags));
        if ($written === false) {
            throw new RuntimeException($code.': Molly could not write '.$path.' ('.($reason !== '' ? $reason : 'the file is not writable').'). Check free disk space and that '.dirname($path).' is writable, then run molly:demo again.');
        }
    }
}
