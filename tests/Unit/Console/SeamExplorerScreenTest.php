<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Console\SeamExplorerScreen;
use Sifrious\Molly\Console\Tui\Profile;
use Sifrious\Molly\Console\Tui\Text;
use Sifrious\Molly\Seams\SeamGraph;
use Sifrious\Molly\Seams\SeamGraphView;

require_once __DIR__.'/../../Support/SeamGraphInputs.php';

/*
 * Headless evidence snapshots. Each fixture in tests/Fixtures/seam-explorer is the full explorer
 * drawn without color from a fixed SeamGraph input, so its first line names the graph digest it
 * came from. Set MOLLY_UPDATE_FIXTURES=1 to record a new one, then review the diff.
 */

function seamExplorerView(): array
{
    return SeamGraphView::from(SeamGraph::project(seamGraphInput(['revision' => seamGraphExplorerRevision()])), 'MME-10');
}

function seamExplorerFixture(string $name, string $actual): void
{
    $path = __DIR__.'/../../Fixtures/seam-explorer/'.$name;
    if (getenv('MOLLY_UPDATE_FIXTURES') === '1') {
        File::ensureDirectoryExists(dirname($path));
        File::put($path, $actual);
    }

    expect(File::get($path))->toBe($actual);
}

it('draws every section of a revision the same way at 60, 80 and 120 columns', function (int $columns) {
    $view = seamExplorerView();
    $profile = Profile::pretty($columns, color: false);
    $lines = SeamExplorerScreen::render($profile, $view);

    seamExplorerFixture("revision-{$columns}.txt", implode("\n", $lines)."\n");
    expect(array_filter($lines, fn (string $line): bool => Text::width($line) > $profile->width))->toBe([])
        ->and(implode("\n", $lines))->toContain(substr($view['graph']['digest'], 0, 12));
})->with([60, 80, 120]);

it('draws the same words with and without color', function () {
    $view = seamExplorerView();
    $plain = SeamExplorerScreen::render(Profile::pretty(80, color: false), $view);
    $colored = SeamExplorerScreen::render(Profile::pretty(80, color: true), $view);

    expect(array_map(Text::strip(...), $colored))->toBe($plain)->and(implode('', $colored))->toContain("\e[");
});

it('names every step state in words, not only with a glyph or color', function () {
    // Wrapping only moves words to the next line, so compare with runs of whitespace collapsed.
    $text = preg_replace('/\s+/', ' ', implode("\n", SeamExplorerScreen::render(Profile::pretty(80, color: false), seamExplorerView(), 'steps')));

    expect($text)->toContain('1. harness passed · PASS · 1 artifact verified · 1 attempt')
        ->toContain('3. lock review required · REVIEW_REQUIRED · no artifacts · 1 attempt after pre. HUMAN_APPROVAL_REQUIRED. Passes only after a person locks')
        ->toContain('4. implementation not run · 0 attempts after lock');
});

it('offers only the sections the view has', function () {
    expect(SeamExplorerScreen::sections(SeamGraphView::from(SeamGraph::project(seamGraphInput()))))->toBe(['overview'])
        ->and(SeamExplorerScreen::sections(seamExplorerView()))->toBe(SeamExplorerScreen::SECTIONS);
});

it('runs past the width at 38 columns only for one word that cannot fit its column', function () {
    $input = seamGraphInput();
    // A real catalogue upstream test URL and a real controller path, both longer than a 38-column value column.
    $input['catalogue']['seams'][0]['upstream_test'] = 'https://github.com/laravel/framework/blob/13.x/tests/Integration/Routing/RouteControllerTest.php#L1-L129';
    $revision = seamGraphExplorerRevision();
    $revision['contract']['path'] = $revision['contract']['production_paths'][0] = 'app/Http/Controllers/ReadyController.php';
    $profile = Profile::pretty(38, color: false);
    $over = array_filter(SeamExplorerScreen::render($profile, SeamGraphView::from(SeamGraph::project([...$input, 'revision' => $revision]), 'MME-10')),
        fn (string $line): bool => Text::width($line) > $profile->width);

    // Text::wrap() never splits a word, so a long URL or path stays whole and copyable. Without that word the line fits.
    expect($over)->not->toBe([])
        ->and(array_filter($over, fn (string $line): bool => Text::width($line) - Text::longestWord($line) > $profile->width))->toBe([]);
});

it('warns on the revision, steps and review screens when the graph left out older attempts', function () {
    $revision = seamGraphExplorerRevision();
    $revision['attempts_total'] = 450;
    $view = SeamGraphView::from(SeamGraph::project(seamGraphInput(['revision' => $revision])));

    foreach (['revision', 'steps', 'review'] as $section) {
        // Callout lines carry a │ margin; drop it with the whitespace so wrapped sentences compare whole.
        expect(preg_replace('/[\s│]+/u', ' ', implode("\n", SeamExplorerScreen::render(Profile::pretty(80, color: false), $view, $section))))
            ->toContain('The graph holds only the newest 4 attempts. Attempt counts and reviews cover only those.');
    }
});

it('says why a pack is unavailable instead of printing its empty fields', function () {
    $text = preg_replace('/\s+/', ' ', implode("\n", SeamExplorerScreen::render(Profile::pretty(80, color: false), SeamGraphView::from(SeamGraph::project(seamGraphInput()), 'MME-11'), 'seam')));

    expect($text)->toContain('Pack laravel-framework/two, unavailable: VERSION_UNSUPPORTED')->not->toContain('(, adapter )')->not->toContain('Location');
});

it('blames the snapshot only when it was rejected', function () {
    $verified = seamGraphExplorerRevision();
    $verified['steps'] = [];
    $rejected = array_diff_key(seamGraphExplorerRevision(), array_flip(['contract', 'steps', 'artifacts_verified', 'target']));
    $rejected['inspection'] = null;
    $draw = fn (array $revision, string $section): string => preg_replace('/\s+/', ' ', implode("\n",
        SeamExplorerScreen::render(Profile::pretty(80, color: false), SeamGraphView::from(SeamGraph::project(seamGraphInput(['revision' => $revision]))), $section)));

    expect($draw($verified, 'steps'))->toContain('This revision froze no steps.')->not->toContain('digest')
        ->and($draw($rejected, 'steps'))->toContain('The snapshot failed its digest check, so its steps are not shown.')
        ->and($draw($rejected, 'contract'))->toContain('The snapshot failed its digest check, so its contract is not shown.')
        ->and(array_column(SeamGraphView::from(SeamGraph::project(seamGraphInput(['revision' => $rejected])))['revision']['reviews'][0]['findings'], 'reason'))
        ->toBe(['revision_files_unknown', 'revision_files_unknown'])
        ->and($draw($rejected, 'review'))->toContain('files unknown')->not->toContain('outside');
});

it('names a seam with no pack and counts one package in the singular', function () {
    $input = seamGraphInput();
    $input['catalogue']['seams'][] = [...seamGraphEntry('MME-12', 'executable'), 'labels' => ['package:laravel/queue']];
    $text = preg_replace('/\s+/', ' ', implode("\n", SeamExplorerScreen::render(Profile::pretty(80, color: false), SeamGraphView::from(SeamGraph::project($input)), 'overview')));

    expect($text)->toContain('The catalogue says executable; no installed pack implements it.')->toContain('1 package with one seam')
        ->not->toContain('the pack is catalogue only');
});
