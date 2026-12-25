<?php

// The PHP side of the task contract parity tests. It loads src/Contracts and the two
// verification enums with a plain autoloader, so it needs PHP but not Composer's vendor folder.
//
// Usage: php contract_oracle.php <repository root> < requests.jsonl
//
// Each request line is one JSON object, and each answer line is one JSON object:
//   {"from_json": "<text>"}  TaskContract::fromJson($text)->toJson()
//   {"export": {...}}        new TaskContract(...) as ExportBloomContract::handle builds it, with
//                            the acceptance test ID and the attempt budget given
// An answer is {"json": toJson(), "pretty": the pretty document molly:bloom-contract prints}, or
// {"error": the exception message}.

use Sifrious\Molly\Contracts\AcceptanceTest;
use Sifrious\Molly\Contracts\ApprovalRequirements;
use Sifrious\Molly\Contracts\ExecutionTargetRequest;
use Sifrious\Molly\Contracts\RepositoryIdentity;
use Sifrious\Molly\Contracts\TaskContract;
use Sifrious\Molly\Contracts\VerifierPolicyMap;

$root = rtrim($argv[1] ?? '', '/');
spl_autoload_register(function (string $class) use ($root): void {
    $prefix = 'Sifrious\\Molly\\';
    if (str_starts_with($class, $prefix)) {
        $file = $root.'/src/'.str_replace('\\', '/', substr($class, strlen($prefix))).'.php';
        if (is_file($file)) {
            require $file;
        }
    }
});

$export = function (array $in): TaskContract {
    return new TaskContract(
        $in['task_id'],
        $in['request'],
        new RepositoryIdentity('git', $in['owner'], $in['name'], $in['workspace']),
        $in['bloom_workspace_id'],
        $in['workspace'],
        $in['branch'],
        $in['base_sha'],
        $in['paths'],
        [$in['test_path']],
        [new AcceptanceTest($in['acceptance_test_id'], $in['test_path'], $in['test_digest'])],
        (int) $in['attempt_budget'],
        VerifierPolicyMap::defaults(),
        ExecutionTargetRequest::local('Bloom selected the existing local workspace.'),
        ApprovalRequirements::defaults(),
    );
};

while (($line = fgets(STDIN)) !== false) {
    if (trim($line) === '') {
        continue;
    }
    $request = json_decode($line, true, flags: JSON_THROW_ON_ERROR);
    try {
        $contract = array_key_exists('from_json', $request)
            ? TaskContract::fromJson($request['from_json'])
            : $export($request['export']);
        $answer = [
            'json' => $contract->toJson(),
            'pretty' => json_encode($contract->toArray(), JSON_THROW_ON_ERROR | JSON_INVALID_UTF8_SUBSTITUTE | JSON_UNESCAPED_SLASHES | JSON_PRETTY_PRINT),
        ];
    } catch (Throwable $exception) {
        $answer = ['error' => $exception->getMessage()];
    }
    echo json_encode($answer, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES), "\n";
}
