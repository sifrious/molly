# Structure evidence

`Sifrious\Molly\Complexity\Structure\StructureEvidence` measures Tarpit check F (volume) without a model. Give it the bytes of each file a task may change, before and after, and it returns file length, function length, executable nesting and duplicate blocks, each against the threshold the Tarpit reviewer names:

```php
use Sifrious\Molly\Complexity\Structure\StructureEvidence;

$evidence = app(StructureEvidence::class);

$result = $evidence->compare(
    ['app/Example.php' => $beforeBytes],
    ['app/Example.php' => $afterBytes],
);

$result->headline; // "1 Tarpit F candidate in 1 file in scope: 1 worsened. Coverage: complete."

$evidence->write($result, $evidenceDirectory); // a private structure-<digest>.json
```

A run measures check F this way before the Tarpit review, and the reviewer reads the result. [In a run](#in-a-run) describes what the reviewer receives and what Molly checks in its answer.

## What it never does

- It never calls a model, starts a process, or sends a request. `tests/ArchitectureTest.php` forbids the Laravel AI, HTTP and process namespaces and the shell functions in `Sifrious\Molly\Complexity\Structure`. `tests/Unit/Complexity/Structure/StructureEvidenceTest.php` fakes every agent and asserts none was prompted.
- It never runs the code it measures. PHP files are read with `PhpToken::tokenize($source, TOKEN_PARSE)`. That runs PHP's parser to reject invalid syntax, but it compiles and executes nothing.
- It never reads the filesystem. It measures only the bytes it is given, so its scope is exactly the snapshot the caller authorized.
- It never blocks, rates or scores. A threshold crossing is a candidate for review. The evidence has no severity, verdict or combined number.
- It never reports unknown as clean. A file it cannot measure is listed with its status and reason, and coverage says which rules it is missing from.

## Definitions, version 1

The thresholds are the ones in `src/Agents/TarpitReviewer.php`. Each rule records a value above its threshold as a candidate: `value > threshold`.

| Rule | Unit | Candidate when | Method |
| --- | --- | --- | --- |
| `tarpit.f.file_length` | physical lines | over 400 | `line_terminators` |
| `tarpit.f.function_length` | physical lines | over 40 | `php_token_span` |
| `tarpit.f.nesting_depth` | levels | over 3 | `php_statement_walk` |
| `tarpit.f.duplicate_block` | code lines | over 5 | `normalized_token_lines` |

**Physical lines** are line terminators (CRLF, CR or LF), plus one when the last line has no terminator. An empty file has none. This is `wc -l`, plus one for an unterminated last line, and it is measured for every text file, PHP or not.

**Logical lines** are lines that carry at least one non-whitespace character of a token other than whitespace, a comment or a doc comment. Strings and heredocs count on every line they cover. Attributes, the open tag and inline HTML count as code. These counts come from tokens, so they differ from the owned-diff probe's cloc-compatible counts, which read `#[...]` attributes as comments. Logical lines are reported, not compared with a threshold.

**Function length** is the span of a function, method, closure or arrow function: from the line of its `function` or `fn` keyword to the line of the brace that closes its body, inclusive. Attributes and doc comments above the keyword are not counted, and the signature is. An arrow function ends at the last token of its expression: the token before the first `;`, `,`, closing bracket, `as`, closing tag, or `:` that no `?` inside the expression opened. Abstract and interface methods have no body and are not measured.

**Nesting** is the deepest stack of control-structure bodies around any statement in one function body: `if`, `elseif`, `else`, `for`, `foreach`, `while`, `do`, `switch`, `try`, `catch` and `finally`. Braced, alternative (`endif`) and single-statement bodies count alike. `else if` counts like `elseif`, while `else { if ... }` is one level deeper. A `case` adds no level beyond its `switch`. `match`, plain `{ }` blocks, `declare` and `namespace` blocks add none. A closure or arrow function inside a body is measured as its own symbol and adds nothing to the body around it. Code outside any function is measured as `{main}`.

**Duplicate blocks** compare code lines. A code line is the text of a line's significant tokens joined by one space, so indentation, spacing and comments within a line do not matter, but line breaks do. Lines that begin an import, trait `use`, `namespace` or `declare` statement are left out through the end of the statement. A duplicate block is a run of more than five code lines that appears at two or more places that do not overlap, across all PHP files in scope. Each block is maximal: it cannot grow up or down and still match. Renamed variables or changed literals are not matched, and a match is a candidate, not proof that the copies mean the same thing.

**Symbols** are namespace-qualified. Methods are `App\Example::handle`. Closures and arrow functions are `{closure#n}` after the symbol that encloses them, and anonymous classes are `{class@anonymous#n}`, numbered in source order within that symbol: `App\Example::handle{closure#1}`, or `{main}{closure#1}` at file level. A name that repeats in one file, such as a function declared in both branches of an `if`, gets `#2`.

## File status

Each file in scope has a status before and after the change:

| Status | Meaning |
| --- | --- |
| `measured` | Every rule measured the file. |
| `absent` | The file did not exist on that side. It is known to have no measurements. |
| `malformed` | PHP could not parse the file. This includes syntax newer than the PHP version running Molly. File length is still measured. |
| `unsupported` | The file is not PHP (a Blade view, JavaScript or anything else), is binary, or nests deeper than the parser or the analyzer can follow. File length is measured for text files. |
| `not_run` | The file was over a limit. File length is measured when the file is under the text limit. |

Coverage is `complete` for a rule when every file in scope was measured by it on both sides, `none` when no file was, and `partial` otherwise. The document's coverage is `complete` only when every rule's is.

## What changed

Each observation compares the same rule and symbol before and after:

| Change | Meaning |
| --- | --- |
| `introduced` | Over the threshold after the change and not before, including in a new file. |
| `worsened` | Over before and after, and the value grew. |
| `preexisting` | Over before and after with the same value. |
| `improved` | Over before and after, and the value shrank. |
| `resolved` | Over before and not after, including in a deleted file. |
| `unknown` | One side could not be measured by the rule. |

Each observation also has a `coverage`: `complete` when the rule measured both sides, `before_unknown` or `after_unknown` when it could not measure one, and, for duplicate blocks, `partial` when any file in scope could not be measured.

Duplicate blocks are matched by the SHA-256 digest of their code lines and compared by how many places hold the copy. A block that grows or shrinks has a new digest, so it appears as one block resolved and another introduced.

## The evidence document

`compare()` returns a `ProbeResult`, the same shape as the Clever probes, with the key `tarpit_f`. Its status is `ok`, `skipped` when no file is in scope, or `error` with the message in `skip_reason`. Its metrics hold:

| Field | Contents |
| --- | --- |
| `schema_version` | `1` |
| `analyzer` | `name`, `version`, and the `php` version that read the files |
| `scope_digest` | SHA-256 of every path with its before and after digests |
| `coverage` | `complete`, `partial` or `none` |
| `rules` | each rule's version, unit, threshold, method, evidence kind (`exact` or `candidate`), coverage and `unknown_paths` |
| `files` | each path's before and after status, SHA-256 digest, physical and logical lines, reason, and gaps such as property hooks |
| `observations` | one entry per crossing, sorted by path, rule, line and symbol |

An observation:

```json
{
    "id": "f-0c1d9e5ab3f47210",
    "rule_id": "tarpit.f.function_length",
    "rule_version": "1",
    "evidence": "exact",
    "path": "app/Example.php",
    "symbol": "App\\Example::handle",
    "before": {"value": 41, "unit": "physical_lines", "range": {"start": 12, "end": 52}},
    "after": {"value": 63, "unit": "physical_lines", "range": {"start": 12, "end": 74}},
    "threshold": {"operator": ">", "value": 40},
    "change": "worsened",
    "coverage": "complete",
    "method": "php_token_span",
    "snapshot": {"before": "<sha256 of the file before>", "after": "<sha256 of the file after>"}
}
```

The values are illustrative. `before` or `after` is `null` when the symbol does not exist on that side or the side could not be measured. Nesting measurements add `deepest_line`, the line of the keyword that opens the deepest body. Duplicate measurements add `occurrences`, every place the copy appears with its path and lines. The `id` is the first 16 hex characters of the SHA-256 of the rule, version, path, symbol, snapshot digests and both measurements, so the same snapshots always produce the same ids.

The same snapshots produce the same metrics, whatever order the files are given in. `duration_ms` is the only field that varies between runs.

`write()` stores the document as `structure-<digest>.json` with mode `0600` in a directory created with mode `0700`. The document holds paths, symbol names, line numbers and digests, never source text.

## Limits

| Limit | Value | Over the limit |
| --- | --- | --- |
| Files in scope | 256 | Later files, in path order, are `not_run`. |
| Text file size | 4 MiB | `not_run`, file length unknown. |
| PHP file size for token rules | 512 KiB | `not_run`, file length still measured. |
| Statement nesting the analyzer follows | 256 | `unsupported`. |
| Places compared per repeated run | 32 | A warning, and duplicate changes are `unknown`. |

Lexer warnings, such as an octal escape overflow, are kept as warnings with the file and side. They are never printed.

Property hook bodies (PHP 8.4) are not measured for length or nesting. A file with them is still `measured`, and its `gaps` say so.

## In a run

After Molly applies the agent's change, and before Pest and the Tarpit review start, `RunTask` measures the selected files as they were before the change and as they are after it. These are the same bytes the reviewer reads, held in memory, so a later change on disk cannot alter them. Molly writes the evidence to `storage/molly/<run id>/structure/` and records a summary in the run report under `structure`, with `evidence_ref` and `evidence_digest`. Measuring writes nothing to the workspace, and the check that the workspace still matches the reviewed files still runs at the end of the run.

The reviewer receives a smaller document beside the task and the files, under `structure`. `Sifrious\Molly\Complexity\Structure\ReviewObservations` builds it:

| Field | Contents |
| --- | --- |
| `version` | `1` |
| `mode` | `measured` when every file was measured by every rule and no observation was left out; `partial` when some were not; `unmeasured` when nothing was |
| `reason` | Why the mode is not `measured`, such as `1 of 2 files could not be measured by every rule.`; `null` when it is |
| `analyzer` | `molly-structure 1`, or `null` when nothing was measured |
| `scope_digest` | The scope digest of the snapshots it was measured from |
| `unmeasured_paths` | Files the reviewer must inspect for check F itself |
| `observations` | At most 64 crossings, introduced and worsened first: `id`, `rule`, `path`, `symbol`, `change`, `threshold`, and `before` and `after` with `value`, `lines`, and `deepest_line` or `occurrences` where they apply |
| `omitted` | How many crossings past the first 64 were left out |

It holds no source text. The reviewer's instructions treat each observation as a measured fact: the reviewer does not count again, reports a crossing only when the size or depth is accidental, and lists the observation ids a finding relies on in the finding's `observations`.

Molly checks the document before it asks the model, in the serial path and in the parallel `molly:check` branch alike. A document measured from other bytes than the ones under review stops the review with `REVIEW_EVIDENCE_STALE`, and one that is not a complete version 1 document for these files stops it with `REVIEW_EVIDENCE_INVALID`. After the model answers, a finding that cites an id Molly did not send, or an observation about another file, makes the review `REVIEW_INVALID`. When the run completes, Molly checks the citations again against the observations it recorded.

When the evidence cannot be measured or saved, the review still runs, with `mode` set to `unmeasured` and the reason. A caller that gives `ReviewChanges::handle()` no observations gets the same. The review result's own `structure` records the mode, the reason, how many observations the reviewer saw, and which it cited, and the Tarpit receipt's digest covers it.

The Tarpit gate does not change. A threshold crossing never fails a run by itself; a blocking finding does, as before.

## Check a number by hand

Every number can be recomputed from PHP's tokens. This prints each significant token with its line:

```bash
php -r 'foreach (PhpToken::tokenize(file_get_contents($argv[1]), TOKEN_PARSE) as $t) if (! $t->isIgnorable()) echo $t->line, " ", $t->getTokenName(), PHP_EOL;' app/Example.php
```

A function's length is the line of its `T_FUNCTION` or `T_FN` token to the line of the `}` that closes its body, plus one. Physical lines are `wc -l app/Example.php`, plus one when the file does not end with a line break.

The definitions are frozen by `tests/Fixtures/Structure/syntax.phps` and its hand-written expectations in `syntax.expected.json`, and by the boundary cases in `tests/Unit/Complexity/Structure/`. A change to a definition is a new rule version.
