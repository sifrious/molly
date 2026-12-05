<?php

use Sifrious\Molly\Seams\DeclarationSpan;

it('finds a namespaced class from its keyword line to its closing brace', function () {
    $php = "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse Other;\n\nfinal class ReadyController\n{\n    public function __invoke()\n    {\n        return \"{\$this->name} {\${'x'}}\";\n    }\n}\n";

    expect(DeclarationSpan::find($php, 'App\\Http\\Controllers\\ReadyController'))
        ->toBe(['resolution' => 'resolved', 'start_line' => 7, 'end_line' => 13])
        ->and(DeclarationSpan::find($php, '\\App\\Http\\Controllers\\ReadyController')['resolution'])->toBe('resolved');
});

it('finds interfaces, traits and enums, including global ones', function () {
    $php = "<?php\ninterface Shape {}\ntrait Named\n{\n}\nenum Suit: string\n{\n    case Hearts = 'H';\n}\n";

    expect(DeclarationSpan::find($php, 'Shape'))->toBe(['resolution' => 'resolved', 'start_line' => 2, 'end_line' => 2])
        ->and(DeclarationSpan::find($php, 'Named'))->toBe(['resolution' => 'resolved', 'start_line' => 3, 'end_line' => 5])
        ->and(DeclarationSpan::find($php, 'Suit'))->toBe(['resolution' => 'resolved', 'start_line' => 6, 'end_line' => 9]);
});

it('ignores class constants and anonymous classes', function () {
    $php = "<?php\nnamespace App;\n\$name = Ready::class;\n\$object = new class { };\n\$readonly = new readonly class { };\n";

    expect(DeclarationSpan::find($php, 'App\\Ready')['resolution'])->toBe('unresolved');
});

it('does not resolve declarations created at runtime', function () {
    $php = "<?php\nnamespace App;\nclass_alias(Base::class, 'App\\\\Ready');\neval('class Late {}');\n";

    expect(DeclarationSpan::find($php, 'App\\Ready'))->toBe(['resolution' => 'unresolved', 'start_line' => null, 'end_line' => null])
        ->and(DeclarationSpan::find($php, 'Late')['resolution'])->toBe('unresolved');
});

it('reports conditional duplicate declarations as ambiguous and a missing closing brace as unterminated', function () {
    $twice = "<?php\nif (PHP_OS === 'Linux') {\n    class Ready {}\n} else {\n    class Ready {}\n}\n";

    expect(DeclarationSpan::find($twice, 'Ready'))->toBe(['resolution' => 'ambiguous', 'start_line' => null, 'end_line' => null])
        ->and(DeclarationSpan::find("<?php\nclass Ready\n{\n    public function x() {\n", 'Ready'))
        ->toBe(['resolution' => 'unterminated', 'start_line' => 2, 'end_line' => null]);
});

it('keeps braced namespaces separate', function () {
    $php = "<?php\nnamespace One {\n    class Ready {}\n}\nnamespace Two {\n    class Ready\n    {\n    }\n}\n";

    expect(DeclarationSpan::find($php, 'Two\\Ready'))->toBe(['resolution' => 'resolved', 'start_line' => 6, 'end_line' => 8])
        ->and(DeclarationSpan::find($php, 'One\\Ready'))->toBe(['resolution' => 'resolved', 'start_line' => 3, 'end_line' => 3]);
});

it('matches class names case-insensitively, as PHP does', function () {
    expect(DeclarationSpan::find("<?php\nnamespace App;\nclass Ready {}\n", 'app\\ready')['resolution'])->toBe('resolved');
});
