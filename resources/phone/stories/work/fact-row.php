<?php

use Sifrious\Molly\Phone\Base\WriterName;
use Sifrious\Molly\Phone\Work\FactRow;

return [
    'about' => 'One fact about an item in the inbox.',
    'variants' => [
        'text' => [
            'web' => '<dl><dt>Required test</dt><dd>tests/StatusTest.php</dd></dl>',
            'native' => new FactRow('Required test', 'tests/StatusTest.php'),
        ],
        'who wrote it' => [
            'web' => '<dl><dt>Written by</dt><dd><span title="qwen3-coder:30b in Ollama on this machine."><span class="chip writer-local">Local model</span> qwen3-coder:30b</span></dd></dl>',
            'native' => new FactRow('Written by', new WriterName('local', 'Local model', 'qwen3-coder:30b', 'qwen3-coder:30b in Ollama on this machine.')),
        ],
    ],
];
