<?php

use Sifrious\Molly\Phone\Base\WriterName;

return [
    'about' => 'Who writes a change: a local model or a cloud one.',
    'variants' => [
        'local' => [
            'web' => '<span title="Runs on this machine"><span class="chip writer-local">Local</span> qwen3-coder</span>',
            'native' => new WriterName('local', 'Local', 'qwen3-coder', 'Runs on this machine'),
        ],
        'cloud, on an Orb' => [
            'web' => '<span title="Runs through its command-line tool"><span class="chip writer-cloud">Cloud</span> Codex <small class="muted block">On the Orb blue-1</small></span>',
            'native' => new WriterName('cloud', 'Cloud', 'Codex', 'Runs through its command-line tool', 'blue-1'),
        ],
    ],
];
