/*
 * A clock and a network a test drives by hand, for resources/js/factory-live.js.
 */

/** Timers that run only when the test moves the clock. */
export function clock() {
    let now = 1_000_000;
    let next = 1;
    const waiting = new Map();

    return {
        now: () => now,
        timers: {
            set(callback, ms) {
                const id = next++;
                waiting.set(id, { at: now + ms, callback });

                return id;
            },
            clear(id) {
                waiting.delete(id);
            },
        },
        /** Move the clock forward, running each timer that falls due, in order. */
        async advance(ms) {
            const until = now + ms;
            for (;;) {
                const due = [...waiting.entries()].filter(([, timer]) => timer.at <= until).sort((a, b) => a[1].at - b[1].at || a[0] - b[0])[0];
                if (! due) {
                    break;
                }
                waiting.delete(due[0]);
                now = due[1].at;
                due[1].callback();
                await settle();
            }
            now = until;
            await settle();
        },
        pending: () => waiting.size,
    };
}

/** Let every promise that can resolve now resolve. */
export async function settle() {
    for (let i = 0; i < 10; i++) {
        await new Promise((resolve) => setImmediate(resolve));
    }
}

/**
 * A fetch whose answers the test gives one at a time. Each request waits until the test answers,
 * fails or delays it. An aborted request rejects the way the browser does.
 */
export function network() {
    const requests = [];
    const fetch = (url, init = {}) => new Promise((resolve, reject) => {
        const request = { url: new URL(url), init, settled: false };
        request.answer = (body, status = 200) => {
            if (! request.settled) {
                request.settled = true;
                resolve({ ok: status >= 200 && status < 300, status, json: async () => structuredClone(body) });
            }
        };
        request.fail = () => {
            if (! request.settled) {
                request.settled = true;
                reject(new TypeError('Failed to fetch'));
            }
        };
        init.signal?.addEventListener('abort', () => {
            if (! request.settled) {
                request.settled = true;
                reject(new DOMException('The operation was aborted.', 'AbortError'));
            }
        });
        requests.push(request);
    });

    return { fetch, requests, last: () => requests[requests.length - 1] };
}

/** A card as the board sends it. */
export function card(id, state, extra = {}) {
    return { id, rev: `${id}-${state}`.padEnd(16, '0').slice(0, 16), title: `Card ${id}`, state, stateLabel: state, workerId: null, worker: null, ...extra };
}

const STATES = ['queued', 'executing', 'needs_you', 'verified', 'failed', 'technically_blocked', 'interrupted', 'delivered', 'stale_evidence', 'unknown'];

/** A board with these cards, at revision `n` of the server. */
export function board(cards, n = 1, { scope = null, instance = 'inst1', build = 'build1', workers = [] } = {}) {
    return {
        scope,
        show: null,
        liveUrl: 'http://localhost/molly/factory/live',
        states: STATES.map((id) => ({ id, label: id, lane: STATES.indexOf(id) < 4, count: cards.filter((one) => one.state === id).length, cards: cards.filter((one) => one.state === id) })),
        workers,
        build,
        revision: { schema: 2, instance, sequence: n, digest: `digest${n}`, observedAt: 1000 * n, cursor: `2.${instance}.${n}.digest${n}` },
    };
}

/** The changes answer the server gives a page that holds `held`. */
export function changes(held, next) {
    const revs = new Set(held.states.flatMap((state) => state.cards.map((one) => one.rev)));

    return {
        status: 'changes',
        base: held.revision.cursor,
        revision: next.revision,
        build: next.build,
        board: { ...next, states: next.states.map((state) => ({ ...state, cards: state.cards.map((one) => (revs.has(one.rev) ? { id: one.id, rev: one.rev, held: true } : one)) })) },
    };
}

export const snapshot = (next) => ({ status: 'snapshot', revision: next.revision, build: next.build, board: next });

export const unchanged = (held) => ({ status: 'unchanged', revision: held.revision, build: held.build });
