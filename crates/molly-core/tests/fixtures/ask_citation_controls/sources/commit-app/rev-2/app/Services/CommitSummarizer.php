<?php

namespace App\Services;

use Illuminate\Support\Str;

class CommitSummarizer
{
    public function summarize(string $sha): string
    {
        $lines = [];
        $lines[] = 'subject: first line of the commit message for '.$sha;
        $lines[] = 'author: author name and email for '.$sha;
        $lines[] = 'committed_at: commit timestamp in UTC for '.$sha;
        $lines[] = 'parents: parent commit hashes for '.$sha;
        $lines[] = 'files_changed: number of files touched for '.$sha;
        $lines[] = 'insertions: lines added across all files for '.$sha;
        $lines[] = 'deletions: lines removed across all files for '.$sha;
        $lines[] = 'renames: paths moved without content changes for '.$sha;
        $lines[] = 'tests_touched: test files changed by the commit for '.$sha;
        $lines[] = 'migrations: database migrations added or edited for '.$sha;
        $lines[] = 'routes: route files changed by the commit for '.$sha;
        $lines[] = 'config: configuration keys added or removed for '.$sha;

        return implode("\n", $lines);
    }

    public function schema(): array
    {
        return [
            'subject' => 'Short subject taken from the first line',
            'body' => 'Wrapped body text after the blank line',
            'risk' => 'Low, medium or high, from the files touched',
            'scope' => 'Top-level directories changed by the commit',
            'tests' => 'Whether test files changed with the code',
            'migrations' => 'Whether the schema changed',
            'breaking' => 'Whether a public route or command changed',
            'reviewers' => 'Code owners for the touched paths',
            'ticket' => 'Tracker reference, when one is present',
            'size' => 'Total lines added and removed',
            'language' => 'Main language of the changed files',
            'generated' => 'Whether only generated files changed',
        ];
    }

    public function prompt(string $sha): string
    {
        $prompt = [Str::substr($sha, 0, 12)];
        $prompt[] = 'Summarize the commit for a reviewer who has not seen the diff.';
        $prompt[] = 'Name every changed class and method by its full name.';
        $prompt[] = 'Quote the test names that cover the changed behavior.';
        $prompt[] = 'State whether the database schema changed.';
        $prompt[] = 'List new configuration keys with their defaults.';
        $prompt[] = 'Mention routes whose middleware or parameters changed.';
        $prompt[] = 'Flag queued jobs whose payload shape changed.';
        $prompt[] = 'Point out removed public methods.';
        $prompt[] = 'Report dependency upgrades with old and new versions.';
        $prompt[] = 'Keep the summary under eight sentences.';
        $prompt[] = 'Do not guess at intent that the diff does not show.';
        $prompt[] = 'Use the commit message subject as the title.';

        return implode("\n", $prompt);
    }

    public function deterministicSummary(string $sha): string
    {
        return Str::substr(hash('sha256', $this->summarize($sha)), 0, 16);
    }
}
