<?php

// The PHP side of fuzz/php_differential.rs. Run by that example, not by hand:
//   php fuzz/oracle.php INPUT_FILE FLAGS
//
// INPUT_FILE has one case per line: hex(text) TAB depth TAB bigint (0 or 1).
// FLAGS is a comma-separated list of json_encode flag integers.
//
// For each case this prints one line:
//   V                      json_decode threw ValueError (a bad $depth argument)
//   D<code>                json_decode failed; <code> is json_last_error()
//   O TAB r1 TAB r2 ...    json_decode worked; r<n> is hex(json_encode(value, flags[n]))
//                          or E<code> when json_encode failed with json_last_error() <code>

$flagList = array_map('intval', explode(',', $argv[2]));

foreach (file($argv[1], FILE_IGNORE_NEW_LINES) as $line) {
    [$hex, $depth, $bigint] = explode("\t", $line);
    $text = hex2bin($hex);

    try {
        $value = json_decode($text, true, (int) $depth, $bigint === '1' ? JSON_BIGINT_AS_STRING : 0);
    } catch (ValueError) {
        echo "V\n";

        continue;
    }

    if (json_last_error() !== JSON_ERROR_NONE) {
        echo 'D', json_last_error(), "\n";

        continue;
    }

    $fields = ['O'];
    foreach ($flagList as $flags) {
        $encoded = json_encode($value, $flags);
        $fields[] = $encoded === false ? 'E'.json_last_error() : bin2hex($encoded);
    }
    echo implode("\t", $fields), "\n";
}
