<?php

use Sifrious\Molly\Phone\Work\Diff;

$patch = <<<'DIFF'
diff --git a/app/Status.php b/app/Status.php
index 1f0c3a1..8b2d9e4 100644
--- a/app/Status.php
+++ b/app/Status.php
@@ -8,5 +8,6 @@ class Status
     public function label(): string
     {
-        return 'Open';
+        return $this->task->completed_at === null
+            ? 'Open' : 'Completed';
     }
diff --git a/tests/StatusTest.php b/tests/StatusTest.php
index 2b1c0d3..9c4e5f6 100644
--- a/tests/StatusTest.php
+++ b/tests/StatusTest.php
@@ -4,2 +4,4 @@
 it('shows an open task');
+
+it('shows a completed task');
DIFF;
$file = function (string $name, string $count, string $body): string {
    $lines = array_map(fn (string $line) => '<span class="'.(['+' => 'add', '-' => 'del', '@' => 'hunk'][$line[0] ?? ''] ?? '').'">'.($line === '' ? ' ' : e($line)).'</span>', explode("\n", $body));

    return "<details class=\"diff-file\" open><summary><span>{$name}</span><span class=\"muted\">{$count}</span></summary><pre class=\"diff\"><code>".implode('', $lines).'</code></pre></details>';
};

return [
    'about' => 'A patch, one block for each file.',
    'variants' => [
        'two files' => [
            'web' => $file('app/Status.php', '+2 −1', "@@ -8,5 +8,6 @@ class Status\n     public function label(): string\n     {\n-        return 'Open';\n+        return \$this->task->completed_at === null\n+            ? 'Open' : 'Completed';\n     }").$file('tests/StatusTest.php', '+2 −0', "@@ -4,2 +4,4 @@\n it('shows an open task');\n+\n+it('shows a completed task');"),
            'native' => new Diff($patch),
        ],
        'a renamed file' => [
            'web' => $file('app/State.php', '+0 −0', "similarity index 100%\nrename from app/Status.php\nrename to app/State.php"),
            'native' => new Diff("diff --git a/app/Status.php b/app/State.php\nsimilarity index 100%\nrename from app/Status.php\nrename to app/State.php\n"),
        ],
    ],
];
