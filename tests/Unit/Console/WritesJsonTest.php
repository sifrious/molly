<?php

use Illuminate\Console\Command;
use Illuminate\Console\OutputStyle;
use Sifrious\Molly\Console\WritesJson;
use Symfony\Component\Console\Input\ArrayInput;
use Symfony\Component\Console\Output\StreamOutput;

/** @param  resource  $stream */
function writeJsonTo($stream, mixed $document, int $flags = 0): void
{
    $command = new class extends Command
    {
        use WritesJson;

        public function print(mixed $document, int $flags): void
        {
            $this->writeJson($document, $flags);
        }
    };
    $command->setOutput(new OutputStyle(new ArrayInput([]), new StreamOutput($stream)));
    $command->print($document, $flags);
}

it('prints a document as PHP encodes it, and one newline', function (int $flags, string $printed): void {
    $stream = fopen('php://memory', 'w+');

    writeJsonTo($stream, ['path' => 'app/Greeting.php', 'text' => '<info>Hello</info>  ... <fg=red>'], $flags);

    expect(stream_get_contents($stream, offset: 0))->toBe($printed."\n");
})->with([
    'on one line' => [0, '{"path":"app/Greeting.php","text":"<info>Hello</info>  ... <fg=red>"}'],
    'on more lines' => [JSON_PRETTY_PRINT, "{\n    \"path\": \"app/Greeting.php\",\n    \"text\": \"<info>Hello</info>  ... <fg=red>\"\n}"],
]);

it('prints the replacement character for a damaged byte', function (): void {
    $stream = fopen('php://memory', 'w+');

    writeJsonTo($stream, ['output' => "a\xB1b"]);

    expect(stream_get_contents($stream, offset: 0))->toBe('{"output":"a\ufffdb"}'."\n");
});

it('prints a large document without a second copy of its text', function (): void {
    $stream = fopen('/dev/null', 'w');
    $document = ['text' => str_repeat('a', 20_000_000)];
    $before = memory_get_usage();
    memory_reset_peak_usage();

    writeJsonTo($stream, $document);

    expect(memory_get_peak_usage() - $before)->toBeLessThan(30_000_000);
});
