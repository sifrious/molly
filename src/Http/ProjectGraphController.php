<?php

namespace Sifrious\Molly\Http;

use Illuminate\Contracts\View\View;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Process;
use PDO;
use RuntimeException;
use Sifrious\Molly\Actions\InspectProjectGraph;
use Sifrious\Molly\Actions\ReadLoopRuns;
use Sifrious\Molly\Knowledge\Graph;
use Throwable;

class ProjectGraphController
{
    public function show(Request $request, InspectProjectGraph $inspect): View
    {
        $workspace = (string) $request->query('workspace', config('molly.workspace') ?: base_path());
        $query = trim((string) $request->query('q', ''));
        $typeFilter = trim((string) $request->query('type', ''));
        $selectedNodeId = trim((string) $request->query('node', ''));

        try {
            $data = $inspect->handle($workspace);
        } catch (RuntimeException $exception) {
            return view('molly::project-graph', [
                'workspace' => $workspace,
                'namespace' => 'project',
                'version' => '',
                'database' => '',
                'sources' => 0,
                'nodes' => [],
                'edges' => [],
                'blockers' => [],
                'truncated' => false,
                'query' => $query,
                'typeFilter' => $typeFilter,
                'matchedNodes' => [],
                'selectedNode' => null,
                'selectedSource' => null,
                'selectedIncoming' => [],
                'selectedOutgoing' => [],
                'threeGraphCoverage' => [],
            ])->withErrors(['workspace' => $exception->getMessage()]);
        }

        $nodes = is_array($data['nodes'] ?? null) ? $data['nodes'] : [];
        $edges = is_array($data['edges'] ?? null) ? $data['edges'] : [];
        $matchedNodes = array_values(array_filter($nodes, function (array $node) use ($query, $typeFilter): bool {
            if ($typeFilter !== '' && (string) ($node['type'] ?? '') !== $typeFilter) {
                return false;
            }
            if ($query === '') {
                return true;
            }
            $haystack = strtolower(
                (string) ($node['id'] ?? '').' '.
                (string) ($node['type'] ?? '').' '.
                (string) ($node['label'] ?? '').' '.
                json_encode($node['metadata'] ?? [])
            );

            return str_contains($haystack, strtolower($query));
        }));

        $selectedNode = null;
        if ($selectedNodeId !== '') {
            foreach ($nodes as $n) {
                if ((string) ($n['id'] ?? '') === $selectedNodeId) {
                    $selectedNode = $n;
                    break;
                }
            }
        }
        if ($selectedNode === null) {
            foreach ($matchedNodes as $n) {
                $t = (string) ($n['type'] ?? '');
                if (in_array($t, ['file', 'test', 'required_test'], true) || ! empty($n['metadata']['file_path'])) {
                    $selectedNode = $n;
                    break;
                }
            }
        }
        if ($selectedNode === null && $matchedNodes !== []) {
            $selectedNode = $matchedNodes[0];
        }

        $selectedIncoming = [];
        $selectedOutgoing = [];
        $selectedSource = null;
        if (is_array($selectedNode)) {
            $sid = (string) ($selectedNode['id'] ?? '');
            foreach ($edges as $edge) {
                if ((string) ($edge['from'] ?? '') === $sid) {
                    $selectedOutgoing[] = $edge;
                }
                if ((string) ($edge['to'] ?? '') === $sid) {
                    $selectedIncoming[] = $edge;
                }
            }
            $selectedSource = $this->readNodeSource($workspace, $selectedNode);
        }

        $data['query'] = $query;
        $data['typeFilter'] = $typeFilter;
        $data['matchedNodes'] = $matchedNodes;
        $data['selectedNode'] = $selectedNode;
        $data['selectedSource'] = $selectedSource;
        $data['selectedIncoming'] = $selectedIncoming;
        $data['selectedOutgoing'] = $selectedOutgoing;
        $data['threeGraphCoverage'] = $this->readThreeGraphCoverage((string) ($data['database'] ?? ''));

        return view('molly::project-graph', $data);
    }

    /**
     * Index one of the three graphs (application code, framework docs, work / runs) into the
     * shared SQLite knowledge store, using the same molly-core indexing functions as the
     * Rust dashboard's /graph controls (exposed as `molly-core knowledge index`).
     */
    public function index(Request $request): RedirectResponse
    {
        $data = $request->validate([
            'kind' => ['required', 'in:application,framework-docs,work'],
            'workspace' => ['required', 'string', 'max:4096'],
            'workspace_id' => ['nullable', 'string', 'max:200'],
            'package_name' => ['nullable', 'string', 'max:200'],
            'docs_dir' => ['nullable', 'string', 'max:4096'],
        ]);
        $configuredRoot = (string) (config('molly.workspace') ?: base_path());
        $requestedWorkspace = trim($data['workspace']);
        $labels = [
            'application' => 'Application Code',
            'framework-docs' => 'Framework Docs',
            'work' => 'Work / Runs',
        ];
        $label = $labels[$data['kind']];
        $back = redirect()->route('molly.graph', ['workspace' => $requestedWorkspace]);

        if (! is_dir($requestedWorkspace)) {
            return $back->with('index_result', ['ok' => false, 'message' => "{$label} graph was not indexed: workspace directory {$requestedWorkspace} does not exist."]);
        }
        $workspace = $this->resolveWithinWorkspace($configuredRoot, $requestedWorkspace);
        if ($workspace === null) {
            return $back->with('index_result', ['ok' => false, 'message' => "{$label} graph was not indexed: workspace directory resolves outside the configured workspace."]);
        }

        // Refuse an out-of-scope docs_dir before looking for the binary, so the refusal does not depend on a built core.
        $docs = $data['kind'] === 'framework-docs' ? trim((string) ($data['docs_dir'] ?? '')) : '';
        $resolvedDocs = $docs === '' ? null : $this->resolveWithinWorkspace($configuredRoot, $docs);
        if ($docs !== '' && $resolvedDocs === null) {
            return $back->with('index_result', ['ok' => false, 'message' => "{$label} graph was not indexed: docs_dir resolves outside the configured workspace."]);
        }

        $binary = $this->findCoreBinary();
        if ($binary === null) {
            return $back->with('index_result', ['ok' => false, 'message' => "{$label} graph was not indexed: no molly-core binary was found. Build it in the Molly checkout or set MOLLY_RUST_CORE to its path."]);
        }

        $store = $this->knowledgeStorePath($workspace);
        $command = [$binary, 'knowledge', 'index', $data['kind'], '--store', $store, '--workspace', $workspace];
        $workspaceId = trim((string) ($data['workspace_id'] ?? ''));
        if ($workspaceId !== '') {
            $command = [...$command, '--workspace-id', $workspaceId];
        }
        if ($data['kind'] === 'framework-docs') {
            $package = trim((string) ($data['package_name'] ?? ''));
            if ($package !== '') {
                $command = [...$command, '--package', $package];
            }
            if ($resolvedDocs !== null) {
                $command = [...$command, '--docs', $resolvedDocs];
            }
        }
        if ($data['kind'] === 'work') {
            $command = [...$command, '--state', app(ReadLoopRuns::class)->stateFolder()];
        }

        try {
            $result = Process::timeout(300)->run($command);
        } catch (Throwable $e) {
            return $back->with('index_result', ['ok' => false, 'message' => "{$label} graph was not indexed: ".$e->getMessage()]);
        }

        $decoded = json_decode(trim($result->output()), true);
        if (! $result->successful() || ! is_array($decoded) || ($decoded['ok'] ?? false) !== true) {
            $reason = is_array($decoded) && isset($decoded['error'])
                ? (string) $decoded['error']
                : trim($result->errorOutput() ?: $result->output() ?: 'molly-core exited with code '.$result->exitCode());

            return $back->with('index_result', ['ok' => false, 'message' => "{$label} graph was not indexed: {$reason}"]);
        }

        $detail = match ($data['kind']) {
            'application' => sprintf(
                '%d files and %d symbols indexed (revision %s)',
                (int) ($decoded['stats']['files_indexed'] ?? 0),
                (int) ($decoded['stats']['symbol_nodes'] ?? 0),
                substr((string) ($decoded['revision'] ?? ''), 0, 12)
            ),
            'framework-docs' => sprintf(
                '%d documentation pages indexed for %s %s',
                (int) ($decoded['docs_indexed'] ?? 0),
                (string) ($decoded['package_name'] ?? ''),
                (string) ($decoded['package_version'] ?? '')
            ),
            default => sprintf(
                '%d work items and %d verification receipts indexed',
                (int) ($decoded['work_items'] ?? 0),
                (int) ($decoded['receipts'] ?? 0)
            ),
        };

        return $back->with('index_result', ['ok' => true, 'message' => "{$label} graph indexed into {$store}: {$detail}."]);
    }

    private function findCoreBinary(): ?string
    {
        $candidates = [];
        $configured = config('molly.rust_core.binary');
        if (is_string($configured) && trim($configured) !== '') {
            $candidates[] = trim($configured);
        }
        $packageRoot = dirname(__DIR__, 2);
        $candidates[] = $packageRoot.'/target/release/molly-core';
        $candidates[] = $packageRoot.'/target/debug/molly-core';
        $candidates[] = base_path('target/release/molly-core');
        $candidates[] = base_path('target/debug/molly-core');
        foreach (explode(PATH_SEPARATOR, (string) getenv('PATH')) as $dir) {
            if ($dir !== '') {
                $candidates[] = rtrim($dir, '/').'/molly-core';
            }
        }
        foreach ($candidates as $candidate) {
            if (is_file($candidate) && is_executable($candidate)) {
                return $candidate;
            }
        }

        return null;
    }

    private function knowledgeStorePath(string $workspace): string
    {
        $env = getenv('MOLLY_KNOWLEDGE_STORE');
        if (is_string($env) && $env !== '') {
            return $env;
        }
        try {
            return app(Graph::class)->path();
        } catch (Throwable) {
            return rtrim($workspace, '/').'/.molly/knowledge.sqlite';
        }
    }

    private const MAX_SOURCE_BYTES = 262144;

    private function resolveWithinWorkspace(string $configuredRoot, string $requested): ?string
    {
        $realRoot = realpath($configuredRoot);
        if ($realRoot === false || ! is_dir($realRoot)) {
            return null;
        }
        $candidate = str_starts_with($requested, DIRECTORY_SEPARATOR)
            ? $requested
            : $realRoot.DIRECTORY_SEPARATOR.$requested;
        $resolved = realpath($candidate);
        if ($resolved === false || ! is_dir($resolved)) {
            return null;
        }
        if ($resolved !== $realRoot && ! str_starts_with($resolved, $realRoot.DIRECTORY_SEPARATOR)) {
            return null;
        }

        return $resolved;
    }

    public static function isSecretOrSensitivePath(string $relPath): bool
    {
        $normalized = str_replace('\\', '/', $relPath);
        $lower = strtolower($normalized);
        $parts = explode('/', $lower);
        $fileName = end($parts) ?: $lower;

        if ($fileName === '.env' || str_starts_with($fileName, '.env.')) {
            return true;
        }
        if (in_array($fileName, ['id_rsa', 'id_dsa', 'id_ecdsa', 'id_ed25519', 'authorized_keys', '.npmrc', '.pypirc'], true)) {
            return true;
        }
        foreach (['.pem', '.key', '.p12', '.pfx', '.jks', '.sqlite', '.db'] as $ext) {
            if (str_ends_with($fileName, $ext)) {
                return true;
            }
        }

        return str_contains($fileName, 'secret') || str_contains($fileName, 'credential');
    }

    private function containsSecretMaterial(string $text): bool
    {
        if (preg_match('/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----/', $text) === 1) {
            return true;
        }
        if (preg_match('/\b(ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16})\b/', $text) === 1) {
            return true;
        }
        foreach (preg_split('/\r?\n/', $text) ?: [] as $line) {
            $trimmed = trim($line);
            if ($trimmed === '' || str_starts_with($trimmed, '#') || str_starts_with($trimmed, '//')) {
                continue;
            }
            if (preg_match('/^([A-Z0-9_]+)\s*=\s*(.+)$/', $trimmed, $m) === 1) {
                $key = $m[1];
                $val = trim($m[2], " \t\"'");
                if ($val !== '' && ! str_starts_with($val, '$') && ! str_contains(strtolower($val), 'example') && ! str_contains(strtolower($val), 'placeholder')) {
                    if (
                        str_ends_with($key, '_SECRET')
                        || str_ends_with($key, '_TOKEN')
                        || str_ends_with($key, '_PASSWORD')
                        || str_ends_with($key, '_API_KEY')
                        || $key === 'APP_KEY'
                        || $key === 'DATABASE_URL'
                    ) {
                        return true;
                    }
                }
            }
        }

        return false;
    }

    /** @return array{path: string, lines: string, source_kind: string, content_sha256?: string}|null */
    public function readNodeSource(string $workspace, array $node): ?array
    {
        // Only a node that is stored in the indexed graph may disclose source. The stored
        // row, not the caller's array, decides the path and the frozen content.
        $indexed = $this->loadIndexedNode($node);
        if ($indexed === null) {
            return null;
        }
        $node = $indexed;
        $meta = is_array($node['metadata'] ?? null) ? $node['metadata'] : [];

        // Prefer verified frozen content stored on the indexed node itself.
        if (
            is_string($meta['content'] ?? null)
            && is_string($meta['content_sha256'] ?? null)
            && $meta['content_sha256'] !== ''
            && is_string($meta['file_path'] ?? null)
            && $meta['file_path'] !== ''
        ) {
            $rel = trim($meta['file_path']);
            $raw = $meta['content'];
            if (
                self::isSecretOrSensitivePath($rel)
                || strlen($raw) > self::MAX_SOURCE_BYTES
                || hash('sha256', $raw) !== $meta['content_sha256']
                || $this->containsSecretMaterial($raw)
            ) {
                return null;
            }

            return [
                'path' => $rel,
                'lines' => $this->formatNumberedSnippet($raw, 45),
                'source_kind' => 'frozen_indexed_node',
                'content_sha256' => $meta['content_sha256'],
            ];
        }

        $realRoot = realpath($workspace);
        if ($realRoot === false || ! is_dir($realRoot)) {
            return null;
        }
        // Live preview is limited to file nodes of the project graph (or nodes that record
        // a file_path). Other node types never turn their key or label into a file read.
        $type = (string) ($node['type'] ?? '');
        $candidates = [];
        if (is_string($meta['file_path'] ?? null)) {
            $candidates[] = $meta['file_path'];
        } elseif (in_array($type, ['file', 'test', 'required_test'], true) && is_string($node['key'] ?? null)) {
            $candidates[] = $node['key'];
        }
        $candidates = array_filter($candidates);
        if ($candidates !== [] && ! $this->workspaceInsideConfiguredRoot($realRoot)) {
            return null;
        }
        foreach ($candidates as $rel) {
            $rel = trim($rel);
            if ($rel === '' || str_contains($rel, '..') || self::isSecretOrSensitivePath($rel)) {
                continue;
            }
            $full = str_starts_with($rel, DIRECTORY_SEPARATOR) ? $rel : $realRoot.DIRECTORY_SEPARATOR.ltrim($rel, '/');
            if (is_link($full)) {
                continue;
            }
            $resolved = realpath($full);
            if ($resolved === false || ! is_file($resolved) || ! str_starts_with($resolved, $realRoot.DIRECTORY_SEPARATOR)) {
                continue;
            }
            $relResolved = ltrim(substr($resolved, strlen($realRoot)), DIRECTORY_SEPARATOR);
            if (self::isSecretOrSensitivePath($relResolved)) {
                continue;
            }
            $size = filesize($resolved);
            if ($size === false || $size > self::MAX_SOURCE_BYTES) {
                continue;
            }
            $fh = @fopen($resolved, 'rb');
            if ($fh === false) {
                continue;
            }
            $raw = fread($fh, self::MAX_SOURCE_BYTES + 1);
            fclose($fh);
            if (! is_string($raw) || strlen($raw) > self::MAX_SOURCE_BYTES) {
                continue;
            }
            if ($this->containsSecretMaterial($raw)) {
                continue;
            }

            return [
                'path' => $relResolved,
                'lines' => $this->formatNumberedSnippet($raw, 45),
                'source_kind' => 'live_preview',
            ];
        }

        return null;
    }

    /**
     * Load the stored graph row for a node id. Returns null when the node has no id or is
     * not present in the knowledge store, so an arbitrary path is never a source grant.
     *
     * @param  array<string, mixed>  $node
     * @return array{id: string, type: string, key: string, label: string, metadata: array<string, mixed>}|null
     */
    private function loadIndexedNode(array $node): ?array
    {
        $id = is_string($node['id'] ?? null) ? trim($node['id']) : '';
        if ($id === '') {
            return null;
        }
        $databases = array_values(array_unique(array_filter([
            getenv('MOLLY_KNOWLEDGE_STORE') ?: null,
            $this->knowledgeStorePath(''),
        ])));
        foreach ($databases as $db) {
            if (! is_string($db) || ! is_file($db)) {
                continue;
            }
            try {
                $pdo = new PDO('sqlite:'.$db);
                $statement = $pdo->prepare('SELECT id, type, node_key, label, metadata FROM nodes WHERE id = :id LIMIT 1');
                $statement->execute(['id' => $id]);
                $row = $statement->fetch(PDO::FETCH_ASSOC);
            } catch (Throwable) {
                continue;
            }
            if (! is_array($row)) {
                continue;
            }
            $metadata = json_decode((string) ($row['metadata'] ?? ''), true);

            return [
                'id' => (string) $row['id'],
                'type' => (string) $row['type'],
                'key' => (string) $row['node_key'],
                'label' => (string) $row['label'],
                'metadata' => is_array($metadata) ? $metadata : [],
            ];
        }

        return null;
    }

    private function workspaceInsideConfiguredRoot(string $realWorkspace): bool
    {
        $configured = realpath((string) (config('molly.workspace') ?: base_path()));
        if ($configured === false) {
            return false;
        }

        return $realWorkspace === $configured || str_starts_with($realWorkspace, $configured.DIRECTORY_SEPARATOR);
    }

    private function formatNumberedSnippet(string $raw, int $maxLines): string
    {
        $allLines = preg_split('/\r?\n/', $raw) ?: [];
        $slice = array_slice($allLines, 0, $maxLines);
        $numbered = [];
        foreach ($slice as $i => $line) {
            $numbered[] = sprintf('%4d | %s', $i + 1, $line);
        }

        return implode("\n", $numbered);
    }

    /** @return array<string, array{nodes: int, edges: int}> */
    private function readThreeGraphCoverage(string $database): array
    {
        $candidates = array_filter([
            getenv('MOLLY_KNOWLEDGE_STORE') ?: null,
            $this->knowledgeStorePath(''),
            $database !== '' ? $database : null,
        ]);
        foreach ($candidates as $db) {
            if (! is_file($db)) {
                continue;
            }
            try {
                $pdo = new PDO('sqlite:'.$db);
                $coverage = [
                    'framework' => ['nodes' => 0, 'edges' => 0],
                    'application' => ['nodes' => 0, 'edges' => 0],
                    'work' => ['nodes' => 0, 'edges' => 0],
                ];
                foreach ($pdo->query('SELECT namespace, COUNT(*) as c FROM nodes GROUP BY namespace') ?: [] as $row) {
                    $ns = (string) ($row['namespace'] ?? '');
                    $bucket = str_starts_with($ns, 'framework') ? 'framework' : (str_starts_with($ns, 'application') ? 'application' : (str_starts_with($ns, 'work') || $ns === 'project' ? 'work' : null));
                    if ($bucket !== null) {
                        $coverage[$bucket]['nodes'] += (int) ($row['c'] ?? 0);
                    }
                }
                foreach ($pdo->query('SELECT namespace, COUNT(*) as c FROM edges GROUP BY namespace') ?: [] as $row) {
                    $ns = (string) ($row['namespace'] ?? '');
                    $bucket = str_starts_with($ns, 'framework') ? 'framework' : (str_starts_with($ns, 'application') ? 'application' : (str_starts_with($ns, 'work') || $ns === 'project' ? 'work' : null));
                    if ($bucket !== null) {
                        $coverage[$bucket]['edges'] += (int) ($row['c'] ?? 0);
                    }
                }

                return $coverage;
            } catch (Throwable) {
                continue;
            }
        }

        return [];
    }
}
