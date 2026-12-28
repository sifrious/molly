import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { approvable, approvalOf, Receipts, ReviewPanel, ReviewQueue, sendApprovals } from '../../resources/js/factory-review.jsx';
import { board, card } from './support.mjs';

/*
 * MME-10117. The page sends what the person read, matches each answer to its request, and shows
 * a receipt only for an answer Molly gave.
 */

const review = (id, authority = 'web', extra = {}) => ({
    candidate: authority === 'web' ? `task:${id}:1` : null, kind: 'task', workspace: '/srv/apps/orchard', runId: `run-${id}-0000`, attempt: 1, revision: '1'.repeat(40),
    digest: id.padEnd(64, '0'), digestOf: 'The files.', diffDigest: 'd'.repeat(64), scope: ['app/Greeting.php'], authority, why: authority === 'web' ? null : 'Approve it in a terminal.',
    terminal: authority === 'terminal' ? `molly-gate approve --task <task.json> --run-id run-${id}` : null, gate: null, inboxUrl: authority === 'web' ? `/molly/needs-you/task/${id}` : null, ...extra,
});

const reviewBoard = () => ({
    ...board([
        card('a', 'verified', { review: review('a'), url: '/molly/factory/tasks/a' }),
        card('b', 'verified', { review: review('b', 'terminal'), url: '/molly/factory/tasks/b' }),
        card('c', 'queued', { review: null, url: '/molly/factory/tasks/c' }),
    ], 1),
    approvalsUrl: '/molly/needs-you/approvals',
});

test('offers only the candidates this page may approve, as the person read them', () => {
    const factory = reviewBoard();

    assert.deepEqual(approvable(factory).map((one) => one.id), ['a']);
    assert.deepEqual(approvalOf(review('a')), { candidate: 'task:a:1', run: 'run-a-0000', digest: 'a'.padEnd(64, '0'), workspace: '/srv/apps/orchard' });
});

test('posts JSON with the CSRF cookie, and refuses an answer for another request', async () => {
    globalThis.document = { cookie: 'other=1; XSRF-TOKEN=token%3Dvalue' };
    const sent = [];
    const answer = (body, status = 200) => async (url, init) => {
        sent.push({ url, init });

        return { ok: status < 300, status, json: async () => body };
    };
    try {
        const results = await sendApprovals('/molly/needs-you/approvals', 'req-1', [approvalOf(review('a'))], answer({ request: 'req-1', results: [{ candidate: 'task:a:1', outcome: 'accepted' }] }));

        assert.deepEqual(results, [{ candidate: 'task:a:1', outcome: 'accepted' }]);
        assert.equal(sent[0].init.method, 'POST');
        assert.equal(sent[0].init.headers['X-XSRF-TOKEN'], 'token=value');
        assert.equal(sent[0].init.headers.Accept, 'application/json');
        assert.deepEqual(JSON.parse(sent[0].init.body), { request: 'req-1', items: [approvalOf(review('a'))] });

        await assert.rejects(sendApprovals('/x', 'req-2', [], answer({ request: 'req-1', results: [] })), /another request/);
        await assert.rejects(sendApprovals('/x', 'req-3', [], answer({ message: 'Invalid.', errors: { 'items.0.digest': ['The digest field format is invalid.'] } }, 422)), /The digest field format is invalid\./);
        await assert.rejects(sendApprovals('/x', 'req-4', [], answer(null, 419)), /Molly answered 419\./);
    } finally {
        delete globalThis.document;
    }
});

test('shows a receipt for each answer, in the order sent, and none before Molly answered', () => {
    const results = [
        { candidate: 'task:a:1', title: 'Card a', outcome: 'accepted', code: null, message: 'Approved.', receipt: { digest: 'a'.repeat(64) } },
        { candidate: 'task:b:1', title: 'Card b', outcome: 'stale', code: 'DIGEST_CHANGED', message: 'Read it again.', receipt: null },
        { candidate: 'task:c:1', title: 'Card c', outcome: 'refused', code: 'ALREADY_DECIDED', message: 'Reopen it first.', receipt: null },
    ];
    const html = renderToStaticMarkup(createElement(Receipts, { results }));

    assert.match(html, /^<ol class="factory-receipts" role="status" aria-live="polite">/);
    assert.deepEqual([...html.matchAll(/--order:(\d)/g)].map((match) => match[1]), ['0', '1', '2']);
    assert.deepEqual([...html.matchAll(/<strong>([^<]+)<\/strong>/g)].map((match) => match[1]), ['Approved', 'Stale, not approved', 'Refused']);
    assert.match(html, /<code>DIGEST_CHANGED<\/code>/);

    const queue = renderToStaticMarkup(createElement(ReviewQueue, { factory: reviewBoard() }));
    assert.equal(queue.includes('factory-receipt'), false, 'no receipt and no moved card before an answer');
    assert.match(queue, /<input type="checkbox"\/>/);
    assert.equal((queue.match(/type="checkbox"/g) ?? []).length, 1, 'a terminal approval has no checkbox');
    assert.match(queue, /1 approved in a terminal only/);
    assert.match(queue, /disabled="">Approve 0 selected<\/button>/);
});

test('shows the digest, the checks and the decision that fits each candidate', () => {
    const evidence = {
        tests: { red: { status: 'recorded', classification: 'missing_behavior' }, green: { commands: [{ command: 'vendor/bin/pest', exitStatus: 0, ran: true }], blockers: [], uncertainty: ['pass_means: the tests passed'] }, protected: [{ path: 'tests/GreetingTest.php', digest: 'b'.repeat(64) }] },
        tarpit: { checks: 'ABCDEFG'.split('').map((code) => ({ code, status: code === 'D' ? 'skipped' : 'passed' })), findings: [] },
    };
    const page = (one) => renderToStaticMarkup(createElement(ReviewPanel, { card: { ...card('a', 'verified'), problems: [], blockers: [], evidence, review: one }, approvalsUrl: '/molly/needs-you/approvals' }));

    const web = page(review('a'));
    assert.match(web, /<code class="factory-digest">a0{63}<\/code>/);
    assert.match(web, /Exit 0/);
    assert.match(web, /6 of 7 passed/);
    assert.match(web, /D skipped/);
    assert.match(web, /pass_means: the tests passed/);
    assert.match(web, /tests\/GreetingTest\.php/);
    assert.match(web, />Approve this change<\/button>/);
    assert.match(web, /href="\/molly\/needs-you\/task\/a">Reject, send back or answer in the inbox<\/a>/);

    const terminal = page(review('b', 'terminal', { gate: { check: 'molly-gate check --task <task.json> --approval --run-id run-b', receipt: { id: 'dec-000002-approval', by: 'mary', at: 0, digest: 'c'.repeat(64), withoutPass: false } } }));
    assert.equal(terminal.includes('Approve this change'), false, 'no browser approval where only a terminal may approve');
    assert.match(terminal, /<pre class="output" tabindex="0"><code>molly-gate approve --task &lt;task.json&gt; --run-id run-b<\/code><\/pre>/);
    assert.match(terminal, /The gate log holds approval <code>dec-000002-approval<\/code>/);
    assert.equal(renderToStaticMarkup(createElement(ReviewPanel, { card: { ...card('c', 'queued'), review: null } })), '');
});
