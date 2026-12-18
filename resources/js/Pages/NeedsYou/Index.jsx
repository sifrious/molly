import { useState } from 'react';
import { Link, router, usePoll } from '@inertiajs/react';
import { Grad, Heading, Page, Plate, WriterName, ago } from '../../ui';

const NEEDS = { review: 'Review', approve: 'Approve', fix: 'Fix or retry', answer: 'Answer' };
const CHOICES = { accepted: 'Accepted', rejected: 'Rejected', set_aside: 'Set aside' };
const ROWS = 5;

export default function Index({ inbox, decideUrl }) {
    const [need, setNeed] = useState('');
    usePoll(15000, { only: ['inbox', 'nav'] });

    const open = inbox.items.filter((item) => item.decision === null);
    const decided = inbox.items.filter((item) => item.decision !== null).sort((a, b) => b.decision.at - a.decision.at);
    const shown = open.filter((item) => need === '' || item.need === need);
    const groups = Object.values(shown.reduce((all, item) => {
        (all[item.group] ??= { name: item.group, ticket: item.kind === 'run' ? item.ticket : null, items: [] }).items.push(item);

        return all;
    }, {}));

    return (
        <Page title="Needs you">
            <Heading
                kicker={open.length === 0 ? 'Nothing is waiting' : `${open.length} waiting for you`}
                lede="Work that stopped because a person has to look at it. Open one to see the change, what the checks said, and the decision it waits for."
            >
                What needs <Grad>you.</Grad>
            </Heading>

            {inbox.error && <p className="notice errors" role="alert">{inbox.error}</p>}

            <div className="stats four" role="group" aria-label="Show items by what they need">
                {Object.entries(NEEDS).map(([id, label]) => (
                    <button key={id} type="button" className={`stat need-${id}`} aria-pressed={need === '' || need === id} onClick={() => setNeed(need === id ? '' : id)}>
                        <span className="stat-n">{open.filter((item) => item.need === id).length}</span>
                        <span className="stat-l">{label}</span>
                    </button>
                ))}
            </div>

            {open.length === 0 && (
                <Plate title="All clear" rainbow>
                    <p>Nothing waits for you. Runs that the checks cannot confirm, failed tasks, approvals, plan questions and tickets in review appear here.</p>
                </Plate>
            )}

            {groups.map((group) => <Group key={group.name} group={group} decideUrl={decideUrl} />)}

            {decided.length > 0 && (
                <details>
                    <summary className="label">{decided.length} decided</summary>
                    <div className="table-wrap" style={{ marginTop: 8 }}>
                        <table className="ledger">
                            <thead><tr><th scope="col">Decision</th><th scope="col">Work</th><th scope="col">Note</th><th scope="col">Decided</th><th scope="col"><span className="sr">Reopen</span></th></tr></thead>
                            <tbody>
                                {decided.map((item) => (
                                    <tr key={item.key}>
                                        <td><span className={`chip ${item.decision.choice === 'rejected' ? 'run-failed' : 'run-stopped'}`}>{CHOICES[item.decision.choice]}</span></td>
                                        <td className="title-cell"><Link href={item.url}>{item.title}</Link><small className="block muted">{item.group}</small></td>
                                        <td>{item.decision.note ?? '—'}</td>
                                        <td className="nowrap">{ago(item.decision.at)} ago</td>
                                        <td><button type="button" className="link-button" onClick={() => router.post(decideUrl, { items: [item.key], choice: 'reopened' }, { preserveScroll: true })}>Reopen<span className="sr"> {item.title}</span></button></td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                </details>
            )}
        </Page>
    );
}

function Group({ group, decideUrl }) {
    const [all, setAll] = useState(false);
    const [choice, setChoice] = useState(null);
    const rows = all ? group.items : group.items.slice(0, ROWS);
    // Only runs can be accepted together. A task, a plan and a ticket each need their own answer.
    const bulk = group.items.length > 1 && group.items.every((item) => item.kind === 'run' && item.need === 'review');
    const decide = () => router.post(decideUrl, { items: group.items.map((item) => item.key), choice }, { preserveScroll: true, onFinish: () => setChoice(null) });

    return (
        <section>
            <div className="epic-head">
                <div>
                    <h2 className="epic-title">
                        {group.ticket?.url ? <a href={group.ticket.url} target="_blank" rel="noreferrer">{group.name}</a> : group.name}
                        {group.ticket?.title && ` ${group.ticket.title}`}
                    </h2>
                    <span className="muted">{group.items.length} {group.items.length === 1 ? 'item' : 'items'}</span>
                </div>
                {bulk && (choice === null
                    ? (
                        <div className="row">
                            <button type="button" className="button ghost" onClick={() => setChoice('accepted')}>Accept all {group.items.length}</button>
                            <button type="button" className="button ghost" onClick={() => setChoice('set_aside')}>Set all aside</button>
                        </div>
                    )
                    : (
                        <div className="row" role="alert">
                            <span>{choice === 'accepted' ? 'Accept' : 'Set aside'} {group.items.length} changes without opening them?</span>
                            <button type="button" className="button" onClick={decide}>Yes</button>
                            <button type="button" className="button ghost" onClick={() => setChoice(null)}>No</button>
                        </div>
                    ))}
            </div>
            <div className="table-wrap">
                <table className="ledger inbox">
                    <thead><tr><th scope="col">Needs</th><th scope="col">Work</th><th scope="col">Written by</th><th scope="col">Waiting</th></tr></thead>
                    <tbody>
                        {rows.map((item) => (
                            <tr key={item.key}>
                                <td><span className={`chip need-${item.need}`}>{NEEDS[item.need]}</span></td>
                                <td><Link className="key" style={{ whiteSpace: 'normal' }} href={item.url}>{item.kind === 'ticket' && `${item.id} `}{item.title}</Link><small className="block soft">{item.why}</small></td>
                                <td>{item.writer ? <WriterName writer={item.writer} /> : '—'}</td>
                                <td className="nowrap">{item.since ? ago(item.since) : '—'}</td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
            {group.items.length > ROWS && (
                <button type="button" className="button ghost more" aria-expanded={all} onClick={() => setAll(! all)}>{all ? `Show latest ${ROWS}` : `Show all ${group.items.length}`}</button>
            )}
        </section>
    );
}
