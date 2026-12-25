# Security policy

## Supported versions

| Version | Supported |
| --- | --- |
| 0.1.x (latest tag) | Yes |
| `main` | Yes, as the development branch for the next release |
| Anything older than the latest 0.1.x tag | No. Upgrade within `^0.1.1`. |

Security fixes land on `main` and ship in the next 0.1.x tag. Install tagged releases, not a development branch.

## Report a vulnerability

Please use GitHub's private vulnerability reporting for this repository. Do not open a public issue for a suspected vulnerability.

Include the affected command or component, the conditions needed to reproduce the problem, its likely impact, and a minimal reproduction when possible. Remove credentials, private source code, and personal information before submitting the report.

You should receive an acknowledgement within seven days. A confirmed report will be investigated before details are published.

## Security boundary

Molly is a development dependency for trusted local checkouts. It limits proposed edits to the files named by a task. When the host supports Landlock and Linux user and network namespaces, Molly runs the writer and the Pest verifier inside that sandbox, and `molly:doctor` reports whether it is available. On a host without them, such as a Mac, `molly.sandbox.container` names a Docker image in which both run with Landlock inside, without network and with a read-only file system; Molly refuses a run when that container cannot start. Each run report records the isolation Pest ran in. Pest still executes project PHP code. Without the sandbox, or with the local `molly.sandbox.allow_unsafe` override, agent processes, Pest, and project code run with the local user's full permissions.

The Rust verifier, `molly-core verify`, runs the commands of a task on macOS under `sandbox-exec`, with a profile of its own for each verification. A command cannot read the home directory, `/Users`, `/Volumes` or the temp directories outside the scratch directory of the verifier, cannot write outside that directory, and has no network and no name lookup. Every process of the sandbox is killed after each command. A self-test runs before any code of the candidate, and when it fails, the verdict is `NOT_RUN` with `isolation_unavailable` and nothing runs. `MOLLY_VERIFY_ALLOW_UNISOLATED=1` turns the sandbox off for development, and the verdict then says `limited`, as it does on Linux, where the verifier has no OS sandbox. The `isolation` object in `verdict.json` records which one applied. [How the verifier contains the commands of a task](docs/rust/verifier-isolation.md) lists what stays open, such as reads of system paths, no resource limits and forged test output.

Approving a change, locking a Pest test, recording a pull request or merge, posting a GitHub comment, and handing off a task are human decisions. The MCP server refuses them with `HUMAN_APPROVAL_REQUIRED` and changes nothing; a person records them with the Artisan command and `--approve`. Molly cannot tell a person from an agent that has shell access to the same terminal, so do not give an agent a shell where it can run those commands for you.

Those decisions count from Molly's database only. An agent that writes in the workspace can add lines to `.molly/lifecycle.jsonl`, and Molly shows them in the history but takes no decision from them. An approval is for the task's files as they were when the command ran: until the pull request is recorded, a change of one of them asks for a new approval. The approval does not cover other files in the workspace, and a program that can write to the application's database can write an approval.

The Pest process starts with a short list of inherited environment variables: `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `LC_CTYPE`, `TZ`, `TERM`, `PWD`, `TMPDIR`, `PHPRC`, and `PHP_INI_SCAN_DIR`. Molly removes every other variable from that process, with or without the sandbox, so a token in your shell does not reach project code under test. Values the tests need belong in `phpunit.xml`. This does not stop project code from reading files the local user can read.

Pest writes the JUnit report from the same process that runs the project's code. That code can replace the report and exit 0. Molly fails the run with `evidence_mismatch` when the report passes and Pest's own output shows a failed test. Code that also rewrites that output is not detected. In the sandbox, Pest can write only to a directory of its own, so project code can't change the results of the other checks of the run. Without the sandbox it can. The false-green probe and your review of the diff are the remaining checks.

Keep provider credentials in environment variables. Review generated code and tests before committing them, and do not enable the unauthenticated local web interface on a public host.
