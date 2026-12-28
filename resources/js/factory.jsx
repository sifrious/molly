import { useCallback, useEffect, useLayoutEffect, useRef } from 'react';
import { LIMITS } from './factory-live';

/** The session storage key that names the card page opened from the board. */
export const FROM_BOARD = 'molly-factory-card';

export const time = (ms) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });

export const day = (ms) => new Date(ms).toLocaleDateString([], { day: 'numeric', month: 'short' });

export const moment = (ms) => (ms ? `${time(ms)} ${day(ms)}` : 'Unknown');

/** The time a card has taken: until it ended, or until now while it runs. Unknown when nothing says when it started. */
export function elapsed(card) {
    if (! card.startedAt) {
        return 'Unknown';
    }
    const until = card.endedAt ?? (card.state === 'executing' ? Date.now() : null);
    if (until === null) {
        return 'Unknown';
    }
    const minutes = Math.max(0, Math.floor((until - card.startedAt) / 60000));

    return minutes < 1 ? 'Under 1 min' : minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

export function StateChip({ id, label }) {
    return <span className={`chip factory-${id}`}>{label}</span>;
}

/** A SHA-256 or a commit, shortened. The whole value is in the title. */
export function Digest({ value }) {
    return value ? <code title={value}>{value.slice(0, 12)}</code> : <span className="muted">Unknown</span>;
}

/** The CSRF token Laravel keeps in the XSRF-TOKEN cookie, as Inertia sends it. */
function xsrf() {
    const cookie = typeof document === 'undefined' ? '' : document.cookie.split('; ').find((part) => part.startsWith('XSRF-TOKEN='));

    return cookie ? decodeURIComponent(cookie.slice('XSRF-TOKEN='.length)) : '';
}

/** POST JSON to a route of Molly and read its answer. A refusal throws with the first message Molly gave. */
export async function postJson(url, data, fetcher = (...args) => window.fetch(...args)) {
    const response = await fetcher(url, {
        method: 'POST',
        credentials: 'same-origin',
        headers: { Accept: 'application/json', 'Content-Type': 'application/json', 'X-Requested-With': 'XMLHttpRequest', 'X-XSRF-TOKEN': xsrf() },
        body: JSON.stringify(data),
    });
    const body = await response.json().catch(() => null);
    if (! response.ok) {
        const errors = body?.errors ? Object.values(body.errors).flat() : [];
        throw new Error(errors[0] ?? body?.message ?? `Molly answered ${response.status}.`);
    }

    return body;
}

/** What the page says about its connection to Molly. Only the sentence is announced, not the times. */
const CONNECTION = {
    live: `Live. Molly's records are read every ${LIMITS.interval / 1000} seconds while this tab is open.`,
    stale: `No answer from Molly for ${LIMITS.staleAfter / 1000} seconds. What you see may be out of date.`,
    disconnected: 'Disconnected from Molly. What you see is what was read last. Molly keeps working without this page.',
    paused: 'Paused while this tab is hidden. It reads again when you come back.',
    offline: 'This browser is offline. What you see is what was read last.',
    reload: 'Molly was updated. Reload the page to read the board in the new version.',
    gone: 'This card is no longer on the board.',
};

export function LiveStatus({ connection, refresh }) {
    const quiet = connection.status === 'live';

    return (
        <div className={`factory-live factory-live-${connection.status}`}>
            <span className="factory-live-dot" aria-hidden="true" />
            <p role="status" className={quiet ? 'muted' : undefined}>{quiet ? CONNECTION.live : <strong>{CONNECTION[connection.status]}</strong>}</p>
            <p className="muted">
                Last answer at <time dateTime={new Date(connection.lastOk).toISOString()}>{time(connection.lastOk)}</time>
                {connection.status === 'disconnected' && connection.nextAt && <>. Next attempt at <time dateTime={new Date(connection.nextAt).toISOString()}>{time(connection.nextAt)}</time></>}
                .
            </p>
            {connection.status === 'reload'
                ? <button type="button" className="button ghost" onClick={() => window.location.reload()}>Reload the page</button>
                : <button type="button" className="link-button" onClick={refresh}>Read now</button>}
        </div>
    );
}

/**
 * Keep the place of the reader when what they look at changes: the element with keyboard focus,
 * found again by its data-focus-key when its card moved, and the scroll position of the element
 * they look at. Returns `before`, which the live hook calls just before it shows a new value.
 */
export function useSteady(root, value) {
    const focus = useRef(null);
    const anchor = useRef(null);

    useEffect(() => {
        const node = root.current;
        if (! node) {
            return undefined;
        }
        const enter = (event) => {
            focus.current = event.target.closest('[data-focus-key]')?.dataset.focusKey ?? null;
        };
        const leave = (event) => {
            const left = event.target;
            if (event.relatedTarget === null) {
                // A click on nothing keeps no focus to give back. A card that was removed does.
                window.setTimeout(() => {
                    if (left.isConnected && document.activeElement === document.body) {
                        focus.current = null;
                    }
                }, 0);
            }
        };
        node.addEventListener('focusin', enter);
        node.addEventListener('focusout', leave);

        return () => {
            node.removeEventListener('focusin', enter);
            node.removeEventListener('focusout', leave);
        };
    }, [root]);

    const before = useCallback(() => {
        const node = root.current;
        if (! node) {
            return;
        }
        const keyed = [...node.querySelectorAll('[data-focus-key]')];
        const inView = (element) => {
            const box = element.getBoundingClientRect();

            return box.bottom > 0 && box.top < window.innerHeight;
        };
        const looked = keyed.find((element) => element.dataset.focusKey === focus.current && inView(element)) ?? keyed.find(inView);
        anchor.current = looked ? { key: looked.dataset.focusKey, top: looked.getBoundingClientRect().top } : null;
    }, [root]);

    useLayoutEffect(() => {
        const node = root.current;
        if (! node) {
            return;
        }
        const find = (key) => [...node.querySelectorAll('[data-focus-key]')].find((element) => element.dataset.focusKey === key);
        const lost = document.activeElement === null || document.activeElement === document.body || ! document.activeElement.isConnected;
        if (focus.current && lost) {
            find(focus.current)?.focus({ preventScroll: true });
        }
        if (anchor.current) {
            const element = find(anchor.current.key);
            const shift = element ? element.getBoundingClientRect().top - anchor.current.top : 0;
            if (shift !== 0) {
                window.scrollBy(0, shift);
            }
            anchor.current = null;
        }
    }, [root, value]);

    return before;
}
