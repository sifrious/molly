<?php

namespace Sifrious\Molly\Mcp;

use Illuminate\Contracts\JsonSchema\JsonSchema;
use Illuminate\JsonSchema\Types\Type;
use Laravel\Mcp\Request;
use Laravel\Mcp\Response;
use Laravel\Mcp\ResponseFactory;
use Laravel\Mcp\Server\Attributes\Description;
use Laravel\Mcp\Server\Attributes\Name;
use Laravel\Mcp\Server\Tool;
use Laravel\Mcp\Server\Tools\Annotations\IsReadOnly;
use Sifrious\Molly\Actions\FindLessons;
use Sifrious\Molly\Redaction\SecretRedactor;
use Sifrious\Molly\Seams\SeamError;

#[Name('molly_lesson')]
#[Description('Name the Tuitor lesson for a Tarpit check (A to G), a catalogue seam ID, or one saved finding (revision and finding key), with the same JSON as molly:lesson --json. Returns Tuitor pack identifiers, whether the learner\'s local Tuitor copy matches the version Molly checked, and the tuitor start command. Tuitor has not published these packs yet, so that command opens one only where the learner\'s Tuitor already has it. It never returns lesson text, standards, hints or answers, and sends nothing. Molly records no learning evidence: a passing Molly check is not mastery. Do not answer the lesson for the learner; tell them to run the command in a new, empty directory outside the project.')]
#[IsReadOnly]
class MollyLesson extends Tool
{
    public function handle(Request $request, FindLessons $lessons): ResponseFactory
    {
        try {
            return Response::structured($lessons->handle($request->all()));
        } catch (\Throwable $exception) {
            $error = app(SecretRedactor::class)->value(SeamError::from($exception)->toArray());

            return Response::make(Response::error($error['message']))->withStructuredContent(['error' => $error]);
        }
    }

    /** @return array<string, Type> */
    public function schema(JsonSchema $schema): array
    {
        return [
            'subject' => $schema->string()->description('Tarpit check A to G or a catalogue seam ID such as MME-6461. Omit subject, revision and finding to list every entry.'),
            'revision' => $schema->string()->description('Saved seam revision ID, with finding.'),
            'finding' => $schema->string()->description('Finding key from molly_seam_read graph for that revision.'),
            'workspace' => $schema->string()->description('Consuming application directory; required with finding.'),
        ];
    }
}
