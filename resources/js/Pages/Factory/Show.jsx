import { useRef } from 'react';
import { Link } from '@inertiajs/react';
import { Heading, Page, Plate } from '../../ui';
import { Digest, elapsed, FROM_BOARD, LiveStatus, moment, StateChip, useSteady } from '../../factory';
import { cardUrl, useLive } from '../../factory-live';
import { Evidence, LoopSteps } from '../../factory-evidence';
import { useMotionSetting } from '../../factory-motion';
import { ReviewPanel } from '../../factory-review';
import { Commands, Provenance } from '../../factory-commands';
import { BLOCKERS, QueuePlace } from '../../factory-board';

export default function FactoryTask({ card: initial }) {
    const root = useRef(null);
    const steady = useRef(() => {});
    const { value: card, connection, refresh } = useLive(initial, { url: cardUrl, key: 'card', before: (next) => steady.current(next) });
    steady.current = useSteady(root, card);
    useMotionSetting();
    const lease = card.workerLease;

    return (
        <Page title={card.title}>
            <p><Link href={card.boardUrl} onClick={back}>Back to the Factory</Link></p>
            <Heading kicker={`${card.ticket ?? card.localId} · ${card.origin === 'task' ? 'Saved task' : 'molly-core run'}`} lede={card.meaning}>
                {card.title}
            </Heading>
            <LiveStatus connection={connection} refresh={refresh} />
            <div ref={root}>
                <p className="row">
                    <StateChip id={card.state} label={card.stateLabel} />
                    <span className="muted">Reason: <code>{card.reason}</code></span>
                    {card.ticketStatus && <span className="muted">Linear says {card.ticketStatus}. The ticket status does not set the state.</span>}
                </p>
                {card.problems.map((problem) => <p key={problem.code} className="notice" role="status"><strong>{problem.code}</strong> {problem.text}</p>)}
                {card.blockers.map((blocker) => <p key={blocker.kind} className="notice" role="status"><strong>{BLOCKERS[blocker.kind] ?? 'Technical blocker'}.</strong> {blocker.text} No person was asked anything.</p>)}
                {card.state === 'needs_you' && <p className="notice" role="status"><strong>Question for you.</strong> A person decides this in the inbox. It is not a technical blocker.</p>}
                {card.queue && <p className="muted"><QueuePlace queue={card.queue} /></p>}
                <Commands card={card} onAnswered={refresh} />

                <div className="columns">
                    <Plate title="Identity" rainbow>
                        <ul className="records">
                            <li><span className="name">Task</span><span className="value"><code>{card.taskId}</code></span></li>
                            <li><span className="name">Run</span><span className="value">{card.runId ? <code>{card.runId}</code> : 'No attempt yet'}</span></li>
                            <li><span className="name">Attempt</span><span className="value">{card.attempt ?? 'Unknown'}</span></li>
                            <li><span className="name">Workspace</span><span className="value"><code>{card.workspace}</code></span></li>
                            <li><span className="name">Phase</span><span className="value">{card.phase ?? 'Unknown'}</span></li>
                            <li><span className="name">Elapsed</span><span className="value">{elapsed(card)}</span></li>
                            <li><span className="name">Cursor</span><span className="value">{card.cursor ?? 'None'}</span></li>
                            <li><span className="name">Category</span><span className="value">{card.category ?? 'Not recorded'}</span></li>
                        </ul>
                    </Plate>
                    <Plate title="Worker and decisions">
                        <ul className="records">
                            <li>
                                <span className="name">Worker</span><span className="value">{card.rosterWorker?.label ?? lease?.id ?? 'None'}</span>
                                {card.rosterWorker && <span className="more-text">{card.rosterWorker.state} · <code>{card.rosterWorker.reason}</code> · <Link href={`${card.boardUrl}#worker-${card.rosterWorker.id}`}>Show in the roster</Link></span>}
                            </li>
                            <li><span className="name">Lease</span><span className="value">{lease ? (lease.live ? 'Live' : 'Ended') : 'None'}</span>{lease?.leaseId && <span className="more-text"><code>{lease.leaseId}</code></span>}</li>
                            <li><span className="name">Lease generation</span><span className="value">{lease?.generation ?? 'Unknown'}</span></li>
                            <li><span className="name">Last heartbeat</span><span className="value">{moment(lease?.heartbeatAt)}</span></li>
                            <li><span className="name">Lease ends</span><span className="value">{moment(lease?.expiresAt)}</span></li>
                            <li><span className="name">May be claimed</span><span className="value">{card.claimable ? `Yes, by ${card.claimable}` : 'No'}</span></li>
                            <li><span className="name">Approval</span><span className="value">{card.approval ?? 'None'}</span></li>
                            <li>
                                <span className="name">Inbox decision</span><span className="value">{card.decision?.choice.replace('_', ' ') ?? 'None'}</span>
                                {card.decision?.note && <span className="more-text">{card.decision.note}</span>}
                            </li>
                        </ul>
                    </Plate>
                </div>

                <section aria-labelledby="attempts">
                    <div className="group-head"><h2 className="label" id="attempts">Attempts</h2><span className="muted">{card.runs.length}</span></div>
                    <div className="table-wrap">
                        <table className="ledger">
                            <thead><tr><th scope="col">Number</th><th scope="col">Run</th><th scope="col">Result</th><th scope="col">Revision</th><th scope="col">Started</th><th scope="col">Ended</th></tr></thead>
                            <tbody>
                                {card.runs.length === 0 && <tr><td colSpan={6} className="muted">No attempt yet.</td></tr>}
                                {card.runs.map((run) => (
                                    <tr key={run.id}>
                                        <td>{run.number}</td>
                                        <td className="key">{run.url ? <a href={run.url}>{run.id}</a> : run.id}</td>
                                        <td>{run.status}</td>
                                        <td><Digest value={run.revision} /></td>
                                        <td className="nowrap">{moment(run.startedAt)}</td>
                                        <td className="nowrap">{moment(run.endedAt)}</td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                </section>

                <section aria-labelledby="evidence">
                    <div className="group-head"><h2 className="label" id="evidence">Evidence by digest</h2><span className="muted">{card.artifacts.length}</span></div>
                    <div className="table-wrap">
                        <table className="ledger">
                            <thead><tr><th scope="col">Kind</th><th scope="col">Name</th><th scope="col">Digest</th><th scope="col">Revision</th></tr></thead>
                            <tbody>
                                {card.artifacts.length === 0 && <tr><td colSpan={4} className="muted">No evidence is on record. Missing evidence is not a pass.</td></tr>}
                                {card.artifacts.map((artifact, index) => (
                                    <tr key={`${artifact.kind}-${index}`}>
                                        <td>{artifact.kind.replaceAll('_', ' ')}</td>
                                        <td>{artifact.ref ?? 'Unknown'}</td>
                                        <td><Digest value={artifact.digest} /></td>
                                        <td><Digest value={artifact.revision} /></td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                </section>

                <ReviewPanel card={card} approvalsUrl={card.approvalsUrl} onAnswered={refresh} />

                {card.loop && <LoopSteps loop={card.loop} />}
                {card.evidence
                    ? <Evidence evidence={card.evidence} />
                    : <p className="notice" role="status">The .env file of this workspace cannot be read, so its secrets cannot be masked. The evidence of this card is not shown.</p>}

                <div className="columns">
                    <section aria-labelledby="delivery">
                        <div className="group-head"><h2 className="label" id="delivery">Delivery</h2><span className="muted">{card.delivery.length}</span></div>
                        <Provenance steps={card.provenance} />
                        {card.delivery.length === 0 && <p className="muted">No pull request, merge or hub report is on record. An approval is not a delivery.</p>}
                        <ul className="records">
                            {card.delivery.map((receipt, index) => (
                                <li key={`${receipt.kind}-${index}`}>
                                    <span className="name">{receipt.kind.replace('_', ' ')}</span>
                                    <span className="value">{receipt.state}</span>
                                    <span className="more-text">{receipt.ref ?? 'No reference'} · {moment(receipt.at)}</span>
                                </li>
                            ))}
                        </ul>
                    </section>
                    <section aria-labelledby="pages">
                        <div className="group-head"><h2 className="label" id="pages">Other pages</h2></div>
                        <ul className="factory-links">{card.links.map((link) => <li key={link.url}><a href={link.url}>{link.label}</a></li>)}</ul>
                    </section>
                </div>

                <section aria-labelledby="events">
                    <div className="group-head"><h2 className="label" id="events">Saved events</h2><span className="muted">{card.eventsTotal}</span></div>
                    {card.eventsTotal > card.events.length && <p className="muted">The newest {card.events.length} of {card.eventsTotal} events. The run page and the journal hold every one.</p>}
                    <div className="table-wrap">
                        <table className="ledger">
                            <thead><tr><th scope="col">Time</th><th scope="col">Event</th></tr></thead>
                            <tbody>
                                {card.events.length === 0 && <tr><td colSpan={2} className="muted">No event is saved for this card.</td></tr>}
                                {card.events.map((event, index) => (
                                    <tr key={index}>
                                        <td className="nowrap">{moment(event.at)}</td>
                                        <td><span className={`tone-${event.tone}`}>{event.text}</span>{event.detail && <small className="soft block detail-text">{event.detail}</small>}</td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                </section>
            </div>
        </Page>
    );
}

/** Go back in the browser's history when this page was opened from the board, so its lane and scroll position return. */
function back(event) {
    if (window.sessionStorage.getItem(FROM_BOARD) === window.location.pathname) {
        event.preventDefault();
        window.sessionStorage.removeItem(FROM_BOARD);
        window.history.back();
    }
}
