<?php

// Molly runs this through run-sandboxed.php in the container before a run, so Landlock holds here
// already. Left to check: the PHP version that the workspace accepts, and the evidence directory.

$check = ($argv[1] ?? '').'/vendor/composer/platform_check.php';

if (file_exists($check)) {
    try {
        require $check;
    } catch (Throwable $e) {
        fwrite(STDERR, $e->getMessage()."\n");
        exit(1);
    }
}

if (@file_put_contents(getenv('TMPDIR').'/written', 'x') !== 1) {
    fwrite(STDERR, "The sandbox cannot write its evidence directory.\n");
    exit(1);
}
