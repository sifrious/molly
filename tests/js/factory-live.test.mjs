import { test } from 'node:test';
import assert from 'node:assert/strict';
import { backoff, cardsOf, createLive, LIMITS, merge, receive } from '../../resources/js/factory-live.js';
import { board, card, changes, clock, network, settle, snapshot, unchanged } from './support.mjs';

/*
 * MME-10115. The poller of an open Factory page, with a clock and a network the test drives.
 */

function open(initial, { scope = null } = {}) {
    const time = clock();
    const net = network();
    const seen = [];
    const live = createLive({
        value: initial,
        url: (current, wantsSnapshot) => (wantsSnapshot ? `${current.liveUrl}?snapshot` : `${current.liveUrl}?cursor=${current.revision.cursor}`),
        fetch: net.fetch,
        timers: time.timers,
        now: time.now,
        scope,
        onChange: (state) => seen.push(state),
    });
    live.start();

    return { time, net, live, seen, shown: () => live.state().value, connection: () => live.state().connection };
}

const isSnapshotRequest = (request) => request.url.searchParams.has('snapshot');

test('waits five seconds, then doubles the wait after each failure up to one minute', () => {
    assert.deepEqual([0, 1, 2, 3, 4, 5, 9].map((failures) => backoff(failures)), [5000, 10000, 20000, 40000, 60000, 60000, 60000]);
    assert.equal(LIMITS.timeout, 10000);
});

test('merges held cards by ID and revision and refuses a card it does not hold', () => {
    const before = board([card('a', 'queued'), card('b', 'executing')], 1);
    const after = board([card('a', 'executing'), card('b', 'executing')], 2);

    const merged = merge(before, changes(before, after).board);
    assert.deepEqual(merged, after);
    assert.equal(cardsOf(merged).find((one) => one.id === 'b'), cardsOf(before).find((one) => one.id === 'b'));

    const unknown = { ...changes(before, after).board };
    unknown.states = unknown.states.map((state) => ({ ...state, cards: state.cards.map((one) => (one.id === 'b' ? { ...one, rev: 'ffffffffffffffff' } : one)) }));
    assert.equal(merge(before, unknown), null);
});

test('applies changes that follow its cursor, and discards duplicates, stale and unrelated answers', () => {
    const one = board([card('a', 'queued')], 1);
    const two = board([card('a', 'executing')], 2);
    const three = board([card('a', 'verified')], 3);

    assert.equal(receive(one, changes(one, two)).outcome, 'applied');
    assert.equal(receive(two, changes(one, two)).outcome, 'unchanged', 'the same answer twice');
    assert.equal(receive(two, unchanged(two)).outcome, 'unchanged');
    assert.deepEqual(receive(three, changes(one, two)), { value: three, outcome: 'snapshot', reason: 'stale' });
    assert.deepEqual(receive(two, changes(one, three)), { value: two, outcome: 'snapshot', reason: 'gap' });
    assert.deepEqual(receive(two, unchanged(one)), { value: two, outcome: 'snapshot', reason: 'stale' });
    assert.deepEqual(receive(one, { status: 'reset', reason: 'instance_changed', revision: two.revision, build: 'build1' }), { value: one, outcome: 'snapshot', reason: 'instance_changed' });
    assert.deepEqual(receive(one, { status: 'reset', reason: 'build_changed', build: 'build2' }), { value: one, outcome: 'reload', reason: 'build_changed' }, 'the controller answers this without a revision');
    assert.deepEqual(receive(one, { status: 'snapshot', build: 'build1' }), { value: one, outcome: 'snapshot', reason: 'answer_invalid' });
    assert.deepEqual(receive(one, { status: 'reset', reason: 'build_changed', revision: two.revision, build: 'build2' }), { value: one, outcome: 'reload', reason: 'build_changed' });
    assert.deepEqual(receive(one, { status: 'reset', reason: 'schema_changed', revision: two.revision, build: 'build1' }), { value: one, outcome: 'reload', reason: 'schema_changed' });
    assert.equal(receive(one, snapshot(board([], 2, { build: 'build2' }))).outcome, 'reload');
    assert.equal(receive(one, { ...snapshot(two), revision: { ...two.revision, schema: 3 } }).outcome, 'reload');
    assert.deepEqual(receive(one, snapshot(board([], 2, { scope: 'vineyard' })), { scope: null }), { value: one, outcome: 'snapshot', reason: 'scope_changed' });
    assert.equal(receive(one, null).outcome, 'snapshot');
    assert.deepEqual(receive(three, snapshot(two)), { value: two, outcome: 'applied', reason: null }, 'a snapshot is the authority, even when older');
});

test('replays the same final board from changes in any delivery order', async () => {
    const boards = [1, 2, 3, 4].map((n) => board([card('a', ['queued', 'executing', 'verified', 'delivered'][n - 1]), card('b', 'queued'), card('c', n > 2 ? 'failed' : 'executing')], n));
    const answers = [changes(boards[0], boards[1]), changes(boards[1], boards[2]), changes(boards[2], boards[3])];

    let inOrder = boards[0];
    for (const answer of answers) {
        inOrder = receive(inOrder, answer).value;
    }
    let shuffled = boards[0];
    for (const answer of [answers[1], answers[0], answers[0], answers[2], answers[1], answers[2]]) {
        const result = receive(shuffled, answer);
        shuffled = result.value;
        if (result.outcome === 'snapshot') {
            shuffled = receive(shuffled, snapshot(boards[3])).value;
        }
    }

    assert.deepEqual(inOrder, boards[3]);
    assert.deepEqual(shuffled, boards[3]);
});

test('polls every five seconds with its cursor and never sends two requests at once', async () => {
    const one = board([card('a', 'queued')], 1);
    const page = open(one);

    assert.equal(page.net.requests.length, 0);
    await page.time.advance(5000);
    assert.equal(page.net.requests.length, 1);
    assert.equal(page.net.last().url.searchParams.get('cursor'), one.revision.cursor);
    assert.equal(page.net.last().init.method, undefined, 'a GET, which changes nothing on the server');

    page.live.refresh();
    page.live.refresh();
    await page.time.advance(4000);
    assert.equal(page.net.requests.length, 1, 'no second request while one is out');

    page.net.last().answer(unchanged(one));
    await settle();
    await page.time.advance(5000);
    assert.equal(page.net.requests.length, 2);
    assert.equal(page.connection().status, 'live');
});

test('shows a disconnected board, backs off, and reads a snapshot when the server answers again', async () => {
    const one = board([card('a', 'queued')], 1);
    const two = board([card('a', 'executing')], 2);
    const page = open(one);
    const waits = [];

    await page.time.advance(5000);
    for (const expected of [10000, 20000, 40000, 60000, 60000]) {
        const before = page.time.now();
        page.net.last().fail();
        await settle();
        assert.equal(page.connection().status, 'disconnected');
        assert.deepEqual(page.shown(), one, 'the board stays as it was read');
        const count = page.net.requests.length;
        await page.time.advance(expected - 1);
        assert.equal(page.net.requests.length, count, 'no request before the backoff ends');
        await page.time.advance(1);
        waits.push(page.time.now() - before);
        assert.ok(isSnapshotRequest(page.net.last()), 'a reconnect reads a snapshot');
    }
    assert.deepEqual(waits, [10000, 20000, 40000, 60000, 60000]);

    page.net.last().answer(snapshot(two));
    await settle();
    assert.deepEqual(page.shown(), two);
    assert.equal(page.connection().status, 'live');
    assert.equal(page.connection().failures, 0);
    await page.time.advance(5000);
    assert.ok(! isSnapshotRequest(page.net.last()), 'back to changes after the snapshot');
});

test('cancels a request that takes longer than the timeout', async () => {
    const page = open(board([card('a', 'queued')], 1));

    await page.time.advance(5000);
    const slow = page.net.last();
    await page.time.advance(LIMITS.timeout);
    assert.equal(slow.settled, true);
    assert.equal(page.connection().status, 'disconnected');
    assert.equal(page.connection().reason, 'timeout');
});

test('reads a new snapshot at once when the server restarted against other records', async () => {
    const one = board([card('a', 'queued')], 1);
    const fresh = board([card('z', 'queued')], 1, { instance: 'inst2' });
    const page = open(one);

    await page.time.advance(5000);
    page.net.last().answer({ status: 'reset', reason: 'instance_changed', revision: fresh.revision, build: fresh.build });
    await settle();
    await page.time.advance(0);
    assert.ok(isSnapshotRequest(page.net.last()));
    page.net.last().answer(snapshot(fresh));
    await settle();

    assert.deepEqual(page.shown(), fresh);
});

test('stops and says so when the server runs another build', async () => {
    const one = board([card('a', 'queued')], 1);
    const page = open(one);

    await page.time.advance(5000);
    page.net.last().answer({ status: 'reset', reason: 'build_changed', revision: board([], 2).revision, build: 'build2' });
    await settle();
    await page.time.advance(120000);

    assert.equal(page.connection().status, 'reload');
    assert.equal(page.net.requests.length, 1);
    assert.deepEqual(page.shown(), one);
});

test('ignores a delayed answer that a later request replaced', async () => {
    const one = board([card('a', 'queued')], 1);
    const two = board([card('a', 'executing')], 2);
    const three = board([card('a', 'verified')], 3);
    const page = open(one);

    await page.time.advance(5000);
    const delayed = page.net.last();
    page.live.visible(false);
    page.live.visible(true);
    await page.time.advance(0);
    const later = page.net.last();
    assert.notEqual(later, delayed);

    later.answer(snapshot(three));
    await settle();
    delayed.answer(changes(one, two));
    await settle();

    assert.deepEqual(page.shown(), three);
});

test('pauses while the tab is hidden and reads a snapshot when it is shown', async () => {
    const one = board([card('a', 'queued')], 1);
    const two = board([card('a', 'executing')], 2);
    const page = open(one);

    page.live.visible(false);
    assert.equal(page.connection().status, 'paused');
    await page.time.advance(600000);
    assert.equal(page.net.requests.length, 0, 'no request while hidden');

    page.live.visible(true);
    await page.time.advance(0);
    assert.ok(isSnapshotRequest(page.net.last()));
    page.net.last().answer(snapshot(two));
    await settle();
    assert.deepEqual(page.shown(), two);
    assert.equal(page.connection().status, 'live');
});

test('replays nothing while offline and reads a snapshot when the browser is back online', async () => {
    const one = board([card('a', 'queued')], 1);
    const three = board([card('a', 'delivered')], 3);
    const page = open(one);

    await page.time.advance(5000);
    const cut = page.net.last();
    page.live.online(false);
    assert.equal(cut.settled, true, 'the open request is cancelled');
    assert.equal(page.connection().status, 'offline');
    await page.time.advance(300000);
    assert.equal(page.net.requests.length, 1);

    page.live.online(true);
    await page.time.advance(0);
    assert.ok(isSnapshotRequest(page.net.last()));
    page.net.last().answer(snapshot(three));
    await settle();
    assert.deepEqual(page.shown(), three);
});

test('never shows an answer for a workspace the page left', async () => {
    const every = board([card('a', 'queued'), card('b', 'queued')], 1);
    const orchard = board([card('a', 'queued')], 1, { scope: 'orchard' });
    const left = open(every);
    await left.time.advance(5000);
    const inFlight = left.net.last();

    // The page switched workspace: Inertia gave a new snapshot, and the old poller stopped.
    left.live.stop();
    const switched = open(orchard, { scope: 'orchard' });
    inFlight.answer(changes(every, board([card('a', 'executing'), card('b', 'queued')], 2)));
    await settle();
    assert.equal(left.seen.length, 0);

    await switched.time.advance(5000);
    switched.net.last().answer(snapshot(board([card('b', 'queued')], 2)));
    await settle();
    assert.deepEqual(switched.shown(), orchard, 'a board of every workspace is not shown in the orchard');
    assert.ok(isSnapshotRequest((await switched.time.advance(0), switched.net.last())));
});

test('says the board may be out of date when no answer came for twenty seconds', async () => {
    const page = open(board([card('a', 'queued')], 1));
    page.live.refresh();

    await page.time.advance(LIMITS.staleAfter);

    assert.ok(['stale', 'disconnected'].includes(page.connection().status));
});

test('reaches the same board through repeated reconnects', async () => {
    const boards = [1, 2, 3].map((n) => board([card('a', ['queued', 'executing', 'verified'][n - 1])], n));
    const page = open(boards[0]);

    for (let round = 0; round < 4; round++) {
        await page.time.advance(backoff(page.connection().failures));
        page.net.last().fail();
        await settle();
    }
    await page.time.advance(backoff(page.connection().failures));
    page.net.last().answer(snapshot(boards[1]));
    await settle();
    assert.equal(page.connection().via, 'snapshot', 'a reconnect is shown without motion');
    await page.time.advance(5000);
    page.net.last().answer(changes(boards[1], boards[2]));
    await settle();
    assert.equal(page.connection().via, 'changes');
    await page.time.advance(5000);
    page.net.last().answer(unchanged(boards[2]));
    await settle();
    assert.equal(page.connection().via, 'changes', 'an unchanged answer keeps how the board arrived');

    assert.deepEqual(page.shown(), boards[2]);
    assert.equal(page.net.requests.every((request) => request.url.pathname === '/molly/factory/live'), true, 'only the live URL is read');
});
