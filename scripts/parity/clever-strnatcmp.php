<?php

declare(strict_types=1);

/*
 * Writes or checks resources/parity/clever/strnatcmp.tsv, what PHP's strnatcmp() returns for 1500
 * seeded random pairs. ReportWriter sorts probe keys with strnatcmp(), and crates/molly-complexity
 * ports it, so the Rust unit test in src/php_text.rs reads the same file. Each line is
 * `<hex of a> <hex of b> <-1|0|1>`.
 *
 *   php scripts/parity/clever-strnatcmp.php --write   Regenerate the file.
 *   php scripts/parity/clever-strnatcmp.php --check   Exit 1 when the file differs.
 */

$target = dirname(__DIR__, 2).'/resources/parity/clever/strnatcmp.tsv';
$alphabet = ['a', 'b', 'c', '0', '1', '2', '9', ' ', '.', 'A', "\t", 'c1'];

mt_srand(7);

$word = static function () use ($alphabet): string {
    $text = '';

    for ($length = mt_rand(0, 6); $length > 0; $length--) {
        $text .= $alphabet[mt_rand(0, count($alphabet) - 1)];
    }

    return $text;
};

$lines = '';

for ($index = 0; $index < 1500; $index++) {
    [$left, $right] = [$word(), $word()];
    $lines .= sprintf("%s %s %d\n", bin2hex($left), bin2hex($right), strnatcmp($left, $right));
}

if (($argv[1] ?? '--check') === '--write') {
    file_put_contents($target, $lines);
    echo "Wrote $target\n";

    exit(0);
}

if (! is_file($target) || file_get_contents($target) !== $lines) {
    fwrite(STDERR, "strnatcmp.tsv is stale. Run: php scripts/parity/clever-strnatcmp.php --write\n");

    exit(1);
}

echo "strnatcmp.tsv is current.\n";
