import { useMemo, useState } from 'react';
import { router, usePoll } from '@inertiajs/react';
import { Grad, Heading, Page, Plate } from '../ui';

const STEPS = ['Prepare', 'Write', 'Check', 'Finish'];
const ROWS = 20;
const CHECKS = { failed: 'Failed', unknown: 'Unknown', passed: 'Passed' };

const time = (ms) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
const day = (ms) => new Date(ms).toLocaleDateString([], { day: 'numeric', month: 'short' });

function lasted(from, to) {
    const minutes = Math.max(0, Math.floor((to - from) / 60000));

    return minutes < 1 ? 'under 1 min' : minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

export default function Status({ work, health, readinessUrl }) {
    const [run, setRun] = useState('');
    const [problems, setProblems] = useState(false);
    usePoll(5000, { only: ['work'] });

    const items = useMemo(() => [...work.running, ...work.ended], [work]);
    const events = useMemo(() => items
        .flatMap((item) => item.events.map((event, index) => ({ ...event, item, index })))
        .sort((a, b) => b.at - a.at || b.index - a.index), [items]);

    return (
        <Page title="Status">
            <Heading
                kicker={work.running.length ? `${work.running.length} running now` : 'Nothing is running'}
                lede="What Molly works on now, what she did last, and whether this machine is ready for more. The page reads the saved records again every 5 seconds."
            >
                What is happening <Grad>now.</Grad>
            </Heading>

            {work.error && <p className="notice" role="alert" style={{ margin: 0 }}>{work.error}</p>}

            <Plate title="Working on now" rainbow right={work.waiting > 0 && <span className="muted">{work.waiting} waiting to start</span>}>
                {work.running.length === 0 && <p style={{ margin: 0 }}>No run is in progress.</p>}
                <div className="stack" style={{ gap: 24 }}>
                    {work.running.map((item) => <Now key={item.id} item={item} />)}
                </div>
            </Plate>

            <div className="columns">
                <EventLog events={events} items={items} run={run} setRun={setRun} problems={problems} setProblems={setProblems} />
                <Health health={health} readinessUrl={readinessUrl} />
            </div>

            <section aria-labelledby="runs">
                <div className="group-head"><h2 className="epic-title" id="runs">Latest runs</h2></div>
                <div className="table-wrap">
                    <table className="ledger">
                        <thead>
                            <tr><th scope="col">Result</th><th scope="col">Work</th><th scope="col">Attempts</th><th scope="col">Took</th><th scope="col">Ended</th><th scope="col">Events</th></tr>
                        </thead>
                        <tbody>
                            {work.ended.length === 0 && <tr><td colSpan={6} className="muted">No finished runs yet.</td></tr>}
                            {work.ended.map((item) => (
                                <tr key={item.id}>
                                    <td><RunChip item={item} /></td>
                                    <td className="title-cell"><Name item={item} />{item.problems.map((problem) => <small className="problem" key={problem}>{problem}</small>)}</td>
                                    <td>{item.attempt ?? '—'}</td>
                                    <td className="nowrap">{lasted(item.startedAt, item.endedAt)}</td>
                                    <td className="nowrap">{day(item.endedAt)} {time(item.endedAt)}</td>
                                    <td>
                                        <button type="button" className="row-button" onClick={() => { setRun(item.id); setProblems(false); document.getElementById('log').scrollIntoView(); }}>
                                            Show {item.events.length}<span className="sr"> events of {item.title}</span>
                                        </button>
                                    </td>
                                </tr>
                            ))}
                        </tbody>
                    </table>
                </div>
            </section>
        </Page>
    );
}

function Now({ item }) {
    const at = STEPS.indexOf(item.step);

    return (
        <section>
            <h3 className="epic-title"><Name item={item} /></h3>
            {item.ticket?.title && <p className="soft" style={{ margin: '4px 0 0' }}>{item.ticket.title}</p>}
            {at >= 0 && (
                <ol className="steps">
                    {STEPS.map((step, index) => (
                        <li key={step} className={index < at ? 'done' : index === at ? 'current' : ''} aria-current={index === at ? 'step' : undefined}>{step}</li>
                    ))}
                </ol>
            )}
            <p style={{ margin: 0 }}>
                <strong>{item.doing}</strong>
                <span className="muted">{item.attempt ? ` · attempt ${item.attempt}` : ''} · running for {lasted(item.startedAt, Date.now())}</span>
            </p>
            {item.problems.length > 0 && <p className="problem" style={{ margin: '4px 0 0' }}>The last checks found: {item.problems.join(' ')}</p>}
        </section>
    );
}

function Name({ item }) {
    return (
        <>
            {item.ticket && (item.ticket.url
                ? <a href={item.ticket.url} target="_blank" rel="noreferrer" title={item.ticket.title ?? undefined}>{item.ticket.key}</a>
                : item.ticket.key)}
            {item.ticket && ' '}
            {item.url ? <a href={item.url}>{item.title}</a> : item.title}
        </>
    );
}

function RunChip({ item }) {
    return <span className={`chip run-${item.state}`}>{item.label}</span>;
}

function EventLog({ events, items, run, setRun, problems, setProblems }) {
    const [all, setAll] = useState(false);
    const matching = events.filter((event) => (run === '' || event.item.id === run) && (! problems || event.tone === 'bad' || event.tone === 'warn'));
    const rows = all ? matching : matching.slice(0, ROWS);

    return (
        <section aria-labelledby="log">
            <div className="epic-head">
                <h2 className="epic-title" id="log">Event log</h2>
                <div className="row">
                    <label className="row"><input type="checkbox" checked={problems} onChange={(event) => setProblems(event.target.checked)} /> Problems only</label>
                    <select className="field log-run" aria-label="Run" value={run} onChange={(event) => setRun(event.target.value)}>
                        <option value="">Latest {items.length} runs</option>
                        {items.map((item) => <option key={item.id} value={item.id}>{item.ticket ? `${item.ticket.key} · ` : ''}{item.title}</option>)}
                    </select>
                </div>
            </div>
            <div className="table-wrap">
                <table className="ledger">
                    <thead><tr><th scope="col">Time</th><th scope="col">Event</th></tr></thead>
                    <tbody>
                        {rows.length === 0 && <tr><td colSpan={2} className="muted">No events match.</td></tr>}
                        {rows.map((event) => (
                            <tr key={`${event.item.id}-${event.index}`}>
                                <td className="nowrap">{time(event.at)}<small className="muted block">{day(event.at)}</small></td>
                                <td>
                                    <span className={`tone-${event.tone}`}>{event.text}</span>
                                    {event.detail && <small className="soft block detail-text">{event.detail}</small>}
                                    {run === '' && <small className="muted block">{event.item.ticket ? `${event.item.ticket.key} · ` : ''}{event.item.title}</small>}
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
            {matching.length > ROWS && (
                <button type="button" className="button ghost more" aria-expanded={all} onClick={() => setAll(! all)}>
                    {all ? `Show latest ${ROWS}` : `Show all ${matching.length}`}
                </button>
            )}
        </section>
    );
}

function Health({ health, readinessUrl }) {
    const [checking, setChecking] = useState(false);
    const order = Object.keys(CHECKS);
    const rows = health && [...health].sort((a, b) => order.indexOf(a.status) - order.indexOf(b.status));
    const check = () => router.reload({ only: ['health'], onStart: () => setChecking(true), onFinish: () => setChecking(false) });

    return (
        <section aria-labelledby="health" aria-busy={! health || checking}>
            <div className="epic-head">
                <h2 className="epic-title" id="health">Health checks</h2>
                <button type="button" className="button ghost" onClick={check} disabled={! health || checking}>{checking ? 'Checking' : 'Check again'}</button>
            </div>
            <div className="table-wrap">
                <table className="ledger">
                    <thead><tr><th scope="col">Result</th><th scope="col">Check</th></tr></thead>
                    <tbody>
                        {! rows && <tr><td colSpan={2} className="muted">Running the checks.</td></tr>}
                        {rows?.map((row) => (
                            <tr key={row.name}>
                                <td><span className={`chip check-${row.status}`}>{CHECKS[row.status]}</span></td>
                                <td><strong>{row.name}</strong><small className="soft block detail-text">{row.message}</small></td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
            <p className="muted" style={{ margin: '8px 0 0' }}>Unknown means Molly did not measure it. <a href={readinessUrl}>Check another workspace</a></p>
        </section>
    );
}
