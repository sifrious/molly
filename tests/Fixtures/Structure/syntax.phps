<?php

declare(strict_types=1);

namespace App\Structure;

use function Laravel\Prompts\info;
use Illuminate\Support\{Arr, Str};

#[Marker(['{' => '}'])]
final class Example
{
    /** A doc comment with { braces } and if ( keywords. */
    public function strings(): string
    {
        $a = ['}' => '{'];
        $text = "{$a['}']} {";
        $heredoc = <<<EOT
            if ($x) { while (true) {
            EOT;
        return $text.$heredoc; // } closing brace in a comment
    }

    public function alternative(array $items): void
    {
        if ($items):
            foreach ($items as $item):
                while ($item):
                    $item--;
                endwhile;
            endforeach;
        elseif (true):
            echo 1;
        else:
            echo 2;
        endif;
    }

    public function braceless(array $rows): int
    {
        if ($rows) foreach ($rows as $row) if ($row) while ($row) $row--;
        return count($rows);
    }

    public function chains(int $n): string
    {
        if ($n === 1) {
            return 'one';
        } else if ($n === 2) {
            return 'two';
        } else {
            if ($n === 3) {
                return 'three';
            }
        }

        return match (true) {
            $n > 10 => (function () {
                if (true) {
                    return 'big';
                }
            })(),
            default => 'other',
        };
    }

    public function flow(int $n): int
    {
        switch ($n) {
            case $n > 1 ? 1 : 2:
                try {
                    do {
                        $n--;
                    } while ($n > 0);
                } catch (\Throwable $e) {
                    return 0;
                } finally {
                    $n++;
                }
                break;
            default:
                $n = 0;
        }

        return $n;
    }

    public function closures(): array
    {
        $double = fn (int $x): int => $x > 1
            ? $x * 2
            : $x;
        $nested = fn () => fn (): ?int => null;
        $object = new class {
            public function inner(): void {}
        };

        return [$double, $nested, $object, static function &() use ($double) { return $double; }];
    }
}

interface Shape
{
    public function area(): float;
}

enum Suit: string
{
    case Hearts = 'h';

    public function label(): string
    {
        return ucfirst($this->name);
    }
}

trait Greets
{
    public function greet(): string { return 'hi'; }
}

if (! function_exists('App\Structure\helper')) {
    function helper(): int
    {
        for ($i = 0; $i < 3; $i++) {
            if ($i) {
                continue;
            }
        }

        return 1;
    }
}

$grüße = fn () => 'hallo 👋';
