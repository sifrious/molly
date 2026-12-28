import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { cardsOf } from './factory-live';

/**
 * Motion of the Factory board (MME-10116). Everything here runs after the board shows a new
 * reading, and only moves pixels: it reads the DOM and animates CSS transforms with the Web
 * Animations API, which leaves no style behind. It never changes the board, a card, a worker or a
 * record, and nothing here can be dragged. With reduced motion the board shows the same thing
 * without travel, tilt, spring or highlight.
 */
export const MOTION = {
    /** A card that changed place glides from where it was. */
    reflow: 420,
    /** A worker's mark travels from the roster to the card it took. */
    travel: 650,
    /** A card that became verified or delivered glows once. */
    confirm: 1400,
    /** Overshoot at the end of a glide, like a soft spring. */
    spring: 'cubic-bezier(0.34, 1.4, 0.64, 1)',
    /** Announcements of one reading. The rest are counted. */
    announced: 5,
};

/** The states whose arrival is confirmed with a glow. */
const CONFIRMED = ['verified', 'delivered'];

const stateLabel = (board, id) => board.states.find((state) => state.id === id)?.label ?? id;

/**
 * What changed between two readings of the board, as Molly's records say. A card that is new or
 * gone is not a move. A worker counts as assigned when the later reading names a card it holds
 * that the earlier reading did not, also when the worker itself is new to the roster, as a claim is.
 */
export function transitions(before, after) {
    const was = new Map(cardsOf(before).map((card) => [card.id, card]));
    const moved = [];
    for (const card of cardsOf(after)) {
        const old = was.get(card.id);
        if (old && old.state !== card.state) {
            moved.push({ id: card.id, title: card.title, from: old.state, to: card.state, fromLabel: stateLabel(before, old.state), toLabel: stateLabel(after, card.state) });
        }
    }
    const held = new Map((before.workers ?? []).map((worker) => [worker.id, worker.assignment?.cardId ?? null]));
    const assigned = [];
    for (const worker of after.workers ?? []) {
        const cardId = worker.assignment?.cardId ?? null;
        if (cardId !== null && held.get(worker.id) !== cardId) {
            assigned.push({ workerId: worker.id, worker: worker.label, cardId, title: worker.assignment.title });
        }
    }

    return { moved, confirmed: moved.filter((move) => CONFIRMED.includes(move.to)).map((move) => move.id), assigned };
}

/** The sentence a screen reader hears about one reading, or an empty string. */
export function announcement({ moved, assigned }) {
    const lines = [
        ...moved.map((move) => `${move.title} moved from ${move.fromLabel} to ${move.toLabel}.`),
        ...assigned.map((one) => `${one.worker} took ${one.title}.`),
    ];
    const told = lines.slice(0, MOTION.announced);
    const more = lines.length - told.length;

    return [...told, ...(more > 0 ? [`${more} more ${more === 1 ? 'change' : 'changes'} on the board.`] : [])].join(' ');
}

/** The colour of a worker's mark: one of Molly's six worker colours, the same for the same worker. */
export function accent(workerId) {
    let sum = 0;
    for (const character of String(workerId)) {
        sum = (sum * 31 + character.charCodeAt(0)) % 9973;
    }

    return `var(--wcol-${(sum % 6) + 1})`;
}

/** Where each card and worker mark is on the screen, by its data-flip key. */
export function measure(root) {
    const boxes = new Map();
    for (const element of root.querySelectorAll('[data-flip]')) {
        boxes.set(element.dataset.flip, element.getBoundingClientRect());
    }

    return boxes;
}

const visibleBox = (box) => box.width > 0 && box.height > 0;

/** Stop every animation this module started under root, and remove every travelling mark. */
export function settle(root, document) {
    for (const element of root?.querySelectorAll('[data-flip]') ?? []) {
        for (const animation of element.getAnimations?.() ?? []) {
            animation.cancel();
        }
    }
    for (const traveller of document.querySelectorAll('.factory-traveller')) {
        traveller.remove();
    }
}

/**
 * Animate the change from the boxes in `first` to the board as it is now. A card glides from its
 * old box, with a lift and tilt when its state changed. A worker's mark travels from the roster to
 * the card it took. A card that arrived in verified or delivered glows once. Animations that were
 * still running stop first, so a new reading never leaves a mark behind.
 */
export function play(root, first, change, { document, reduced }) {
    settle(root, document);
    if (reduced) {
        return;
    }
    const lifted = new Set(change.moved.map((move) => move.id));
    for (const element of root.querySelectorAll('[data-flip]')) {
        const key = element.dataset.flip;
        const was = first.get(key);
        const now = element.getBoundingClientRect();
        if (! was || ! visibleBox(was) || ! visibleBox(now)) {
            continue;
        }
        const dx = was.left - now.left;
        const dy = was.top - now.top;
        if (Math.abs(dx) < 1 && Math.abs(dy) < 1) {
            continue;
        }
        const lift = lifted.has(key) ? ' rotate(-1.5deg) scale(1.03)' : '';
        element.animate(
            [
                { transform: `translate(${dx}px, ${dy}px)${lift}`, zIndex: lift ? 2 : 1 },
                { transform: 'translate(0, 0)', zIndex: lift ? 2 : 1 },
            ],
            { duration: MOTION.reflow, easing: MOTION.spring },
        );
    }
    for (const id of change.confirmed) {
        root.querySelector(`[data-flip="${id}"]`)?.animate(
            [{ boxShadow: '0 0 0 0 rgba(47, 168, 160, 0.9)' }, { boxShadow: '0 0 0 8px rgba(47, 168, 160, 0)' }],
            { duration: MOTION.confirm, easing: 'ease-out' },
        );
    }
    for (const one of change.assigned) {
        travel(root, one, document);
    }
}

/** A copy of the worker's mark flies from the roster to the card. The roster keeps its own mark. */
function travel(root, { workerId, cardId }, document) {
    const from = root.querySelector(`[data-worker-mark="${workerId}"]`);
    const to = root.querySelector(`[data-card-mark="${cardId}"]`);
    if (! from || ! to) {
        return;
    }
    const start = from.getBoundingClientRect();
    const end = to.getBoundingClientRect();
    if (! visibleBox(start) || ! visibleBox(end)) {
        return;
    }
    const traveller = from.cloneNode(true);
    traveller.removeAttribute('data-worker-mark');
    traveller.removeAttribute('data-flip');
    traveller.setAttribute('aria-hidden', 'true');
    traveller.classList.add('factory-traveller');
    traveller.style.left = `${start.left}px`;
    traveller.style.top = `${start.top}px`;
    document.body.appendChild(traveller);
    const dx = end.left - start.left;
    const dy = end.top - start.top;
    const flight = traveller.animate(
        [
            { transform: 'translate(0, 0) rotate(0deg) scale(1)' },
            { transform: `translate(${dx / 2}px, ${dy / 2 - 28}px) rotate(-10deg) scale(1.2)`, offset: 0.5 },
            { transform: `translate(${dx}px, ${dy}px) rotate(0deg) scale(1)` },
        ],
        { duration: MOTION.travel, easing: 'ease-in-out' },
    );
    const land = () => traveller.remove();
    flight.onfinish = land;
    flight.oncancel = land;
}

const STORED = 'molly-factory-motion';

/**
 * Whether the board moves. The browser setting prefers-reduced-motion decides, until the person
 * picks with the toggle, which is kept in this browser.
 */
export function useMotionSetting() {
    const query = typeof window === 'undefined' ? null : window.matchMedia?.('(prefers-reduced-motion: reduce)');
    const [system, setSystem] = useState(() => query?.matches ?? false);
    const [chosen, setChosen] = useState(() => (typeof window === 'undefined' ? null : window.localStorage.getItem(STORED)));

    useEffect(() => {
        if (! query) {
            return undefined;
        }
        const listen = (event) => setSystem(event.matches);
        query.addEventListener?.('change', listen);

        return () => query.removeEventListener?.('change', listen);
    }, [query]);

    const reduced = chosen === null ? system : chosen === 'reduced';

    // The pulse of the status bar is part of the page too. It stops while the board is reduced.
    useEffect(() => {
        document.documentElement.dataset.motion = reduced ? 'reduced' : 'full';

        return () => {
            delete document.documentElement.dataset.motion;
        };
    }, [reduced]);

    const toggle = useCallback(() => {
        const next = reduced ? 'full' : 'reduced';
        window.localStorage.setItem(STORED, next);
        setChosen(next);
    }, [reduced]);

    return { reduced, toggle };
}

/**
 * Animate the board between two readings that came as changes. Returns `before`, which the live
 * hook calls just before it shows a new board, and the announcement of the latest change. A new
 * snapshot, as after a hidden tab or a reconnect, is shown without motion: the board does not play
 * back what happened while nobody watched.
 */
export function useBoardMotion(root, board, connection, reduced) {
    const first = useRef(null);
    const previous = useRef(board);
    const [said, setSaid] = useState('');

    const before = useCallback(() => {
        first.current = root.current ? measure(root.current) : null;
    }, [root]);

    useLayoutEffect(() => {
        const was = previous.current;
        previous.current = board;
        if (was === board || ! root.current) {
            return;
        }
        const change = transitions(was, board);
        setSaid(announcement(change));
        const watched = connection.via === 'changes' && document.visibilityState !== 'hidden';
        if (first.current && watched) {
            play(root.current, first.current, change, { document, reduced });
        } else {
            settle(root.current, document);
        }
        first.current = null;
    }, [board, connection.via, reduced, root]);

    useEffect(() => () => settle(root.current, document), [root]);

    return { before, said };
}
