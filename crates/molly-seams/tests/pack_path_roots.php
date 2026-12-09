<?php

// Regenerates tests/pack_path_roots.tsv from PHP's PackFiles::path:
//   php crates/molly-seams/tests/pack_path_roots.php > crates/molly-seams/tests/pack_path_roots.tsv
//
// Each line is: root template TAB relative path TAB result. {TMP} is a scratch directory,
// {REAL} its realpath and {NAME} its name. An exception prints as ERR:<message>.

require dirname(__DIR__, 3).'/vendor/autoload.php';

use Sifrious\Molly\Seams\PackFiles;

$name = 'molly-seams-roots-'.getmypid();
$tmp = sys_get_temp_dir().'/'.$name;
mkdir($tmp.'/sub', 0777, true);
file_put_contents($tmp.'/f.txt', 'x');
symlink($tmp.'/sub', $tmp.'/link-to-dir');
symlink($tmp.'/nowhere', $tmp.'/broken-link');
$real = realpath($tmp);

$cases = [];
foreach (['a/b.json', 'a', 'packs/x/pack.json'] as $relative) {
    foreach ([
        '{TMP}', '{REAL}', '{TMP}/', '{TMP}/.', '{TMP}/./', '{TMP}/../{NAME}', '{TMP}/sub/..', '{TMP}//sub', '{TMP}/sub',
        '{TMP}/nope', '{TMP}/f.txt', '{TMP}/link-to-dir', '{TMP}/broken-link', '{TMP}/nope/../sub', '/definitely/not/here',
    ] as $root) {
        $cases[] = [$root, $relative];
    }
}
// The relative path is checked before the root.
$cases[] = ['{TMP}/nope', '../x'];
$cases[] = ['{TMP}/f.txt', '.hidden'];

$packs = new PackFiles;
foreach ($cases as [$template, $relative]) {
    $root = str_replace(['{REAL}', '{TMP}', '{NAME}'], [$real, $tmp, $name], $template);
    try {
        $result = $packs->path($root, $relative);
    } catch (Throwable $exception) {
        $result = 'ERR:'.$exception->getMessage();
    }
    $result = str_replace([$real, $tmp], ['{REAL}', '{TMP}'], $result);
    echo $template, "\t", $relative, "\t", $result, "\n";
}
