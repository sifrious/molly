import { useEffect, useRef, useState } from 'react';

/**
 * Live updates of an open Factory page (MME-10115), by polling the local server.
 *
 * The page holds one snapshot and its revision. Every `interval` it sends the cursor of that
 * revision, and for the board the revisions of the cards it holds. The server answers
 * `unchanged`, `changes` (every card it holds is sent as its ID and revision only), `snapshot`,
 * or `reset` with the reason to read a new snapshot. A page never has two requests out at once.
 * Nothing here sends work to Molly: the only request is a GET of the live URL.
 */
export const LIMITS = {
    /** Between two reads while the tab is visible and the server answers. */
    interval: 5000,
    /** A request that takes longer is cancelled and counts as a failure. */
    timeout: 10000,
    /** The longest wait between two attempts after failures. */
    maxBackoff: 60000,
    /** With no answer for this long, the page says its board may be out of date. */
    staleAfter: 20000,
};

/** The wait before the next read: the interval, doubled for each failure in a row, up to maxBackoff. */
export function backoff(failures, limits = LIMITS) {
    return failures === 0 ? limits.interval : Math.min(limits.interval * 2 ** failures, limits.maxBackoff);
}

/** The cards of a board, in the order of its states. */
export const cardsOf = (board) => board.states.flatMap((state) => state.cards);

/**
 * The board after a changes answer. A card sent as `held` is the card the page holds with that ID
 * and revision. Null when the page holds no such card: the page missed a change and has to read a
 * new snapshot.
 */
export function merge(board, incoming) {
    const held = new Map(cardsOf(board).map((card) => [card.id, card]));
    const states = [];
    for (const state of incoming.states) {
        const cards = [];
        for (const card of state.cards) {
            if (card.held !== true) {
                cards.push(card);
                continue;
            }
            const mine = held.get(card.id);
            if (mine === undefined || mine.rev !== card.rev) {
                return null;
            }
            cards.push(mine);
        }
        states.push({ ...state, cards });
    }

    return { ...incoming, states };
}

/**
 * What one answer does to the page. `current` is the board or card the page holds. Returns the
 * value to show and what happens next:
 *
 * - `applied`: a new snapshot, or changes that follow the cursor the page sent.
 * - `unchanged`: nothing new. A duplicate of the answer already applied is the same.
 * - `snapshot`: the answer cannot be used. Read a new snapshot now.
 * - `reload`: the server serves other page files, or another schema. Only a reload of the page can show it.
 */
export function receive(current, answer, { key = 'board', scope } = {}) {
    const revision = current.revision;
    const keep = (outcome, reason = null) => ({ value: current, outcome, reason });

    if (answer === null || typeof answer !== 'object' || typeof answer.status !== 'string') {
        return keep('snapshot', 'answer_invalid');
    }
    if (answer.status === 'reset') {
        return keep(['build_changed', 'schema_changed'].includes(answer.reason) ? 'reload' : 'snapshot', answer.reason ?? 'reset');
    }
    if (! answer.revision) {
        return keep('snapshot', 'answer_invalid');
    }
    if ((answer.build ?? null) !== (current.build ?? null)) {
        return keep('reload', 'build_changed');
    }
    if (answer.revision.schema !== revision.schema) {
        return keep('reload', 'schema_changed');
    }
    // The page files the value was built for stay with it, as the answers carry them beside it.
    const value = answer[key] ? { ...answer[key], build: current.build } : null;
    if (value && scope !== undefined && value.scope !== scope) {
        // An answer for another workspace, such as one sent before the page switched.
        return keep('snapshot', 'scope_changed');
    }
    if (answer.status === 'snapshot' && value) {
        return { value, outcome: 'applied', reason: null };
    }
    if (answer.revision.cursor === revision.cursor) {
        return keep('unchanged');
    }
    if (answer.revision.instance !== revision.instance) {
        return keep('snapshot', 'instance_changed');
    }
    if (answer.revision.observedAt < revision.observedAt) {
        return keep('snapshot', 'stale');
    }
    if (answer.status === 'unchanged') {
        // The server says nothing changed since a cursor the page no longer holds.
        return keep('snapshot', 'gap');
    }
    if (answer.status === 'changes' && answer.base === revision.cursor && value) {
        const merged = merge(current, value);

        return merged === null ? keep('snapshot', 'gap') : { value: merged, outcome: 'applied', reason: null };
    }

    return keep('snapshot', 'gap');
}

/**
 * Poll one live URL. `url(current, snapshot)` names the request: without a cursor when a snapshot
 * is needed. `fetch`, `timers` and `now` are passed in, so a test can drive the clock and the
 * network. `onChange` gets `{ value, connection }` after every change.
 *
 * connection.status is `live`, `stale` (no answer for staleAfter), `disconnected` (the last read
 * failed), `gone` (the server no longer has it), `paused` (the tab is hidden), `offline` (the
 * browser says so) or `reload`. connection.via says whether the value shown last came as
 * `changes` or as a `snapshot`.
 */
export function createLive({ value, url, fetch, timers, now, onChange, key = 'board', scope, limits = LIMITS }) {
    let current = value;
    let connection = { status: 'live', failures: 0, lastOk: now(), reason: null, nextAt: null, via: null };
    let issued = 0;
    let inflight = null;
    let timer = null;
    let staleTimer = null;
    let wantSnapshot = false;
    let stopped = false;
    let visible = true;
    let online = true;

    const emit = () => onChange({ value: current, connection: { ...connection } });
    const set = (changes) => {
        connection = { ...connection, ...changes };
    };

    function cancel() {
        if (inflight !== null) {
            inflight.abort();
            inflight = null;
        }
    }

    function schedule(ms) {
        timers.clear(timer);
        timer = null;
        if (stopped || ! visible || ! online || connection.status === 'reload') {
            set({ nextAt: null });

            return;
        }
        set({ nextAt: now() + ms });
        timer = timers.set(read, ms);
    }

    function watchStale() {
        timers.clear(staleTimer);
        staleTimer = timers.set(() => {
            if (! stopped && connection.status === 'live') {
                set({ status: 'stale' });
                emit();
            }
        }, limits.staleAfter);
    }

    async function read() {
        timer = null;
        if (stopped || inflight !== null) {
            return;
        }
        const id = ++issued;
        const snapshot = wantSnapshot;
        const controller = new AbortController();
        inflight = controller;
        let timedOut = false;
        const timeout = timers.set(() => {
            timedOut = true;
            controller.abort();
        }, limits.timeout);

        let answer = null;
        let failure = null;
        try {
            const response = await fetch(url(current, snapshot), { signal: controller.signal, headers: { Accept: 'application/json' }, credentials: 'same-origin' });
            if (response.ok) {
                answer = await response.json();
            } else {
                failure = `http_${response.status}`;
            }
        } catch {
            failure = timedOut ? 'timeout' : 'network';
        }
        timers.clear(timeout);
        if (inflight === controller) {
            inflight = null;
        }
        // A request that was cancelled, or that a later one replaced, changes nothing.
        if (stopped || id !== issued || (controller.signal.aborted && ! timedOut)) {
            return;
        }

        if (failure !== null) {
            wantSnapshot = true;
            set({ status: failure === 'http_404' ? 'gone' : 'disconnected', failures: connection.failures + 1, reason: failure });
            schedule(backoff(connection.failures, limits));
            emit();

            return;
        }

        const result = receive(current, answer, { key, scope });
        current = result.value;
        if (result.outcome === 'reload') {
            set({ status: 'reload', reason: result.reason, failures: 0 });
            timers.clear(staleTimer);
            schedule(0);
            emit();

            return;
        }
        wantSnapshot = result.outcome === 'snapshot';
        // How the value shown last arrived: the page animates changes, and shows a snapshot as it is.
        const via = result.outcome === 'applied' ? (answer.status === 'changes' ? 'changes' : 'snapshot') : connection.via;
        set({ status: 'live', failures: 0, lastOk: now(), reason: result.reason, via });
        watchStale();
        schedule(wantSnapshot ? 0 : limits.interval);
        emit();
    }

    return {
        start() {
            watchStale();
            schedule(limits.interval);
        },
        stop() {
            stopped = true;
            cancel();
            timers.clear(timer);
            timers.clear(staleTimer);
        },
        /** The tab was hidden or shown. A shown tab reads a new snapshot at once. */
        visible(shown) {
            visible = shown;
            if (! shown) {
                cancel();
                timers.clear(timer);
                set({ status: connection.status === 'reload' ? 'reload' : 'paused', nextAt: null });
            } else if (connection.status !== 'reload') {
                wantSnapshot = true;
                set({ failures: 0 });
                schedule(0);
            }
            emit();
        },
        /** The browser went offline or came back. Back online reads a new snapshot at once. */
        online(up) {
            online = up;
            if (! up) {
                cancel();
                timers.clear(timer);
                set({ status: 'offline', nextAt: null });
            } else if (connection.status !== 'reload') {
                wantSnapshot = true;
                set({ failures: 0 });
                schedule(0);
            }
            emit();
        },
        /** Read now, for the Refresh button. A read that is out already is not repeated. */
        refresh() {
            schedule(0);
        },
        state: () => ({ value: current, connection: { ...connection } }),
    };
}

/** The live URL with the cursor of what the page holds. Without one when a snapshot is needed. */
export function boardUrl(base, board, snapshot) {
    const url = new URL(base, window.location.href);
    if (board.scope !== null) {
        url.searchParams.set('workspace', board.scope);
    }
    if (board.show) {
        url.searchParams.set('show', board.show);
    }
    url.searchParams.set('build', board.build ?? '');
    if (! snapshot) {
        url.searchParams.set('cursor', board.revision.cursor);
        url.searchParams.set('held', cardsOf(board).map((card) => card.rev).join(','));
    }

    return url.toString();
}

export function cardUrl(base, card, snapshot) {
    const url = new URL(base, window.location.href);
    url.searchParams.set('build', card.build ?? '');
    if (! snapshot) {
        url.searchParams.set('cursor', card.revision.cursor);
    }

    return url.toString();
}

/**
 * Keep a board or a card up to date while its page is open. `before(next)` runs before the new
 * value is shown, so the page can measure where things were. Returns the value, the connection
 * and `refresh`.
 */
export function useLive(initial, { url, key, scope, before = () => {} }) {
    const [state, setState] = useState(() => ({ value: initial, connection: { status: 'live', failures: 0, lastOk: Date.now(), reason: null, nextAt: null, via: null } }));
    const live = useRef(null);
    const shown = useRef(initial);
    const identity = `${initial.revision.instance}|${scope ?? ''}|${initial.liveUrl}`;

    useEffect(() => {
        shown.current = initial;
        setState((held) => ({ ...held, value: initial }));
        const poller = createLive({
            value: initial,
            url: (current, snapshot) => url(initial.liveUrl, current, snapshot),
            fetch: (...args) => window.fetch(...args),
            timers: { set: (callback, ms) => window.setTimeout(callback, ms), clear: (id) => window.clearTimeout(id) },
            now: () => Date.now(),
            key,
            scope,
            onChange: (next) => {
                if (next.value !== shown.current) {
                    before(next.value);
                    shown.current = next.value;
                }
                setState(next);
            },
        });
        live.current = poller;
        const seen = () => poller.visible(document.visibilityState !== 'hidden');
        const up = () => poller.online(true);
        const down = () => poller.online(false);
        document.addEventListener('visibilitychange', seen);
        window.addEventListener('online', up);
        window.addEventListener('offline', down);
        poller.start();
        if (document.visibilityState === 'hidden') {
            poller.visible(false);
        }

        return () => {
            poller.stop();
            document.removeEventListener('visibilitychange', seen);
            window.removeEventListener('online', up);
            window.removeEventListener('offline', down);
        };
        // A new page visit gives a new snapshot. Polls between visits keep the same poller.
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [identity, initial.revision.cursor]);

    return { ...state, refresh: () => live.current?.refresh() };
}
