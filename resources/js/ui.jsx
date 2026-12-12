import { Head, Link, usePage } from '@inertiajs/react';

export const STATES = [
    { id: 'ready', label: 'Ready' },
    { id: 'waiting', label: 'Waiting' },
    { id: 'blocked', label: 'Blocked' },
    { id: 'in_progress', label: 'In progress' },
    { id: 'done', label: 'Done' },
];

export const UPCOMING_STATES = [
    { id: 'in_progress', label: 'In progress' },
    { id: 'ready', label: 'Ready' },
    { id: 'unchecked', label: 'Blockers not read' },
    { id: 'blocked', label: 'Blocked' },
];

export const stateLabel = (id) => [...STATES, ...UPCOMING_STATES].find((state) => state.id === id)?.label ?? id;

const INERTIA_PATHS = ['/tickets', '/status'];

export function Page({ title, wide = false, children }) {
    const { nav } = usePage().props;
    const here = typeof window === 'undefined' ? '' : window.location.pathname;

    return (
        <>
            <Head title={title} />
            <a className="skip" href="#content">Skip to content</a>
            <header className="masthead">
                <div className="masthead-inner">
                    <a className="wordmark" href={nav[0].href}>MOLLY<em>.local</em></a>
                    <nav aria-label="Molly">
                        {nav.map((item) => {
                            const path = new URL(item.href, 'http://localhost').pathname;
                            const current = here === path;
                            const props = { href: item.href, 'aria-current': current ? 'page' : undefined };
                            const inertia = INERTIA_PATHS.some((prefix) => path.includes(prefix));

                            return inertia
                                ? <Link key={item.href} {...props}>{item.label}</Link>
                                : <a key={item.href} {...props}>{item.label}</a>;
                        })}
                    </nav>
                </div>
            </header>
            <main id="content" className={`page${wide ? ' wide' : ''}`}>{children}</main>
        </>
    );
}

export function Heading({ kicker, children, lede }) {
    return (
        <div className="head">
            {kicker && <p className="kicker">{kicker}</p>}
            <h1 className="display">{children}</h1>
            {lede && <p className="lede">{lede}</p>}
        </div>
    );
}

export function Grad({ children }) {
    return <span className="mw-grad-word">{children}</span>;
}

export function Plate({ title, right, rainbow = false, children, className = '' }) {
    return (
        <section className={`plate ${className}`}>
            {title && (
                <div className={`plate-head${rainbow ? ' rainbow' : ''}`}>
                    <h2 className="label">{title}</h2>
                    {right}
                </div>
            )}
            <div className="plate-body">{children}</div>
        </section>
    );
}

export function StateChip({ state }) {
    return <span className={`chip state-${state}`}>{stateLabel(state)}</span>;
}

export function ticketName(ticket) {
    return ticket.slice ? `${ticket.slice}` : ticket.key;
}

export function useTicketHref() {
    const { ticketsUrl } = usePage().props;

    return (key) => `${ticketsUrl.replace(/\/$/, '')}/${key}`;
}

export function TicketLink({ ticket, children }) {
    const href = useTicketHref();

    return <Link href={href(ticket.key)}>{children ?? ticket.key}</Link>;
}

export function fetchedOn(graph) {
    return graph.fetchedAt ? graph.fetchedAt.slice(0, 10) : 'unknown date';
}

export function indexTickets(graph) {
    return Object.fromEntries(graph.tickets.map((ticket) => [ticket.key, ticket]));
}

export function waitingOn(ticket, byKey) {
    const name = (key) => (byKey[key] ? ticketName(byKey[key]) : key);
    const parts = ticket.openBlockers.map(name);
    if (ticket.offMapBlockers.length) {
        parts.push(`${ticket.offMapBlockers.length} off the map`);
    }
    if (parts.length) {
        return parts.join(', ');
    }

    return ticket.openAfter.map((key) => `${name(key)} (order)`).join(', ');
}

export function unblocks(ticket, byKey) {
    return [...ticket.blocks, ...ticket.before].filter((key) => byKey[key]?.state !== 'done');
}

export function explain(ticket, byKey) {
    const list = (keys) => keys.map((key) => (byKey[key] ? `${key} (${byKey[key].status})` : key)).join(', ');

    switch (ticket.state) {
        case 'done':
            return 'Done in Linear.';
        case 'in_progress':
            return `${ticket.status} in Linear.`;
        case 'blocked':
            return [
                ticket.openBlockers.length ? `Linear says it is blocked by ${list(ticket.openBlockers)}.` : '',
                ticket.offMapBlockers.length ? `Also blocked by ${ticket.offMapBlockers.join(', ')}, which are not on this map.` : '',
            ].filter(Boolean).join(' ');
        case 'waiting':
            return `Nothing in Linear blocks it, but the curated order puts it after ${list(ticket.openAfter)}.`;
        default:
            return 'Nothing open blocks it and the curated order is satisfied. It can start.';
    }
}
