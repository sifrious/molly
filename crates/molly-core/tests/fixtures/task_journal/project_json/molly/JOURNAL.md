# Project journal

This file is a generated view of saved tasks and attempts. Stable task and run UUIDs identify the entries. The host database remains the source of truth.

It shows the records as they were when `php artisan molly:journal --project` last ran. Run the command again to refresh it.

## Task created

- Task UUID: aaaaaaaa\-3333\-4333\-8333\-000000000003
- Nickname: approved\-task
- Status: completed
- Created: 2026\-12\-01T09:00:00\+00:00
- Updated: 2026\-12\-02T11:30:15\+00:00
- Required test: tests/ThingTest\.php
- Test protection: protected
- Approved test digest: approved\-digest
- Display status: approved
- Lifecycle: created
- Lifecycle: approval\_requested
- Lifecycle: approval\_resolved

> Approved work


## Attempt 1

- Task UUID: aaaaaaaa\-3333\-4333\-8333\-000000000003
- Nickname: approved\-task
- Run UUID: bbbbbbbb\-0000\-4000\-8000\-000000000006
- Status: completed
- Created: 2026\-12\-01T09:05:00\+00:00
- Updated: 2026\-12\-02T12:00:00\+00:00

Summary:

> Approved run

#### Pest verification

Pest did not run.

- Status: Not recorded
- Tests: Not recorded
- Assertions: Not recorded
- Failures: Not recorded
- Errors: Not recorded
- Skipped: Not recorded

#### Tarpit review

- Status: Not recorded

- A: Not recorded
- B: Not recorded
- C: Not recorded
- D: Not recorded
- E: Not recorded
- F: Not recorded
- G: Not recorded

#### Clever measurements

Measurements are separate from Tarpit findings. Lower counts alone do not prove a simpler design.

- Before changes: Not recorded
- After changes: Not recorded


## Task created

- Task UUID: aaaaaaaa\-4444\-4444\-8444\-000000000004
- Nickname: stale\-approval
- Status: completed
- Created: 2026\-12\-01T09:30:00\+00:00
- Updated: 2026\-12\-02T11:30:15\+00:00
- Required test: tests/ThingTest\.php
- Test protection: protected
- Approved test digest: d
- Display status: awaiting\_approval
- Lifecycle: approval\_requested
- Lifecycle: approval\_resolved

> Approval for other files


## Attempt 1

- Task UUID: aaaaaaaa\-4444\-4444\-8444\-000000000004
- Nickname: stale\-approval
- Run UUID: bbbbbbbb\-0000\-4000\-8000\-000000000007
- Status: failed
- Created: 2026\-12\-01T09:35:00\+00:00
- Updated: 2026\-12\-02T12:00:00\+00:00

Failure:

> Nope

#### Pest verification

Pest did not run.

- Status: Not recorded
- Tests: Not recorded
- Assertions: Not recorded
- Failures: Not recorded
- Errors: Not recorded
- Skipped: Not recorded

#### Tarpit review

- Status: Not recorded

- A: Not recorded
- B: Not recorded
- C: Not recorded
- D: Not recorded
- E: Not recorded
- F: Not recorded
- G: Not recorded

#### Clever measurements

Measurements are separate from Tarpit findings. Lower counts alone do not prove a simpler design.

- Before changes: Not recorded
- After changes: Not recorded


## Task created

- Task UUID: aaaaaaaa\-1111\-4111\-8111\-000000000001
- Nickname: rich\-task
- Status: completed
- Created: 2026\-12\-01T10:00:00\+00:00
- Updated: 2026\-12\-02T11:30:15\+00:00
- Required test: tests/ThingTest\.php
- Test protection: protected
- Approved test digest: digest\_123
- Locked test digest: digest\_123
- Previous test digest: old\-digest
- Test lock approved by: mme \[human\]
- Test lock reason: locked\_by \*test\* \[redacted:MOLLY\_FIXTURE\_DB\_PASSWORD\]
- GitHub issue: https://github\.com/o/r/issues/1?key=\[redacted:MOLLY\_FIXTURE\_API\_TOKEN\]
- Issue digest: abc\_def
- GitHub comment: https://github\.com/o/r/issues/1\#c\-2
- Recorded pull request: https://github\.com/o/r/pull/2
- Recorded merge SHA: 0123456789abcdef
- Display status: merged
- Lifecycle: workspace\_prepared
- Lifecycle: created https://example\.test/older
- Lifecycle: agent\_started
- Lifecycle: created
- Lifecycle: pull\_request\_opened https://github\.com/o/r/pull/2?access=\[redacted:MOLLY\_FIXTURE\_API\_TOKEN\] abc\_123
- Lifecycle: merged deadbeefdeadbeef
- Lifecycle: future\.event https://example\.test/future

> Add \`Thing\` support\.
> Use \[redacted:api\_key\] and \[redacted:MOLLY\_FIXTURE\_API\_TOKEN\] \(\_\*\)
> �
> sa — &lt;script&gt;alert\(&\#039;x&\#039;\)&lt;/script&gt; &amp; more�
> tail \[redacted:MOLLY\_FIXTURE\_DB\_PASSWORD\]
> \[redacted:github\_token\] \[redacted:aws\_access\_key\]


## Task created

- Task UUID: aaaaaaaa\-2222\-4222\-8222\-000000000002
- Nickname: Unnamed
- Status: pending
- Created: 2026\-12\-01T10:00:00\+00:00
- Updated: 2026\-12\-02T11:30:15\+00:00
- Required test: tests/ThingTest\.php
- Test protection: protected
- Approved test digest: none
- Display status: pending

> Nothing yet


## Attempt 1

- Task UUID: aaaaaaaa\-1111\-4111\-8111\-000000000001
- Nickname: rich\-task
- Run UUID: bbbbbbbb\-0000\-4000\-8000\-000000000001
- Status: failed
- Created: 2026\-12\-01T10:05:00\+00:00
- Updated: 2026\-12\-02T12:00:00\+00:00

Summary:

> First try

Failure:

> RUN\_FAILED: used \[redacted:api\_key\] \[redacted:MOLLY\_FIXTURE\_API\_TOKEN\] \[redacted:MOLLY\_FIXTURE\_DB\_PASSWORD\] and \[redacted:app\_key\]

Stop reason:

> Stopped by &lt;person&gt; &amp; co

#### Pest verification

Pest failed in the Landlock sandbox of this computer.

- Status: failed
- Tests: 3
- Assertions: 5
- Failures: 1
- Errors: 0
- Skipped: 0

> Expected &quot;x&quot; got &lt;b&gt;y&lt;/b&gt;
> second line

#### Tarpit review

- Status: Not recorded

- A: Not recorded
- B: Not recorded
- C: Not recorded
- D: Not recorded
- E: Not recorded
- F: Not recorded
- G: Not recorded

#### Clever measurements

Measurements are separate from Tarpit findings. Lower counts alone do not prove a simpler design.

- Before changes: Not recorded
- After changes: Not recorded


## Attempt 2

- Task UUID: aaaaaaaa\-1111\-4111\-8111\-000000000001
- Nickname: rich\-task
- Run UUID: bbbbbbbb\-0000\-4000\-8000\-000000000002
- Status: completed
- Created: 2026\-12\-01T10:10:00\+00:00
- Updated: 2026\-12\-02T12:00:00\+00:00

Summary:

> Done\.
> Second line with �
>  and \[redacted:api\_key\] \[redacted:MOLLY\_FIXTURE\_API\_TOKEN\] \[redacted:MOLLY\_FIXTURE\_DB\_PASSWORD\]
> third\_line\* \[redacted:jwt\]

#### Pest verification

Pest passed in a Linux container, with Landlock inside.

- Status: passed
- Tests: 12
- Assertions: 30
- Failures: 0
- Errors: 0
- Skipped: 2

> warn

#### Authored test check

- Classification: test\_broken
- Reason: Cannot run: \_x\_
- Cause syntax\_error: Line 3 \(here\) is wrong\.
  - it does a\_b
  - c\.d \#1
- Cause 5: Not recorded

#### Verification receipts

- pest: passed / abc123
- tarpit: Not recorded / Not recorded

#### Tarpit review

- Status: needs\_changes

- A: pass

> line1
> line2 \`code\`

- B: skipped
- C: Not recorded
- D: fail
- E: Not recorded
- F: Not recorded
- G: Not recorded

> Because


> It broke


Finding D: high / accidental
- File: app/Thing\.php:12

> Too much
> state

Suggested change:

> Derive it


Finding Not recorded: Not recorded / Not recorded
- File: Not recorded:Not recorded

> Not recorded

Suggested change:

> Not recorded


#### Clever measurements

Measurements are separate from Tarpit findings. Lower counts alone do not prove a simpler design.

- Before changes: ok

> Measured


> All files

- line\-count: ok
  - total lines: 120
  - blank lines: 10\.5
  - ratio: 0\.3
  - flag: yes
  - off: no
  - text: 12
  - big: 1\.0E\+25
  - small: 1\.0E\-5
  - whole: 3
  - neg: \-2
  - Warning: w1
  - Warning: 2
  - Warning: Not recorded

> none

- k2: skipped

> nope

- Not recorded: Not recorded
  - a b: 1
- After changes: skipped

> No tool


Limitations of these measurements:

- line\-count: c1
- line\-count: c2
- k2: c1


## Attempt 3

- Task UUID: aaaaaaaa\-1111\-4111\-8111\-000000000001
- Nickname: rich\-task
- Run UUID: bbbbbbbb\-0000\-4000\-8000\-000000000003
- Status: stopped
- Created: 2026\-12\-01T10:10:00\+00:00
- Updated: 2026\-12\-02T12:00:00\+00:00

#### Pest verification

Pest did not run.

- Status: Not recorded
- Tests: Not recorded
- Assertions: Not recorded
- Failures: Not recorded
- Errors: Not recorded
- Skipped: Not recorded

#### Tarpit review

- Status: Not recorded

- A: Not recorded
- B: Not recorded
- C: Not recorded
- D: Not recorded
- E: Not recorded
- F: Not recorded
- G: Not recorded

#### Clever measurements

Measurements are separate from Tarpit findings. Lower counts alone do not prove a simpler design.

- Before changes: Not recorded
- After changes: Not recorded


## Attempt 4

- Task UUID: aaaaaaaa\-1111\-4111\-8111\-000000000001
- Nickname: rich\-task
- Run UUID: bbbbbbbb\-0000\-4000\-8000\-000000000004
- Status: failed
- Created: 2026\-12\-01T10:20:00\+00:00
- Updated: 2026\-12\-02T12:00:00\+00:00

#### Pest verification

Pest did not run.

- Status: Not recorded
- Tests: Not recorded
- Assertions: Not recorded
- Failures: Not recorded
- Errors: Not recorded
- Skipped: Not recorded

#### Tarpit review

- Status: Not recorded

- A: Not recorded
- B: Not recorded
- C: Not recorded
- D: Not recorded
- E: Not recorded
- F: Not recorded
- G: Not recorded

#### Clever measurements

Measurements are separate from Tarpit findings. Lower counts alone do not prove a simpler design.

- Before changes: Not recorded
- After changes: Not recorded


## Attempt 5

- Task UUID: aaaaaaaa\-1111\-4111\-8111\-000000000001
- Nickname: rich\-task
- Run UUID: bbbbbbbb\-0000\-4000\-8000\-000000000005
- Status: completed
- Created: 2026\-12\-01T10:21:00\+00:00
- Updated: 2026\-12\-02T12:00:00\+00:00

Failure:

> E: &lt;b&gt;&amp;amp;&lt;/b&gt;

#### Pest verification

Pest did not run.

- Status: Not recorded
- Tests: Not recorded
- Assertions: Not recorded
- Failures: Not recorded
- Errors: Not recorded
- Skipped: Not recorded

#### Tarpit review

- Status: x

- A: Not recorded
- B: Not recorded
- C: Not recorded
- D: Not recorded
- E: Not recorded
- F: Not recorded
- G: Not recorded

No findings recorded.

#### Clever measurements

Measurements are separate from Tarpit findings. Lower counts alone do not prove a simpler design.

- Before changes: Not recorded
- After changes: Not recorded


## Task created

- Task UUID: aaaaaaaa\-5555\-4555\-8555\-000000000005
- Nickname: merged\-pr
- Status: completed
- Created: 2026\-12\-03T08:00:00\+00:00
- Updated: 2026\-12\-02T11:30:15\+00:00
- Required test: tests/ThingTest\.php
- Test protection: writable for this task
- Approved test digest: none
- Display status: merged

> Merged elsewhere


