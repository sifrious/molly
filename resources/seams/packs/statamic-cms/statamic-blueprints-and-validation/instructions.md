# Statamic Blueprints and validation

Call the blueprint through Statamic's repository, not by reading metadata or by constructing a blueprint by hand. Fetch the blueprint by handle through `Statamic\Facades\Blueprint` (or the repository it resolves) and assert on the returned object. Metadata checks alone cannot prove validation.

Cover the version-specific blueprint structure from upstream: hidden and conditional fields, validation failure, fieldsets and locale. A hidden or conditional field must be exercised through the same repository path that the application uses, and a validation failure must be asserted as an observable result, not as a missing field.

The good example fetches the blueprint through the repository and asserts on the returned object and its validation result. The bad example checks a literal or a metadata-only assertion without running the blueprint. Neither direct method calls nor fakes establish blueprint-to-validation wiring.

## Procedure

1. Record the blueprint's baseline structure and validation result for every case. Missing blueprints, malformed fields and bootstrap exceptions block PRE.
2. Preview the tests. Check that the fields select the intended behavior, then run the harness and PRE checks against the saved baseline.
3. A person locks the tests through Molly's existing approval path. Pack edits cannot authorize this decision.
4. Change only the approved production files. POST must execute the unchanged tests and contract.
5. Apply the declared negative control in an isolated copy. Its named case must fail for the changed validation result. Record cleanup and acknowledge the evidence handoff.

This adapter supports noninteractive blueprint validation. Database fixtures, interactive prompts, external services and file side effects need registered setup, verification and cleanup handlers. Unsupported checks remain pending.

Local files are editable. Markdown explains the work; plan.json selects registered handlers. An edit requires a new plan revision and invalidates prior evidence. Ordinary publishing preserves edits. --force overwrites published files.

## Sources

Source guide: https://linear.app/sifirous/issue/MME-6493
Statamic Blueprints and validation: https://github.com/statamic/cms/blob/15b522fd4513b26bafdafe09b754675d6cb38967/tests/Fields/BlueprintTest.php#L37-L48
Pinned blueprint test: https://github.com/statamic/cms/blob/15b522fd4513b26bafdafe09b754675d6cb38967/tests/Fields/BlueprintTest.php#L37-L48
