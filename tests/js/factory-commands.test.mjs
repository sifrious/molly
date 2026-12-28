import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { Commands, Provenance, recordedSince, sendCommand } from '../../resources/js/factory-commands.jsx';
import { QueuePlace } from '../../resources/js/factory-board.jsx';

/*
 * MME-10118. A command's answer is whether Molly took it. The outcome of the run is what the board
 * reads afterwards, and a command that is off says why.
 */

const answer = (body, status = 200) => async (url, init) => ({ ok: status < 300, status, json: async () => body, url, init });

test('sends the status the page showed and reads the answer Molly gave', async () => {
    const seen = [];
    const fetcher = async (url, init) => {
        seen.push({ url, init });

        return { ok: true, status: 200, json: async () => ({ command: 'start', outcome: 'accepted', message: 'Start requested.' }) };
    };

    assert.equal((await sendCommand('/molly/tasks/t1/start', 'pending', fetcher)).outcome, 'accepted');
    assert.deepEqual(JSON.parse(seen[0].init.body), { expected_status: 'pending' });
    assert.equal(seen[0].init.method, 'POST');
    await assert.rejects(sendCommand('/x', 'pending', answer({ message: 'The given data was invalid.', errors: { expected_status: ['The selected expected status is invalid.'] } }, 422)), /The selected expected status is invalid\./);
    await assert.rejects(sendCommand('/x', 'pending', answer({ html: true })), /without an outcome/);
});

test('says nothing was recorded until the card changes, and never for a refused command', () => {
    const card = { state: 'queued', stateLabel: 'Queued', reason: 'pending', cursor: 4, updatedAt: 100, runId: null };
    const sent = { outcome: 'accepted', card: { state: 'queued', cursor: 4, updatedAt: 100, runId: null } };

    assert.equal(recordedSince(sent, card), null);
    assert.deepEqual(recordedSince(sent, { ...card, state: 'executing', stateLabel: 'Executing', reason: 'claimed', updatedAt: 200, runId: 'r1' }), { state: 'executing', stateLabel: 'Executing', reason: 'claimed' });
    assert.deepEqual(recordedSince(sent, { ...card, state: 'technically_blocked', stateLabel: 'Technically blocked', reason: 'start_refused', cursor: 5 }).state, 'technically_blocked');
    assert.equal(recordedSince({ ...sent, outcome: 'refused' }, { ...card, state: 'executing' }), null);
    assert.equal(recordedSince(null, card), null);
});

test('shows each command, off with its reason where the owning action would not take it', () => {
    const card = {
        title: 'Card a', taskStatus: 'failed', state: 'failed', cursor: 1, updatedAt: 1, runId: 'r1',
        commands: [
            { command: 'start', enabled: false, why: 'Only a pending task can start. This one is failed.', url: '/molly/tasks/a/start' },
            { command: 'retry', enabled: true, why: null, url: '/molly/tasks/a/retry' },
            { command: 'stop', enabled: false, why: 'Only a pending or running task can be stopped. This one is failed.', url: '/molly/tasks/a/stop' },
            { command: 'resume', enabled: false, why: 'Molly has no resume for a saved task.', url: null },
        ],
    };
    const html = renderToStaticMarkup(createElement(Commands, { card }));

    assert.match(html, /<button type="button" class="button ghost" disabled="" aria-describedby="why-start">Start<\/button><span id="why-start" class="soft">Only a pending task can start\. This one is failed\.<\/span>/);
    assert.match(html, /<button type="button" class="button ghost">Retry<\/button>/);
    assert.match(html, /disabled="" aria-describedby="why-resume">Resume<\/button>/);
    assert.match(html, /Status failed/);
    assert.equal(html.includes('factory-receipt'), false, 'no answer before a command was sent');
    assert.equal(renderToStaticMarkup(createElement(Commands, { card: { ...card, commands: [] } })), '');
});

test('shows a delivery step only for a receipt on record, and why the others are missing', () => {
    const html = renderToStaticMarkup(createElement(Provenance, { steps: [
        { step: 'verified', recorded: true, receipt: 'Receipt pest PASS', digest: 'e'.repeat(64), why: null },
        { step: 'approved', recorded: false, receipt: null, digest: null, why: 'No approval is on record. A verified change is not an approved one.' },
        { step: 'deploy', recorded: false, receipt: null, digest: null, why: 'Molly records no deploy, so none is shown.' },
    ] }));

    assert.match(html, /<li data-recorded="true"><span class="name">Verified<\/span><span class="value">On record<\/span><span class="more-text">Receipt pest PASS <code title="e{64}">e{12}<\/code><\/span><\/li>/);
    assert.match(html, /<span class="name">Approved<\/span><span class="value">Not on record<\/span><span class="more-text">No approval is on record\. A verified change is not an approved one\.<\/span>/);
    assert.match(html, /<span class="name">Deploy<\/span><span class="value">Not on record<\/span>/);
});

test('says where a start waits, that none was asked for, or that the order is unknown', () => {
    const text = (queue) => renderToStaticMarkup(createElement(QueuePlace, { queue }));

    assert.equal(text({ known: true, requested: true, position: 2, of: 3, retry: false, reserved: false, name: 'default' }), 'Start waits in the queue, 2 of 3.');
    assert.equal(text({ known: true, requested: true, position: 1, of: 1, retry: true, reserved: true, name: 'orb-blue' }), 'Retry taken by a worker on orb-blue.');
    assert.equal(text({ known: true, requested: false, why: 'No start or retry of this task waits in the queue.' }), 'No start or retry of this task waits in the queue.');
    assert.equal(text({ known: false, why: 'The redis queue connection keeps no record Molly reads, so the order of the queue is unknown.' }), 'Queue order unknown. The redis queue connection keeps no record Molly reads, so the order of the queue is unknown.');
});
