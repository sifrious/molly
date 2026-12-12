import { Link, usePage } from '@inertiajs/react';
import { useMemo } from 'react';
import {
    Grad, Page, Plate, StateChip, explain, fetchedOn, indexTickets, useTicketHref,
} from '../../ui';

export default function Show({ graph, ticketKey, pullRequestUrl }) {
    const byKey = useMemo(() => indexTickets(graph), [graph]);
    const href = useTicketHref();
    const { ticketsUrl } = usePage().props;
    const ticket = byKey[ticketKey];
    const onCritical = graph.critical.includes(ticket.key);
    const milestone = graph.milestones.find((item) => item.id === ticket.milestone);
    const acceptance = graph.acceptance.filter((row) => row.tickets.includes(ticket.key));
    const children = graph.tickets.filter((other) => other.parent === ticket.key);
    const earlier = [...ticket.blockedBy, ...ticket.after.filter((key) => ! ticket.blockedBy.includes(key))];
    const later = [...ticket.blocks, ...ticket.before.filter((key) => ! ticket.blocks.includes(key))];

    const keyList = (keys) => (keys.length
        ? keys.map((key, index) => (
            <span key={key}>
                {index > 0 && ', '}
                {byKey[key] ? <Link href={href(key)}>{key}</Link> : key}
            </span>
        ))
        : '—');

    const words = ticket.title.split(' ');
    const last = words.pop();

    return (
        <Page title={`${ticket.key} ${ticket.slice}`.trim()}>
            <div className="head">
                <p className="kicker">
                    <Link href={ticketsUrl}>Tickets</Link>
                    {' '}· {ticket.key}{ticket.slice && ` · ${ticket.slice}`} · snapshot {fetchedOn(graph)}
                </p>
                <h1 className={`display${ticket.title.length > 60 ? ' long' : ''}`}>{words.join(' ')} <Grad>{last}</Grad></h1>
                <div className="row">
                    <StateChip state={ticket.state} />
                    {onCritical && <span className="stamp">Critical path</span>}
                    {ticket.handsOff && <span className="chip" style={{ borderColor: 'var(--line)' }}>Hands-off lane</span>}
                    {ticket.url && <a className="button ghost" href={ticket.url} target="_blank" rel="noreferrer">Open in Linear</a>}
                </div>
            </div>

            <Plate title="Where it sits" rainbow>
                <div className="chain">
                    <Column title="Comes after" keys={earlier} byKey={byKey} href={href} ticket={ticket} />
                    <span className="chain-arrow" aria-hidden="true">→</span>
                    <div className="chain-col">
                        <span className="label">This ticket</span>
                        <div className={`node current state-${ticket.state}`}>
                            <b>{ticket.slice || ticket.key} <span className="muted" style={{ fontWeight: 400 }}>{ticket.title}</span></b>
                            <small>{ticket.key} · {ticket.status}</small>
                        </div>
                    </div>
                    <span className="chain-arrow" aria-hidden="true">→</span>
                    <Column title="Comes before" keys={later} byKey={byKey} href={href} ticket={ticket} />
                </div>
            </Plate>

            <div className="columns">
                <div className="stack" style={{ gap: 20 }}>
                    <Plate title="Why it is in this state">
                        <div className="stack">
                            <p style={{ margin: 0, fontSize: 14 }}>{explain(ticket, byKey)}</p>
                            {ticket.note && <p className="soft" style={{ margin: 0 }}>{ticket.note}</p>}
                        </div>
                    </Plate>

                    <Plate title="Next step">
                        <p style={{ margin: 0 }}>{nextStep(ticket, byKey)}</p>
                    </Plate>

                    {acceptance.length > 0 && (
                        <section className="stack" style={{ gap: 8 }}>
                            <h2 className="label">Acceptance criteria it serves</h2>
                            <div className="table-wrap">
                                <table className="ledger">
                                    <thead><tr><th scope="col">Criterion</th><th scope="col">Tickets</th><th scope="col">Evidence</th></tr></thead>
                                    <tbody>
                                        {acceptance.map((row) => (
                                            <tr key={row.criterion}>
                                                <td>{row.criterion}</td>
                                                <td>{keyList(row.tickets)}</td>
                                                <td className="soft">{row.evidence}</td>
                                            </tr>
                                        ))}
                                    </tbody>
                                </table>
                            </div>
                        </section>
                    )}
                </div>

                <Plate title="Properties">
                    <div className="detail" style={{ position: 'static' }}>
                        <dl>
                            <dt>Linear status</dt><dd>{ticket.status}</dd>
                            <dt>Assignee</dt><dd>{ticket.assignee ?? '—'}</dd>
                            <dt>Labels</dt><dd>{ticket.labels.length ? ticket.labels.join(', ') : '—'}</dd>
                            <dt>Milestone</dt><dd>{milestone ? `${milestone.id} · ${milestone.name}` : '—'}</dd>
                            <dt>Group</dt><dd>{ticket.group ?? '—'}</dd>
                            <dt>Order</dt><dd>{ticket.order ?? '—'}</dd>
                            <dt>Parent</dt><dd>{ticket.parent ? keyList([ticket.parent]) : '—'}</dd>
                            <dt>Children</dt><dd>{keyList(children.map((child) => child.key))}</dd>
                            <dt>Blocked by</dt><dd>{keyList([...ticket.blockedBy, ...ticket.offMapBlockers])}</dd>
                            <dt>Blocks</dt><dd>{keyList(ticket.blocks)}</dd>
                            <dt>Order after</dt><dd>{keyList(ticket.after)}</dd>
                            <dt>Order before</dt><dd>{keyList(ticket.before)}</dd>
                            <dt>Related</dt><dd>{keyList(ticket.related)}</dd>
                            <dt>Pull requests</dt>
                            <dd>
                                {ticket.pullRequests.length
                                    ? ticket.pullRequests.map((number, index) => (
                                        <span key={number}>{index > 0 && ', '}<a href={`${pullRequestUrl}${number}`} target="_blank" rel="noreferrer">#{number}</a></span>
                                    ))
                                    : '—'}
                            </dd>
                        </dl>
                    </div>
                </Plate>
            </div>
        </Page>
    );
}

function Column({ title, keys, byKey, href, ticket }) {
    return (
        <div className="chain-col">
            <span className="label">{title}</span>
            {keys.length === 0 && <p className="muted" style={{ margin: 0 }}>Nothing on the map.</p>}
            {keys.map((key) => {
                const other = byKey[key];
                const soft = ! ticket.blockedBy.includes(key) && ! ticket.blocks.includes(key);

                return (
                    <Link key={key} href={href(key)} className={`node state-${other.state}${other.state === 'done' ? ' done' : ''}`}>
                        <b>{other.slice || other.key} <span className="muted" style={{ fontWeight: 400 }}>{other.title}</span></b>
                        <small>{key} · {other.status} · {soft ? 'curated order' : 'Linear blocks'}</small>
                    </Link>
                );
            })}
        </div>
    );
}

function nextStep(ticket, byKey) {
    const openFirst = [...ticket.openBlockers, ...ticket.openAfter];
    switch (ticket.state) {
        case 'ready':
            return 'Start it. Nothing open stands before it.';
        case 'in_progress':
            return 'Finish the work underway, then the tickets after it can move.';
        case 'done':
            return 'Nothing left here.';
        default:
            return `Finish ${openFirst.map((key) => (byKey[key] ? `${key} ${byKey[key].slice}`.trim() : key)).join(', ') || 'the blockers off the map'} first.`;
    }
}
