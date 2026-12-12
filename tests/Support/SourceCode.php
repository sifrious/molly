<?php

/** @return array<string, string> the code of every PHP file under src without its comments, by relative path */
function mollySourceCode(): array
{
    $source = dirname(__DIR__, 2).'/src';
    $code = [];
    foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator($source, FilesystemIterator::SKIP_DOTS)) as $file) {
        if ($file->getExtension() === 'php') {
            $code[substr($file->getPathname(), strlen($source) + 1)] = php_strip_whitespace($file->getPathname());
        }
    }
    ksort($code);

    return $code;
}

/** @return array<string, list<string>> each match of the pattern, by the file that holds it */
function mollySourceMatches(string $pattern): array
{
    $matches = array_map(fn (string $code): array => preg_match_all($pattern, $code, $found) > 0 ? $found[0] : [], mollySourceCode());

    return array_filter($matches);
}
