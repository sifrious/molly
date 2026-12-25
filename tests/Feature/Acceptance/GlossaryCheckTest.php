<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Acceptance\BloomProgrammaticAssertions;
use Sifrious\Molly\Acceptance\M04CheckCatalog;
use Sifrious\Molly\Acceptance\PackageRoot;
use Sifrious\Molly\Acceptance\ProbeResult;
use Sifrious\Molly\Acceptance\VerificationContext;
use Sifrious\Molly\Acceptance\VerificationMode;
use Sifrious\Molly\Actions\CreateTask;

require_once __DIR__.'/../../Support/LaravelApplicationFixture.php';

beforeEach(function (): void {
    $this->project = sys_get_temp_dir().'/molly-glossary-'.Str::uuid();
    writeLaravelApplicationFiles($this->project);
    File::ensureDirectoryExists($this->project.'/app');
    $this->project = realpath($this->project);
    File::put($this->project.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->project);
    commitGitWorkspace($this->project);
});

afterEach(function (): void {
    File::deleteDirectory($this->project);
});

function glossaryAnswer(): ProbeResult
{
    $check = collect((new M04CheckCatalog)->checks())->firstWhere('id', 'M04.8');

    return app(BloomProgrammaticAssertions::class)->probe($check, (new VerificationContext('', '', PackageRoot::path(), '', VerificationMode::Permissionless))->withProject(test()->project));
}

it('names the command that writes the glossary, and never writes it itself', function (): void {
    app(CreateTask::class)->handle('Return Hello.', $this->project, ['app/Greeting.php'], 'tests/GreetingTest.php');

    $missing = glossaryAnswer();

    expect($missing->reasonCode)->toBe('GLOSSARY_NOT_OBSERVED')
        ->and($missing->message)->toContain('Run php artisan molly:journal --project in the project, then run molly:verify again.')
        ->and(File::exists($this->project.'/.molly/GLOSSARY.md'))->toBeFalse();

    Artisan::call('molly:journal', ['--project' => true, '--workspace' => $this->project]);

    expect(glossaryAnswer()->reasonCode)->toBe('GLOSSARY_TERMS_MATCH');
});
