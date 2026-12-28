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
