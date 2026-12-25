<?php

declare(strict_types=1);

it('holds the copy of the wave0 contracts whose digest is recorded beside it', function () {
    $root = dirname(__DIR__, 2).'/contracts/wave0';
    $files = array_map(
        fn (SplFileInfo $file) => './'.substr($file->getPathname(), strlen($root) + 1),
        iterator_to_array(new RecursiveIteratorIterator(new RecursiveDirectoryIterator($root, FilesystemIterator::SKIP_DOTS)), false),
    );
    sort($files, SORT_STRING);
    $lines = implode('', array_map(fn (string $file) => hash_file('sha256', $root.'/'.$file).'  '.$file."\n", $files));

    expect(hash('sha256', $lines))->toBe(
        trim((string) file_get_contents($root.'.sha256')),
        'contracts/wave0 changed. Update the other copy of these contracts too, then write the new digest: cd contracts/wave0 && find . -type f | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256',
    );
});
