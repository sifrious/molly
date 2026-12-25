<?php

namespace Tests\Feature;

use App\Services\CommitSummarizer;
use Tests\TestCase;

class CommitSummarizerTest extends TestCase
{
    public function test_summary_lists_every_part_for_the_commit(): void
    {
        $summary = (new CommitSummarizer)->summarize('abc1234');

        $this->assertStringContainsString('subject: first line of the commit message for abc1234', $summary);
        $this->assertStringContainsString('author: author name and email for abc1234', $summary);
        $this->assertStringContainsString('committed_at: commit timestamp in UTC for abc1234', $summary);
        $this->assertStringContainsString('parents: parent commit hashes for abc1234', $summary);
        $this->assertStringContainsString('files_changed: number of files touched for abc1234', $summary);
        $this->assertStringContainsString('insertions: lines added across all files for abc1234', $summary);
        $this->assertStringContainsString('deletions: lines removed across all files for abc1234', $summary);
        $this->assertStringContainsString('renames: paths moved without content changes for abc1234', $summary);
        $this->assertStringContainsString('tests_touched: test files changed by the commit for abc1234', $summary);
    }
}
