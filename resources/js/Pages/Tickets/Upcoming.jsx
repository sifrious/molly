import { useMemo, useState } from 'react';
import { Grad, Heading, Page, Plate, StateChip, UPCOMING_STATES, fetchedOn, stateLabel } from '../../ui';

const PRIORITIES = { 1: 'Urgent', 2: 'High', 3: 'Medium', 4: 'Low' };
const ROWS = 8;

export default function Upcoming({ upcoming }) {
    const [shown, setShown] = useState(() => new Set(UPCOMING_STATES.map((state) => state.id)));
    const [priority, setPriority] = useState('');
    const [epic, setEpic] = useState('');
    const [query, setQuery] = useState('');

    const byKey = useMemo(() => Object.fromEntries(upcoming.epics.flatMap((item) => item.tickets.map((ticket) => [ticket.key, ticket]))), [upcoming]);
    const total = Object.keys(byKey).length;
    const needle = query.trim().toLowerCase();
    const filtered = needle !== '' || priority !== '' || epic !== '' || shown.size < UPCOMING_STATES.length;

    const matches = (ticket) => shown.has(ticket.state)
        && (priority === '' || (ticket.priority !== 0 && ticket.priority <= Number(priority)))
        && (needle === '' || `${ticket.key} ${ticket.slice} ${ticket.title}`.toLowerCase().includes(needle));

    const epics = upcoming.epics
        .filter((item) => epic === '' || (item.key ?? 'none') === epic)
        .map((item) => ({ ...item, rows: item.tickets.filter(matches) }))
        .filter((item) => item.rows.length > 0);

    const toggleState = (state) => setShown((current) => {
        const next = new Set(current);
        next.has(state) ? next.delete(state) : next.add(state);

        return next;
    });

    return (
        <Page title="Upcoming tickets">
            <Heading
                kicker={`Linear project · read ${fetchedOn(upcoming)} · ${total} open tickets`}
                lede="Every open ticket in the project, under its epic. Ready means Linear records no open blocker. Blockers not read means the snapshot has no blocker data for the ticket, so check Linear before you start it."
            >
                What is coming <Grad>up.</Grad>
            </Heading>

            <div className="stats four" role="group" aria-label="Show tickets by state">
                {UPCOMING_STATES.map((state) => (
                    <button
                        key={state.id}
                        type="button"
                        className={`stat state-${state.id}`}
                        aria-pressed={shown.has(state.id)}
                        onClick={() => toggleState(state.id)}
                    >
                        <span className="stat-n">{upcoming.counts[state.id]}</span>
                        <span className="stat-l">{state.label}</span>
                    </button>
                ))}
            </div>

            {upcoming.next.length > 0 && (
                <Plate title="Next up" rainbow right={<span className="muted">Ready, by priority, then by how much each unblocks</span>}>
                    <ol className="next">
                        {upcoming.next.map((key) => {
                            const ticket = byKey[key];

                            return (
                                <li key={key}>
                                    <a className={`node state-${ticket.state}`} href={ticket.url} target="_blank" rel="noreferrer">
                                        <small>{key} · <Priority value={ticket.priority} /></small>
                                        <span>{ticket.title}</span>
                                    </a>
                                </li>
                            );
                        })}
                    </ol>
                </Plate>
            )}

            <div className="tracker two">
                <aside className="rail" aria-label="Filters">
                    <label className="stack" style={{ gap: 6, alignItems: 'stretch' }}>
                        <span className="label">Search</span>
                        <input className="field" type="search" value={query} onChange={(event) => setQuery(event.target.value)} placeholder="key or title" />
                    </label>
                    <label className="stack" style={{ gap: 6, alignItems: 'stretch' }}>
                        <span className="label">Priority</span>
                        <select className="field" value={priority} onChange={(event) => setPriority(event.target.value)}>
                            <option value="">Any priority</option>
                            <option value="1">Urgent</option>
                            <option value="2">High and above</option>
                            <option value="3">Medium and above</option>
                        </select>
                    </label>
                    <label className="stack" style={{ gap: 6, alignItems: 'stretch' }}>
                        <span className="label">Epic</span>
                        <select className="field" value={epic} onChange={(event) => setEpic(event.target.value)}>
                            <option value="">All epics</option>
                            {upcoming.epics.map((item) => (
                                <option key={item.key ?? 'none'} value={item.key ?? 'none'}>{item.key ? `${item.key} · ${item.title}` : item.title}</option>
                            ))}
                        </select>
                    </label>
                </aside>

                <div className="groups">
                    {epics.length === 0 && <p className="muted" style={{ margin: 0 }}>No tickets match.</p>}
                    {epics.map((item) => <Epic key={item.key ?? 'none'} epic={item} filtered={filtered} />)}
                </div>
            </div>
        </Page>
    );
}

function Epic({ epic, filtered }) {
    const [all, setAll] = useState(false);
    const id = `epic-${epic.key ?? 'none'}`;
    const rows = all ? epic.rows : epic.rows.slice(0, ROWS);

    return (
        <section aria-labelledby={id}>
            <div className="epic-head">
                <div>
                    {epic.key && <p className="kicker">{epic.key} · {epic.status} · <Priority value={epic.priority} /></p>}
                    <h2 className="epic-title" id={id}>
                        {epic.url ? <a href={epic.url} target="_blank" rel="noreferrer">{epic.title}</a> : epic.title}
                    </h2>
                </div>
                <div className="epic-progress">
                    <span className="muted">{epic.done} of {epic.total} done{filtered && ` · ${epic.rows.length} shown`}</span>
                    <div className="meter" aria-hidden="true"><span style={{ width: `${(epic.done / epic.total) * 100}%` }} /></div>
                </div>
            </div>
            <div className="table-wrap">
                <table className="ledger upcoming">
                    <thead>
                        <tr>
                            <th scope="col" className="col-key">Key</th>
                            <th scope="col">Title</th>
                            <th scope="col" className="col-state">State</th>
                            <th scope="col" className="col-priority">Priority</th>
                            <th scope="col" className="col-blocked">Blocked by</th>
                        </tr>
                    </thead>
                    <tbody>
                        {rows.map((ticket) => (
                            <tr key={ticket.key}>
                                <td className="key"><a href={ticket.url} target="_blank" rel="noreferrer">{ticket.key}</a></td>
                                <td>
                                    {ticket.title}
                                    {(ticket.slice || ticket.parent) && (
                                        <small>{[ticket.slice, ticket.parent && `in ${ticket.parent.key} ${ticket.parent.title}`].filter(Boolean).join(' · ')}</small>
                                    )}
                                </td>
                                <td>
                                    <StateChip state={ticket.state} />
                                    <small>{[ticket.status.toLowerCase() === stateLabel(ticket.state).toLowerCase() ? null : ticket.status, ticket.assignee].filter(Boolean).join(' · ')}</small>
                                </td>
                                <td><Priority value={ticket.priority} /></td>
                                <td>
                                    {ticket.openBlockers.length === 0
                                        ? <span className="muted">{ticket.state === 'unchecked' ? 'Not read' : '—'}</span>
                                        : ticket.openBlockers.map((blocker) => (
                                            <div key={blocker.key} title={blocker.title}>{blocker.key} <span className="muted">{blocker.status}</span></div>
                                        ))}
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
            {epic.rows.length > ROWS && (
                <button type="button" className="button ghost more" aria-expanded={all} onClick={() => setAll(! all)}>
                    {all ? `Show first ${ROWS}` : `Show all ${epic.rows.length}`}
                </button>
            )}
        </section>
    );
}

function Priority({ value }) {
    return <span className={`priority-${value}`}>{value === 0 ? 'No priority' : PRIORITIES[value]}</span>;
}
