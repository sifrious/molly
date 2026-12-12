import { Link } from '@inertiajs/react';
import { useMemo, useState } from 'react';
import {
    Grad, Heading, Page, Plate, STATES, StateChip, explain, fetchedOn, indexTickets, ticketName, unblocks, useTicketHref, waitingOn,
} from '../../ui';

const GROUP_ORDER = ['ready', 'waiting', 'blocked', 'in_progress', 'done'];

export default function Index({ graph, selected: initiallySelected }) {
    const byKey = useMemo(() => indexTickets(graph), [graph]);
    const critical = useMemo(() => new Set(graph.critical), [graph]);
    const href = useTicketHref();
    const [shown, setShown] = useState(() => new Set(GROUP_ORDER.filter((state) => state !== 'done')));
    const [milestone, setMilestone] = useState('');
    const [query, setQuery] = useState('');
    const [hideHandsOff, setHideHandsOff] = useState(false);
    const [expanded, setExpanded] = useState(false);
    const [selected, setSelected] = useState(initiallySelected);

    const toggleState = (state) => setShown((current) => {
        const next = new Set(current);
        next.has(state) ? next.delete(state) : next.add(state);

        return next;
    });

    const select = (key) => {
        setSelected(key);
        const url = new URL(window.location.href);
        url.searchParams.set('ticket', key);
        window.history.replaceState(window.history.state, '', url);
    };

    const needle = query.trim().toLowerCase();
    const visible = graph.tickets.filter((ticket) => (
        (milestone === '' || (milestone === 'none' ? ticket.milestone === null : ticket.milestone === milestone))
        && (! hideHandsOff || ! ticket.handsOff)
        && (needle === '' || `${ticket.key} ${ticket.slice} ${ticket.title}`.toLowerCase().includes(needle))
    ));

    const current = selected ? byKey[selected] : null;

    return (
        <Page title="Tickets">
            <Heading
                kicker={`Linear snapshot · fetched ${fetchedOn(graph)} · ${graph.tickets.length} tickets`}
                lede="Ready means nothing open blocks the ticket in Linear and the curated order is satisfied. Waiting means only the curated order holds it. Blocked means Linear records an open blocker."
            >
                What can move <Grad>next.</Grad>
            </Heading>

            <div className="stats" role="group" aria-label="Show tickets by state">
                {STATES.map((state) => (
                    <button
                        key={state.id}
                        type="button"
                        className={`stat state-${state.id}`}
                        aria-pressed={shown.has(state.id)}
                        onClick={() => toggleState(state.id)}
                    >
                        <span className="stat-n">{graph.counts[state.id]}</span>
                        <span className="stat-l">{state.label}</span>
                    </button>
                ))}
            </div>

            {graph.critical.length > 0 && (
                <section className="critical" aria-label="Critical path">
                    <span className="stamp">Critical path · {graph.critical.length}</span>
                    <ol>
                        {graph.critical.map((key) => (
                            <li key={key}>
                                <Link href={href(key)}>
                                    {ticketName(byKey[key])}
                                    <small>{key} · {byKey[key].status}</small>
                                </Link>
                            </li>
                        ))}
                    </ol>
                    <span className="muted">The longest chain of open tickets through blocks and curated order.</span>
                </section>
            )}

            <div className="tracker">
                <aside className="rail" aria-label="Filters">
                    <div className="stack">
                        <span className="label">View</span>
                        <div className="toggle" role="group" aria-label="Row detail">
                            <button type="button" aria-pressed={! expanded} onClick={() => setExpanded(false)}>Dense</button>
                            <button type="button" aria-pressed={expanded} onClick={() => setExpanded(true)}>Detail</button>
                        </div>
                    </div>
                    <label className="stack" style={{ gap: 6 }}>
                        <span className="label">Search</span>
                        <input className="field" type="search" value={query} onChange={(event) => setQuery(event.target.value)} placeholder="key, slice or title" />
                    </label>
                    <label className="stack" style={{ gap: 6 }}>
                        <span className="label">Milestone</span>
                        <select className="field" value={milestone} onChange={(event) => setMilestone(event.target.value)}>
                            <option value="">All milestones</option>
                            {graph.milestones.map((item) => <option key={item.id} value={item.id}>{item.id} · {item.name}</option>)}
                            <option value="none">Not on a milestone</option>
                        </select>
                    </label>
                    <fieldset>
                        <legend className="label">States</legend>
                        {STATES.map((state) => (
                            <label key={state.id}>
                                <input type="checkbox" checked={shown.has(state.id)} onChange={() => toggleState(state.id)} />
                                <StateChip state={state.id} />
                            </label>
                        ))}
                    </fieldset>
                    <label>
                        <input type="checkbox" checked={hideHandsOff} onChange={(event) => setHideHandsOff(event.target.checked)} />
                        Hide hands-off lanes
                    </label>
                </aside>

                <div className="groups">
                    {GROUP_ORDER.filter((state) => shown.has(state)).map((state) => {
                        const rows = visible.filter((ticket) => ticket.state === state);

                        return (
                            <section key={state} aria-labelledby={`group-${state}`}>
                                <div className="group-head">
                                    <h2 className="label" id={`group-${state}`}>{STATES.find((item) => item.id === state).label}</h2>
                                    <span className="muted">{rows.length}</span>
                                </div>
                                {rows.length === 0
                                    ? <p className="muted" style={{ margin: 0 }}>No tickets match.</p>
                                    : <TicketTable rows={rows} byKey={byKey} critical={critical} selected={selected} onSelect={select} expanded={expanded} />}
                            </section>
                        );
                    })}
                </div>

                <aside className="detail" aria-label="Selected ticket">
                    {current
                        ? <Selected ticket={current} byKey={byKey} critical={critical} href={href} />
                        : <Plate title="Selected ticket"><p className="muted" style={{ margin: 0 }}>Choose a row to see why it is in its state.</p></Plate>}
                </aside>
            </div>
        </Page>
    );
}

function TicketTable({ rows, byKey, critical, selected, onSelect, expanded }) {
    return (
        <div className="table-wrap">
            <table className="ledger">
                <thead>
                    <tr>
                        <th scope="col">Key</th>
                        <th scope="col">Slice</th>
                        <th scope="col">Title</th>
                        <th scope="col">Milestone</th>
                        <th scope="col">Linear status</th>
                        <th scope="col">Waiting on</th>
                        <th scope="col">Unblocks</th>
                    </tr>
                </thead>
                <tbody>
                    {rows.map((ticket) => {
                        const next = unblocks(ticket, byKey);

                        return [
                            <tr
                                key={ticket.key}
                                className="selectable"
                                aria-selected={selected === ticket.key}
                                onClick={() => onSelect(ticket.key)}
                            >
                                <td>
                                    <button type="button" className="row-button" onClick={(event) => { event.stopPropagation(); onSelect(ticket.key); }}>
                                        {ticket.key}
                                    </button>
                                </td>
                                <td className="nowrap">
                                    {ticket.slice || '—'}
                                    {critical.has(ticket.key) && <span className="critical-mark"> · critical</span>}
                                </td>
                                <td className="title-cell">{ticket.title}</td>
                                <td>{ticket.milestone ?? '—'}</td>
                                <td>{ticket.status}</td>
                                <td>{waitingOn(ticket, byKey) || '—'}</td>
                                <td>{next.length ? next.length : '—'}</td>
                            </tr>,
                            expanded && (
                                <tr key={`${ticket.key}-detail`} className="expanded" aria-selected={selected === ticket.key}>
                                    <td />
                                    <td colSpan={6}>
                                        {explain(ticket, byKey)}
                                        {ticket.note && <> {ticket.note}</>}
                                    </td>
                                </tr>
                            ),
                        ];
                    })}
                </tbody>
            </table>
        </div>
    );
}

function Selected({ ticket, byKey, critical, href }) {
    const name = (key) => (byKey[key] ? `${key} ${byKey[key].slice}`.trim() : key);
    const links = (keys) => (keys.length
        ? keys.map((key, index) => (
            <span key={key}>
                {index > 0 && ', '}
                {byKey[key] ? <Link href={href(key)}>{name(key)}</Link> : key}
            </span>
        ))
        : '—');

    return (
        <Plate title="Selected ticket" rainbow right={<StateChip state={ticket.state} />}>
            <div className="stack">
                <div>
                    <p className="kicker">{ticket.key}{ticket.slice && ` · ${ticket.slice}`}{critical.has(ticket.key) && ' · critical path'}</p>
                    <h2>{ticket.title}</h2>
                </div>
                <p style={{ margin: 0 }}>{explain(ticket, byKey)}</p>
                {ticket.note && <p className="soft" style={{ margin: 0 }}>{ticket.note}</p>}
                <dl>
                    <dt>Linear</dt><dd>{ticket.status}{ticket.assignee && ` · ${ticket.assignee}`}</dd>
                    <dt>Milestone</dt><dd>{ticket.milestone ?? '—'}</dd>
                    <dt>Order</dt><dd>{ticket.order ?? '—'}</dd>
                    <dt>Blocked by</dt><dd>{links(ticket.blockedBy)}</dd>
                    <dt>After</dt><dd>{links(ticket.after)}</dd>
                    <dt>Blocks</dt><dd>{links(ticket.blocks)}</dd>
                    <dt>Before</dt><dd>{links(ticket.before)}</dd>
                </dl>
                <div className="row">
                    <Link className="button" href={href(ticket.key)}>Open record</Link>
                    {ticket.url && <a className="button ghost" href={ticket.url} target="_blank" rel="noreferrer">Linear</a>}
                </div>
            </div>
        </Plate>
    );
}
