# Statamic Forms and submissions

Call the application's registered Statamic form endpoint through Laravel's HTTP test client. Supply the form handle, the request payload, and the exact expected response and stored submission for each case. Do not call the form repository or the submission repository directly in the test; that misses route registration, middleware, validation and the real submission pipeline.

Statamic forms coordinate requests. Resolve reusable actions through Laravel's container. For a contact form, cover the returned submission, rejected input, spam/honeypot rejection, CSRF failure, duplicate/retry behavior and the application's defined failure response. A database-backed contract also needs persistence and cleanup checks. This adapter accepts application-scoped form submissions. It rejects unsupported fixtures instead of claiming that it checked browser behavior or real external integrations.

The good example submits through the real form endpoint and asserts the stored allowed data. The bad example only compares literals. It passes even when the application is broken.

## Procedure

1. Describe each expected outcome and exact baseline response. A planned form may return 404 before implementation. A 500 response is a harness failure, not useful RED.
2. Preview the generated tests and production scope. Run the harness and PRE steps against the saved baseline.
3. A person locks the tests through Molly's existing approval path. Pack files cannot authorize approval.
4. Implement within the approved production files. POST executes the same contract and protected tests.
5. Apply the declared behavior-specific negative control in an isolated copy. Its named case must fail. Record cleanup and acknowledge the evidence handoff.

Markdown explains the procedure. Only plan.json selects registered steps. Local edits apply to a new plan revision; they never alter an active revision. Ordinary publishing preserves edits. An explicit vendor:publish --force overwrites them.

## Sources and limits

Source guide: https://linear.app/sifirous/issue/MME-6503
Statamic Forms documentation: https://statamic.com/docs/forms
Pinned upstream test: https://github.com/statamic/cms/blob/15b522fd4513b26bafdafe09b754675d6cb38967/tests/Forms/SubmissionTest.php#L25-L38

PHP HTTP tests do not prove browser behavior or real external integrations. Those checks remain pending until a registered handler executes them.
