import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { accent, announcement, MOTION, play, settle, transitions } from '../../resources/js/factory-motion.js';
import { receive } from '../../resources/js/factory-live.js';
import { Board } from '../../resources/js/factory-board.jsx';
import { board, card, changes } from './support.mjs';

/*
 * MME-10116. Motion only moves pixels: the same readings give the same board and the same markup
 * with motion on or off, and a new reading never leaves a mark behind.
 */

const worker = (id, cardId = null, title = null) => ({
    id, key: `claim:${id}`, kind: 'claim', label: `Claim ${id}`, slot: false, state: cardId ? 'assigned' : 'idle', reason: 'claimed', leaseId: null, generation: null,
    assignment: cardId ? { cardKey: `k-${cardId}`, cardId, workspace: 'w', title, label: '', url: `/molly/factory/tasks/${cardId}` } : null,
    lastAssignment: null, heartbeat: { heartbeatAt: null, expiresAt: null, staleAfterSeconds: null, stale: null }, facts: {},
});

function fullBoard(cards, n, workers = []) {
    const one = board(cards, n, { workers });

    return {
        ...one,
        total: cards.length,
        allUrl: '/molly/factory',
        workspaces: [],
        claimable: { start: 0, retry: 0 },
        capacity: { slots: { value: 1, basis: 'configured' }, leaseSeconds: { value: 120, basis: 'configured' }, memoryHeadroomGb: { value: null, basis: 'unknown' }, memoryAvailable: { value: null, basis: 'unknown' }, multiWorkerReason: 'One worker.' },
        problems: [],
        cursor: { lifecycle_sequence: n, records: 3, digest: 'd' },
        error: null,
        states: one.states.map((state) => ({ ...state, meaning: `Meaning of ${state.id}`, moreUrl: null, cards: state.cards.map(full) })),
    };
}

function full(one) {
    return {
        origin: 'task', taskId: `task-${one.id}`, localId: one.id, ticket: null, ticketStatus: null, category: null, workspaceLabel: 'orchard', reason: 'r', phase: null, attempt: 1, attempts: 1,
        approval: null, delivered: [], problems: [], blockers: [], claimable: null, startedAt: null, endedAt: null, updatedAt: 1, url: `/molly/factory/tasks/${one.id}`, ...one,
    };
}

const markup = (factory, reduced, said = '') => renderToStaticMarkup(createElement(Board, { factory, lane: 'queued', setLane: () => {}, other: 'failed', setOther: () => {}, reduced, said }));

test('names the cards that moved, the ones confirmed, and the workers that took a card', () => {
    const before = board([card('a', 'queued'), card('b', 'executing'), card('c', 'executing')], 1, { workers: [worker('w1'), worker('w2', 'b', 'Card b')] });
    const after = board([card('a', 'executing'), card('b', 'verified'), card('c', 'executing'), card('new', 'queued')], 2, { workers: [worker('w1', 'a', 'Card a'), worker('w2'), worker('w3', 'c', 'Card c')] });

    const change = transitions(before, after);

    assert.deepEqual(change.moved.map((move) => [move.id, move.from, move.to]), [['a', 'queued', 'executing'], ['b', 'executing', 'verified']]);
    assert.deepEqual(change.confirmed, ['b']);
    assert.deepEqual(change.assigned, [
        { workerId: 'w1', worker: 'Claim w1', cardId: 'a', title: 'Card a' },
        { workerId: 'w3', worker: 'Claim w3', cardId: 'c', title: 'Card c' },
    ], 'w2 let go of b, and a worker new to the roster with a card took it');
    assert.equal(announcement(change), 'Card a moved from queued to executing. Card b moved from executing to verified. Claim w1 took Card a. Claim w3 took Card c.');
    assert.deepEqual(transitions(after, after), { moved: [], confirmed: [], assigned: [] }, 'the same reading twice changes nothing');
});

test('announces at most five changes of one reading and counts the rest', () => {
    const ids = ['a', 'b', 'c', 'd', 'e', 'f', 'g'];
    const change = transitions(board(ids.map((id) => card(id, 'queued')), 1), board(ids.map((id) => card(id, 'executing')), 2));

    assert.equal(change.moved.length, 7);
    assert.match(announcement(change), /^(Card [a-e] moved from queued to executing\. ){5}2 more changes on the board\.$/);
    assert.equal(announcement({ moved: [], assigned: [] }), '');
});

test('follows rapid transitions one reading at a time', () => {
    const readings = ['queued', 'executing', 'verified', 'delivered'].map((state, index) => board([card('a', state)], index + 1));
    const steps = readings.slice(1).map((reading, index) => transitions(readings[index], reading).moved.map((move) => `${move.from}>${move.to}`));

    assert.deepEqual(steps, [['queued>executing'], ['executing>verified'], ['verified>delivered']]);
});

test('gives each worker one of the six worker colours, the same each time', () => {
    assert.equal(accent('3f2a9c01aa22'), accent('3f2a9c01aa22'));
    assert.match(accent('3f2a9c01aa22'), /^var\(--wcol-[1-6]\)$/);
    assert.equal(new Set(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k'].map(accent)).size > 2, true);
});

/** A DOM with boxes the test sets, and the animations the code starts. */
function fakeDom(boxes) {
    const animations = [];
    const body = [];
    const element = (attributes, box) => {
        const node = {
            dataset: {}, attributes: { ...attributes }, style: {}, classes: new Set(), running: [], box,
            getBoundingClientRect: () => node.box,
            animate(frames, options) {
                const animation = { frames, options, node, onfinish: null, oncancel: null, cancelled: false, cancel() {
                    this.cancelled = true;
                    node.running = node.running.filter((one) => one !== this);
                    this.oncancel?.();
                } };
                node.running.push(animation);
                animations.push(animation);

                return animation;
            },
            getAnimations: () => [...node.running],
            cloneNode: () => element({ ...node.attributes }, node.box),
            setAttribute(name, value) {
                node.attributes[name] = value;
            },
            removeAttribute(name) {
                delete node.attributes[name];
            },
            classList: { add: (name) => node.classes.add(name) },
            remove() {
                body.splice(body.indexOf(node), 1);
            },
        };
        for (const [name, value] of Object.entries(attributes)) {
            if (name.startsWith('data-')) {
                node.dataset[name.slice(5).replace(/-(\w)/g, (_, letter) => letter.toUpperCase())] = value;
            }
        }

        return node;
    };
    const nodes = [];
    const add = (attributes, box) => {
        const node = element(attributes, box);
        nodes.push(node);

        return node;
    };
    const match = (selector) => {
        const exact = /^\[([\w-]+)(?:="([^"]*)")?\]$/.exec(selector);

        return (node) => exact !== null && exact[1] in node.attributes && (exact[2] === undefined || node.attributes[exact[1]] === exact[2]);
    };
    const root = { querySelectorAll: (selector) => nodes.filter(match(selector)), querySelector: (selector) => nodes.find(match(selector)) ?? null };
    const document = { body: { appendChild: (node) => body.push(node) }, querySelectorAll: (selector) => (selector === '.factory-traveller' ? body.filter((node) => node.classes.has('factory-traveller')) : []) };

    return { root, document, add, animations, body, box: (left, top, width = 200, height = 80) => ({ left, top, width, height }) };
}

test('glides a moved card from its old box, lifts a card that changed state, and leaves still ones alone', () => {
    const dom = fakeDom();
    const a = dom.add({ 'data-flip': 'a' }, dom.box(300, 100));
    dom.add({ 'data-flip': 'b' }, dom.box(0, 100));
    const first = new Map([['a', dom.box(0, 100)], ['b', dom.box(0, 100)]]);

    play(dom.root, first, { moved: [{ id: 'a', from: 'queued', to: 'executing' }], confirmed: [], assigned: [] }, { document: dom.document, reduced: false });

    assert.equal(dom.animations.length, 1);
    assert.equal(dom.animations[0].node, a);
    assert.match(dom.animations[0].frames[0].transform, /^translate\(-300px, 0px\) rotate\(-1\.5deg\) scale\(1\.03\)$/);
    assert.equal(dom.animations[0].frames[1].transform, 'translate(0, 0)');
    assert.equal(dom.animations[0].options.easing, MOTION.spring);
});

test('moves nothing with reduced motion, and the board is the same', () => {
    const dom = fakeDom();
    dom.add({ 'data-flip': 'a' }, dom.box(300, 100));
    dom.add({ 'data-worker-mark': 'w1' }, dom.box(900, 40, 20, 20));
    dom.add({ 'data-card-mark': 'a' }, dom.box(480, 110, 20, 20));
    const first = new Map([['a', dom.box(0, 100)]]);

    play(dom.root, first, { moved: [{ id: 'a', from: 'queued', to: 'verified' }], confirmed: ['a'], assigned: [{ workerId: 'w1', cardId: 'a' }] }, { document: dom.document, reduced: true });

    assert.equal(dom.animations.length, 0);
    assert.equal(dom.body.length, 0);
});

test('flies a copy of the worker mark to the card it took and removes the copy when it lands', () => {
    const dom = fakeDom();
    dom.add({ 'data-flip': 'a' }, dom.box(0, 100));
    const mark = dom.add({ 'data-worker-mark': 'w1', 'aria-hidden': 'true' }, dom.box(900, 40, 20, 20));
    dom.add({ 'data-card-mark': 'a' }, dom.box(480, 110, 20, 20));

    play(dom.root, new Map([['a', dom.box(0, 100)]]), { moved: [], confirmed: [], assigned: [{ workerId: 'w1', cardId: 'a' }] }, { document: dom.document, reduced: false });

    assert.equal(dom.body.length, 1);
    const traveller = dom.body[0];
    assert.notEqual(traveller, mark, 'the roster keeps its own mark');
    assert.equal(traveller.attributes['aria-hidden'], 'true');
    assert.equal('data-worker-mark' in traveller.attributes, false);
    assert.match(dom.animations.at(-1).frames[1].transform, /rotate\(-10deg\) scale\(1\.2\)/);
    assert.equal(dom.animations.at(-1).frames[2].transform, 'translate(-420px, 70px) rotate(0deg) scale(1)');
    dom.animations.at(-1).onfinish();
    assert.equal(dom.body.length, 0);
});

test('stops the animations of the last reading when the next one arrives, so no copy is left', () => {
    const dom = fakeDom();
    const a = dom.add({ 'data-flip': 'a' }, dom.box(300, 100));
    dom.add({ 'data-worker-mark': 'w1' }, dom.box(900, 40, 20, 20));
    dom.add({ 'data-card-mark': 'a' }, dom.box(480, 110, 20, 20));
    const change = { moved: [{ id: 'a', from: 'queued', to: 'executing' }], confirmed: [], assigned: [{ workerId: 'w1', cardId: 'a' }] };

    play(dom.root, new Map([['a', dom.box(0, 100)]]), change, { document: dom.document, reduced: false });
    const firstGlide = dom.animations[0];
    a.box = dom.box(600, 100);
    play(dom.root, new Map([['a', dom.box(300, 100)]]), change, { document: dom.document, reduced: false });

    assert.equal(firstGlide.cancelled, true);
    assert.equal(a.running.length, 1);
    assert.equal(dom.body.length, 1, 'one copy in flight, not two');
    settle(dom.root, dom.document);
    assert.equal(dom.body.length, 0);
    assert.equal(a.running.length, 0);
});

test('does not animate a card into a lane that is hidden on a narrow screen', () => {
    const dom = fakeDom();
    dom.add({ 'data-flip': 'a' }, dom.box(0, 0, 0, 0));
    dom.add({ 'data-card-mark': 'a' }, dom.box(0, 0, 0, 0));
    dom.add({ 'data-worker-mark': 'w1' }, dom.box(10, 900, 20, 20));

    play(dom.root, new Map([['a', dom.box(0, 100)]]), { moved: [{ id: 'a' }], confirmed: ['a'], assigned: [{ workerId: 'w1', cardId: 'a' }] }, { document: dom.document, reduced: false });

    assert.equal(dom.animations.filter((animation) => animation.frames[0].transform).length, 0);
    assert.equal(dom.body.length, 0);
});

test('renders the same board with motion on and off after the same readings', () => {
    const w1 = worker('w1', 'b', 'Card b');
    const readings = [
        fullBoard([card('a', 'queued'), card('b', 'queued'), card('c', 'failed')], 1, [worker('w1')]),
        fullBoard([card('a', 'queued'), card('b', 'executing', { workerId: 'w1', worker: { id: 'host:1', live: true } }), card('c', 'failed')], 2, [w1]),
        fullBoard([card('a', 'executing', { workerId: 'w1', worker: { id: 'host:1', live: true } }), card('b', 'verified'), card('c', 'failed')], 3, [worker('w1', 'a', 'Card a')]),
    ];
    const replay = () => readings.slice(1).reduce((held, reading, index) => receive(held, changes(readings[index], reading)).value, readings[0]);

    const withMotion = replay();
    const without = replay();
    assert.deepEqual(withMotion, readings[2]);
    assert.deepEqual(without, readings[2]);
    assert.equal(markup(withMotion, false).replace('data-motion="full"', ''), markup(without, true).replace('data-motion="reduced"', ''));
});

test('keeps stable keys, tab semantics, a polite live region and decorative marks', () => {
    const html = markup(fullBoard([card('a', 'executing', { workerId: 'w1', worker: { id: 'host:1', live: true } }), card('b', 'queued')], 1, [worker('w1', 'a', 'Card a')]), false, 'Card a moved from queued to executing.');

    assert.match(html, /<p class="sr" role="status" aria-live="polite" aria-atomic="true">Card a moved from queued to executing\.<\/p>/);
    assert.match(html, /<article class="factory-card factory-executing" aria-labelledby="card-a" data-flip="a" id="card-a">/);
    assert.match(html, /role="tablist" aria-label="Lanes"/);
    assert.match(html, /role="tab" id="lane-tab-queued" data-focus-key="lane-tab-queued" aria-selected="true" aria-controls="lane-queued" tabindex="0"/);
    assert.match(html, /role="tab" id="lane-tab-executing" data-focus-key="lane-tab-executing" aria-selected="false" aria-controls="lane-executing" tabindex="-1"/);
    assert.match(html, /<section id="lane-executing" class="factory-lane" role="tabpanel" aria-labelledby="lane-tab-executing" data-active="false">/);
    assert.match(html, /<span class="factory-mark" style="--mark:var\(--wcol-[1-6]\)" aria-hidden="true" data-card-mark="a">C<\/span>/);
    assert.match(html, /data-worker-mark="w1" data-linked="true">C<\/span> Claim w1/);
    assert.match(html, /<dt>Worker<\/dt><dd><a href="#worker-w1">host:1<\/a><\/dd>/, 'the worker is named in text, not only by the mark');
    assert.match(html, /data-focus-key="card-a"/);
    assert.equal(/draggable|ondrag/i.test(html), false, 'nothing can be dragged to fake a status');
});
