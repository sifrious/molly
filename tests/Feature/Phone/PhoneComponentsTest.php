<?php

use Sifrious\Molly\Phone\Audit;
use Sifrious\Molly\Phone\Gallery;
use Sifrious\Molly\Phone\Mapping;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ThemeTokens;
use Sifrious\Molly\Phone\ViewData;
use Symfony\Component\Finder\Finder;

beforeEach(function () {
    config(['molly.ui.enabled' => true, 'session.driver' => 'array', 'app.key' => 'base64:'.base64_encode(str_repeat('a', 32))]);
});

it('gives every component Molly draws a row, and lists none that is gone', function () {
    $rows = array_keys(Mapping::rows());

    expect(array_values(array_diff(Mapping::components(), $rows)))->toBe([])
        ->and(array_values(array_diff($rows, Mapping::components())))->toBe([]);
});

it('says for each component what level it is and why it has no phone twin', function () {
    foreach (Mapping::rows() as $component => $row) {
        expect($row['level'])->toBeIn(Mapping::LEVELS, $component)
            ->and(Gallery::GROUPS)->toHaveKey($row['group'])
            ->and($row['native'] ?? $row['reason'])->not->toBeEmpty($component);
    }
});

it('draws every state of each phone twin with elements, styles and actions the phone has', function (string $group) {
    $problems = [];
    foreach (app(Gallery::class)->rows($group) as $component => $row) {
        if ($found = app(Audit::class)->problems($row)) {
            $problems[$component] = $found;
        }
    }

    expect($problems)->toBe([]);
})->with(array_keys(Gallery::GROUPS));

it('checks the base twins that no single web component maps to', function () {
    $problems = [];
    foreach (Finder::create()->files()->in(dirname(__DIR__, 3).'/src/Phone/Base')->name('*.php')->sortByName() as $file) {
        $record = 'Sifrious\Molly\Phone\Base\\'.$file->getBasename('.php');
        $class = new ReflectionClass($record);
        $found = app(Audit::class)->problems(['native' => $record, 'component' => 'react:ui.None', 'left_out' => []]);
        if ($found !== [] || ! $class->isReadOnly() || ! $class->isFinal() || ! in_array(ViewData::class, $class->getTraitNames(), true)) {
            $problems[$record] = $found;
        }
    }

    expect($problems)->toBe([]);
});

it('keeps web tags and raw colors out of the phone partials', function () {
    $found = [];
    foreach (Finder::create()->files()->in(Mapping::root('views/phone'))->name('*.blade.php') as $file) {
        if (preg_match('/<(?!\/?native:)\/?[a-z]|#[0-9a-f]{6}\b|\b(?:text|bg|border)-(?:gray|red|blue|green|white|black)\b/i', $file->getContents()) === 1) {
            $found[] = $file->getRelativePathname();
        }
    }

    expect($found)->toBe([]);
});

it('reads the phone colors from the web tokens, in light and dark', function () {
    $theme = ThemeTokens::theme();

    expect($theme['light']['surface'])->toBe('#ffffff')->and($theme['dark']['surface'])->toBe('#122c2a')
        ->and($theme['dark']['aqua'])->toBe($theme['light']['aqua'])
        ->and(array_keys($theme['light']))->toBe(array_keys($theme['dark']));
});

it('writes a press with its arguments quoted', function () {
    expect(Press::call('answer', 7, "it's", true))->toBe("answer(7, 'it\\'s', true)");
});

it('shows a component beside its phone twin, and a Mac view with its reason', function () {
    $this->get('/molly/phone')->assertOk()->assertSee('react:ui.Plate')->assertSee('class="n-phone"', false);
    $this->get('/molly/phone?group=bloom')->assertOk()->assertSee('No phone twin.');
    $this->get('/molly/phone?group=nowhere&component=none&dark=1')->assertOk()->assertSee('n-phone--dark', false);
});

it('draws the web sample of every component that has one', function (string $group) {
    $gallery = app(Gallery::class);
    $undrawn = [];
    foreach ($gallery->rows($group) as $component => $row) {
        foreach ($gallery->component($row)['variants'] as $name => $variant) {
            if ($variant['web'] === null && str_contains($variant['missing'], 'could not')) {
                $undrawn["{$component}, {$name}"] = $variant['missing'];
            }
        }
    }

    expect($undrawn)->toBe([]);
})->with(array_keys(Gallery::GROUPS));
