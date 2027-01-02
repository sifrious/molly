<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Livewire\Livewire;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Http\UiAssets;
use Sifrious\Molly\Knowledge\ProjectBoard;
use Sifrious\Molly\Livewire\ChangeImpact;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * axe-core (wcag2a, wcag2aa, wcag21a, wcag21aa, wcag22aa) and a 640 CSS px reflow check found
 * target-size, scrollable-region-focusable, color-contrast and definition-list failures, a status
 * page that scrolled sideways, and graph cards that cut test paths short. These tests pin the
 * markup and CSS rules behind each fix. The pages load the built stylesheet, so every CSS rule is
 * checked in resources/css/app.css and in resources/dist.
 */

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
});

/** @return array<string, string> the source stylesheet and the built stylesheet the pages load, by name */
function uiStylesheets(): array
{
    $assets = app(UiAssets::class);

    return [
        'resources/css/app.css' => File::get(dirname(__DIR__, 2).'/resources/css/app.css'),
        'the built stylesheet' => implode("\n", array_map(fn (string $file): string => File::get($assets->directory().'/'.$file), $assets->entry()['styles'])),
    ];
}

/**
 * The declarations of every rule whose selector list is exactly $selector. A later rule wins, as in the browser.
 *
 * @return array<string, string>
 */
function cssDeclarations(string $css, string $selector): array
{
    $normalize = fn (string $text): string => (string) preg_replace(['/\s+/', '/\s*,\s*/'], [' ', ','], trim($text));
    preg_match_all('/([^{}]+)\{([^{}]*)\}/', (string) preg_replace('#/\*.*?\*/#s', '', $css), $rules, PREG_SET_ORDER);

    $declarations = [];
    foreach ($rules as [, $selectors, $body]) {
        if ($normalize($selectors) !== $normalize($selector)) {
            continue;
        }
        foreach (array_filter(array_map('trim', explode(';', $body))) as $declaration) {
            [$property, $value] = array_map('trim', explode(':', $declaration, 2));
            $declarations[$property] = $value;
        }
    }

    return $declarations;
}

function uiXPath(string $html): DOMXPath
{
    $document = new DOMDocument;
    $previous = libxml_use_internal_errors(true);
    $document->loadHTML($html);
    libxml_clear_errors();
    libxml_use_internal_errors($previous);

    return new DOMXPath($document);
}

/** Each link must sit in a ul.link-list, whose rule makes it at least 24 px tall (WCAG 2.5.8). */
function expectLinkListTargets(DOMXPath $xpath, DOMNodeList $links): void
{
    expect($links->length)->toBeGreaterThan(0);
    foreach ($links as $link) {
        expect($xpath->query('ancestor::ul[1]', $link)->item(0)?->getAttribute('class'))->toBe('link-list', $link->textContent);
    }
    foreach (uiStylesheets() as $name => $css) {
        expect(cssDeclarations($css, '.link-list a'))->toMatchArray(['display' => 'inline-block', 'min-height' => '24px'], $name);
    }
}

it('gives each source link in the planning guide questions a target at least 24 px tall', function () {
    $xpath = uiXPath($this->get('/molly/guide')->assertOk()->getContent());

    expectLinkListTargets($xpath, $xpath->query("//li[starts-with(@id, 'step:')]//a[starts-with(@href, '#source:')]"));
});

it('gives each source link of a guided plan question a target at least 24 px tall', function () {
    $plan = app(CreatePlan::class)->handle('Build a household task planner.');
    $xpath = uiXPath($this->get('/molly/plans/'.$plan->id)->assertOk()->getContent());

    expectLinkListTargets($xpath, $xpath->query("//section[@aria-labelledby='question-heading']//a[contains(@href, '#source:')]"));
});

it('gives the links of a needs-you item the same 24 px link list', function () {
    $page = File::get(dirname(__DIR__, 2).'/resources/js/Pages/NeedsYou/Show.jsx');
    $assets = app(UiAssets::class);

    expect($page)->toContain('<ul className="link-list"')
        ->and(File::get($assets->directory().'/'.$assets->entry()['scripts'][0]))->toMatch('/className:\s*["\'`]link-list["\'`]/');
});

it('lets each readiness table take keyboard focus as a named region, with a visible focus outline', function () {
    $xpath = uiXPath($this->get('/molly/readiness')->assertOk()->getContent());
    $wraps = $xpath->query("//div[contains(concat(' ', @class, ' '), ' table-wrap ')]");

    expect($wraps->length)->toBeGreaterThan(0);
    foreach ($wraps as $wrap) {
        $heading = trim($xpath->query('ancestor::section[1]//h2', $wrap)->item(0)->textContent);
        expect($wrap->getAttribute('tabindex'))->toBe('0')
            ->and($wrap->getAttribute('role'))->toBe('region')
            ->and($wrap->getAttribute('aria-label'))->toBe($heading.' checks');
    }
    foreach (uiStylesheets() as $name => $css) {
        expect(cssDeclarations($css, '.table-wrap'))->toMatchArray(['overflow-x' => 'auto'], $name)
            ->and(cssDeclarations($css, ':focus-visible'))->toMatchArray(['outline' => '2px solid var(--pop)'], $name);
    }
});

it('keeps screen reader text inside a scrolling table, so the status page does not scroll sideways', function () {
    // Status.jsx puts span.sr inside the Events column of a table-wrap. An absolute box escapes an
    // overflow container that is not its containing block, and widened the page to 934 px at 640 px.
    foreach (uiStylesheets() as $name => $css) {
        expect(cssDeclarations($css, '.sr'))->toMatchArray(['position' => 'absolute'], $name)
            ->and(cssDeclarations($css, '.table-wrap'))->toMatchArray(['position' => 'relative', 'overflow-x' => 'auto'], $name);
    }
});

it('shows the whole test path on a project graph card', function () {
    $workspace = sys_get_temp_dir().'/molly-graph-card-'.Str::uuid();
    writeLaravelApplicationFiles($workspace);
    File::ensureDirectoryExists($workspace.'/app');
    File::put($workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($workspace, 'tests/Feature/GreetingTest.php');
    commitGitWorkspace($workspace);
    config()->set('molly.knowledge.database', $workspace.'-knowledge.sqlite');
    app(CreateTask::class)->handle('Return Hello.', $workspace, ['app/Greeting.php'], 'tests/Feature/GreetingTest.php');

    try {
        $xpath = uiXPath($this->get('/molly/graph?workspace='.urlencode($workspace))->assertOk()->getContent());
    } finally {
        File::deleteDirectory($workspace);
        File::delete($workspace.'-knowledge.sqlite');
    }
    $card = $xpath->query("//*[contains(concat(' ', @class, ' '), ' card ')][@title='tests/Feature/GreetingTest.php']")->item(0);

    expect($card)->not->toBeNull()
        ->and($xpath->query('span', $card)->item(0)->textContent)->toBe('tests/Feature/GreetingTest.php')
        ->and($card->getAttribute('style'))->toContain('width: '.ProjectBoard::CARD_WIDTH.'px; min-height: '.ProjectBoard::CARD_HEIGHT.'px')
        ->and($card->getAttribute('style'))->not->toMatch('/(^|;)\s*height:/');
    foreach (uiStylesheets() as $name => $css) {
        expect(cssDeclarations($css, '.card b, .card span'))->toMatchArray(['overflow-wrap' => 'anywhere'], $name);
        foreach (['.card', '.card b', '.card span'] as $selector) {
            expect(array_intersect_key(cssDeclarations($css, $selector), array_flip(['overflow', 'text-overflow', 'white-space', 'height'])))->toBe([], $name.' '.$selector);
        }
    }
});

it('shows change impact items in dark text and lists the revisions as plain terms', function () {
    $xpath = uiXPath(Livewire::withoutLazyLoading()
        ->test(ChangeImpact::class, ['deltaJson' => File::get(__DIR__.'/../Fixtures/GraphDelta/role-feature-delta.json')])
        ->html());
    $items = array_filter(iterator_to_array($xpath->query('//button')), fn (DOMElement $button): bool => str_starts_with($button->getAttribute('wire:click'), 'selectItem('));

    // A white item button took the light text color of .sheet buttons, a contrast of 1.07:1.
    expect($items)->not->toBeEmpty();
    foreach ($items as $item) {
        expect($item->getAttribute('style'))->toContain('background: white')->toContain('color: #17202a');
    }
    expect($xpath->query('//dl/*[not(self::dt or self::dd or self::div)]')->length)->toBe(0)
        ->and(trim($xpath->query("//dl/dt[normalize-space()='Before']/following-sibling::dd[1]")->item(0)->textContent))->toBe('a1b2c3d4e5f6');
});

it('keeps the controls of a form row level when one label wraps', function () {
    config()->set('molly.loop.steps_path', sys_get_temp_dir().'/molly-field-rows-'.Str::uuid().'.json');

    foreach (['/molly/graph', '/molly/loop'] as $page) {
        $xpath = uiXPath($this->get($page)->assertOk()->getContent());
        $cells = $xpath->query("//*[contains(concat(' ', @class, ' '), ' field-row ')]/div");

        expect($cells->length)->toBeGreaterThan(0, $page);
        foreach ($cells as $cell) {
            // The label and its control are two elements, so they can take two rows of the grid.
            $label = $xpath->query('label', $cell)->item(0);
            $control = $xpath->query('input|select', $cell)->item(0);
            expect($label?->getAttribute('for'))->not->toBeEmpty($page)
                ->and($control?->getAttribute('id'))->toBe($label->getAttribute('for'), $page);
        }
    }
    foreach (uiStylesheets() as $name => $css) {
        expect(cssDeclarations($css, '.field-row > div:not(.row)') + cssDeclarations($css, '.field-row>div:not(.row)'))
            ->toMatchArray(['grid-row' => 'span 2', 'grid-template-rows' => 'subgrid'], $name);
    }
});
