<?php

use Illuminate\Support\Facades\File;

require_once __DIR__.'/../Support/ParallelChecks.php';

it('deletes the Laravel folders of a Pest run that the checks stopped', function (string $mode): void {
    $directory = parallelCheckWorkspace($mode);
    // The fake Pest first notes where Laravel's storage lies and whether that folder exists.
    $pest = $directory.'/vendor/bin/pest';
    File::put($pest, preg_replace('/^<\?php\n/', "<?php\n\$storage = (string) getenv('LARAVEL_STORAGE_PATH');\nfile_put_contents(getcwd().'/storage-seen', \$storage.(is_dir(\$storage) ? ' exists' : ' missing'));\n", File::get($pest)));

    try {
        $result = runParallelChecks($directory, fn (): bool => is_file($directory.'/review-start') && is_file($directory.'/verification-start'));
        $runs = glob($directory.'/evidence/pest-*');

        expect(array_column($result['branches'], 'status'))->toBe(['cancelled', 'cancelled'])
            ->and($runs)->toHaveCount(1)
            ->and(File::get($directory.'/storage-seen'))->toBe($runs[0].'/laravel/storage exists')
            ->and(glob($directory.'/evidence/pest-*/laravel'))->toBe([]);
    } finally {
        File::deleteDirectory($directory);
    }
})->with(['cancel', 'stubborn_cancel']);
