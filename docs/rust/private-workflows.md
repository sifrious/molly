# Private workflows and evidence handoffs

Molly's runner, protected-test verifier, worker coordinator, and GitHub
receipt adapter are reusable program code. An operator's workflow definition,
test receipts, prompts, private screenshots, and local source paths are not.
Keep them in a private workspace outside the repository. Do not upload them
to GitHub as raw evidence.

## Use a versioned profile

A private profile declares ordered stage identifiers and required output keys.
Bind a task instance to the exact task bytes, repository revision, and profile
revision. Append a completed stage only after its outputs have been checked;
the next stage reads those outputs, not an unverified status flag. Preserve
previous receipts when a profile or source revision changes. Do not edit a
sealed in-flight profile or relabel old preparatory work as a completed stage.

A declaration is not a runnable instance. Pass the task-bound loop envelope
to the native runner with `--loop`, not a standalone profile template.
The runner checks the existing loop and, when configured, the ordered private
checkpoint before admitting a writer. It can refuse even after shape admission
if the actual execution environment cannot provide the required isolation,
locked dependencies, or test conditions.

## Before and after the first write

Use the observed failure trace to get source-revision code and relationships,
version-compatible framework documentation corroborated by the package lock,
the actual ticket dependencies and acceptance criteria, and environment facts.
Seal an accepted minimal test plan rather than letting a writer improvise
a regression test after seeing the patch. Include the expected assertion,
known passing controls, and applicable seam or recipe. A plan review should
remove accidental complexity before it authorizes test work.

If authorized, a test-only stage may generate the protected regression using
a matching deterministic recipe. Verify the expected RED and lock the exact
test and command. The implementation writer consumes the grounded plan and the
verified RED. It changes implementation files only, then reruns the locked
tests. If the intended failure does not reproduce, do not broaden scope or
replace the test to force a RED. If verified environment facts change, revise
the affected plan and reproduce the RED before retrying the writer.

## Choose the lightest execution lane

- Run deterministic retrieval, schema checks, recipes, tests, and receipt
  ingestion without asking a model when the rule is already known.
- For model work, choose a suitable explicitly authorized local model in the
  workflow. Prefer the smallest capable one. Do not route a declined or
  unavailable local request to a hosted provider without a separate policy.
- Retry malformed outputs with precise validation feedback inside the same
  stage and its recorded budget. Do not apply malformed edits or advance the
  stage just because the model responded.
- Independent jobs can prepare and verify in parallel. The shared model slot
  limits heavyweight local requests without holding up receipt ingestion,
  scoping, or off-machine verification.

## Release evidence and maintenance

Before a draft PR, make an evidence checklist. A useful attachment demonstrates
the change: for example, a redacted before/after screenshot or the expected event
in a log. Link exact check receipts and explain meaningful test-environment
differences. Redact sensitive material; a public branch or PR is not a place
for private loop artifacts. Draft PR creation and status updates are separate
effects from writing code, running Actions, and confirming a merge.

Plan monitoring before merge. The trust boundary is a confirmed merge of the
approved change, not a green local test, a queued push, or a draft PR. Post-push
verification and follow-ups can run while a release is under observation;
neither needs to wait for the observation period to close. Track actual
monitoring observations, unknowns, breakage, and human verification tasks
separately from past checks. A late failure must remain visible even if earlier
checks passed. See [GitHub Actions receipts](pipeline-github-actions.md) for
the exact-commit receipt boundary.

Do not treat this guide as proof that a given installation has monitoring,
a Todoist connector, or draft-PR creation activated. Only actual integration
receipts show that those external effects happened.
