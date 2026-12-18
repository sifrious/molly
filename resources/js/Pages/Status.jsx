import { useMemo, useState } from 'react';
import { Link, router, usePoll } from '@inertiajs/react';
import { Grad, Heading, Page, Plate, Problem, WriterName } from '../ui';

const STEPS = ['Prepare', 'Write', 'Check', 'Finish'];
const ROWS = 12;
const RUNS = 8;
const CHECKS = { failed: 'Failed', unknown: 'Unknown', passed: 'Passed' };
const RESULTS = { running: 'Running', passed: 'Passed', review: 'Needs review', failed: 'Failed', stopped: 'Stopped early' };

const time = (ms) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
const day = (ms) => new Date(ms).toLocaleDateString([], { day: 'numeric', month: 'short' });

function lasted(from, to) {
    const minutes = Math.max(0, Math.floor((to - from) / 60000));

    return minutes < 1 ? 'under 1 min' : minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

export default function Status({ work, writers, health, readinessUrl, needsYouUrl }) {
    const [run, setRun] = useState('');
    const [problems, setProblems] = useState(false);
    const [result, setResult] = useState('');
    const [allRuns, setAllRuns] = useState(false);
    usePoll(5000, { only: ['work', 'writers'] });

    const items = useMemo(() => [...work.running, ...work.ended], [work]);
    const events = useMemo(() => items
        .flatMap((item) => item.events.map((event, index) => ({ ...event, item, index })))
        .sort((a, b) => b.at - a.at || b.index - a.index), [items]);
    const ended = work.ended.filter((item) => result === '' || item.state === result);

    return (
        <Page title="Status">
            <Heading
                kicker={work.running.length ? `${work.running.length} running now` : 'Nothing is running'}
                lede="What Molly works on now, which model writes it, what she did last, and whether this machine is ready for more. The page reads the saved records again every 5 seconds."
            >
                What is happening <Grad>now.</Grad>
            </Heading>

            {work.error && <p className="notice errors" role="alert">{work.error}</p>}

            <div className="stats" role="group" aria-label="Show the latest runs by result">
                {Object.entries(RESULTS).map(([id, label]) => {
                    const count = id === 'running' ? work.running.length : work.ended.filter((item) => item.state === id).length;

                    return id === 'running'
                        ? <a key={id} className="stat run-running" href="#now"><span className="stat-n">{count}</span><span className="stat-l">{label}</span></a>
                        : (
                            <button key={id} type="button" className={`stat run-${id}`} aria-pressed={result === '' || result === id} onClick={() => setResult(result === id ? '' : id)}>
                                <span className="stat-n">{count}</span><span className="stat-l">{label}</span>
                            </button>
                        );
                })}
            </div>

            <div className="columns" id="now">
                <Plate title="Working on now" rainbow right={work.waiting > 0 && <span className="muted">{work.waiting} waiting to start</span>}>
                    {work.running.length === 0 && <p className="soft">No run is in progress. {work.ended[0] && <>The last one was <Name item={work.ended[0]} />, {day(work.ended[0].endedAt)} at {time(work.ended[0].endedAt)}.</>}</p>}
                    <div className="stack" style={{ gap: 24 }}>
                        {work.running.map((item) => <Now key={item.id} item={item} />)}
                    </div>
                </Plate>
                <Plate title="Who writes the changes">
                    <ul className="records">
                        {writers.map((writer) => (
                            <li key={`${writer.orb}-${writer.name}-${writer.use}`}>
                                <span className="name">{writer.orb ? `Orb ${writer.orb}: ` : ''}{writer.name}</span>
                                <span className="value"><span className={`chip ${writer.ready ? `writer-${writer.kind}` : 'writer-unknown'}`}>{writer.label}</span></span>
                                <span className="more-text">{writer.use}. {writer.detail}</span>
                            </li>
                        ))}
                    </ul>
                </Plate>
            </div>

            <section aria-labelledby="runs">
                <div className="group-head">
                    <h2 className="label" id="runs">Latest runs</h2><span className="muted">{ended.length}</span>
                    {ended.some((item) => item.state === 'review') && <Link href={needsYouUrl}>Review them in the inbox</Link>}
                    {result && <button type="button" className="link-button" onClick={() => setResult('')}>Show every result</button>}
                </div>
                <div className="table-wrap">
                    <table className="ledger">
                        <thead>
                            <tr><th scope="col">Result</th><th scope="col">Work</th><th scope="col">Written by</th><th scope="col">Attempts</th><th scope="col">Took</th><th scope="col">Ended</th><th scope="col">Events</th></tr>
                        </thead>
                        <tbody>
                            {ended.length === 0 && <tr><td colSpan={7} className="muted">{result ? 'None of the latest runs has this result.' : 'No finished runs yet.'}</td></tr>}
                            {(allRuns ? ended : ended.slice(0, RUNS)).map((item) => (
                                <tr key={item.id}>
                                    <td><RunChip item={item} /></td>
                                    <td className="title-cell"><Name item={item} />{item.problems.map((problem) => <Problem key={problem} text={problem} />)}</td>
                                    <td><WriterName writer={item.writer} /></td>
                                    <td>{item.attempt ?? '—'}</td>
                                    <td className="nowrap">{lasted(item.startedAt, item.endedAt)}</td>
                                    <td className="nowrap">{time(item.endedAt)} <span className="muted">{day(item.endedAt)}</span></td>
                                    <td>
                                        <button type="button" className="link-button" onClick={() => { setRun(item.id); setProblems(false); document.getElementById('log').scrollIntoView(); }}>
                                            Show {item.events.length}<span className="sr"> events of {item.title}</span>
                                        </button>
                                    </td>
                                </tr>
                            ))}
                        </tbody>
                    </table>
                </div>
                {ended.length > RUNS && <button type="button" className="button ghost more" aria-expanded={allRuns} onClick={() => setAllRuns(! allRuns)}>{allRuns ? `Show latest ${RUNS}` : `Show all ${ended.length}`}</button>}
            </section>

            <div className="columns">
                <EventLog events={events} items={items} run={run} setRun={setRun} problems={problems} setProblems={setProblems} />
                <Health health={health} readinessUrl={readinessUrl} />
            </div>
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
            <p style={{ margin: '0 0 6px' }}>
                <strong>{item.doing}</strong>
                <span className="muted">{item.attempt ? ` · attempt ${item.attempt}` : ''} · running for {lasted(item.startedAt, Date.now())}</span>
            </p>
            <WriterName writer={item.writer} />
            {item.problems.map((problem) => <Problem key={problem} text={problem} />)}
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
                <h2 className="label" id="log">Event log</h2>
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
                    <thead><tr><th scope="col">Time</th><th scope="col">Event</th>{run === '' && <th scope="col">Work</th>}</tr></thead>
                    <tbody>
                        {rows.length === 0 && <tr><td colSpan={3} className="muted">No events match.</td></tr>}
                        {rows.map((event) => (
                            <tr key={`${event.item.id}-${event.index}`}>
                                <td className="nowrap">{time(event.at)} <span className="muted">{day(event.at)}</span></td>
                                <td>
                                    <span className={`tone-${event.tone}`}>{event.text}</span>
                                    {event.detail && <Detail text={event.detail} />}
                                </td>
                                {run === '' && <td className="soft">{event.item.ticket ? `${event.item.ticket.key} · ` : ''}{event.item.title}</td>}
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

function Detail({ text }) {
    return text.length > 160 || text.includes('\n')
        ? <details className="soft block"><summary>{text.split('\n')[0].slice(0, 120)}…</summary><span className="detail-text">{text}</span></details>
        : <small className="soft block detail-text">{text}</small>;
}

function Health({ health, readinessUrl }) {
    const [checking, setChecking] = useState(false);
    const open = (health ?? []).filter((row) => row.status !== 'passed').sort((a, b) => (a.status === 'failed' ? 0 : 1) - (b.status === 'failed' ? 0 : 1));
    const passed = (health ?? []).filter((row) => row.status === 'passed');
    const check = () => router.reload({ only: ['health'], onStart: () => setChecking(true), onFinish: () => setChecking(false) });

    return (
        <Plate
            title="Health checks"
            right={<button type="button" className="button ghost" onClick={check} disabled={! health || checking}>{checking ? 'Checking' : 'Check again'}</button>}
        >
            <div aria-busy={! health || checking}>
                {! health && <p className="muted">Running the checks.</p>}
                <ul className="records">
                    {open.map((row) => (
                        <li key={row.name}>
                            <span className="name">{row.name}</span>
                            <span className="value"><span className={`chip check-${row.status}`}>{CHECKS[row.status]}</span></span>
                            <span className="more-text">{row.message}</span>
                        </li>
                    ))}
                </ul>
                {passed.length > 0 && (
                    <details>
                        <summary>{passed.length} passed</summary>
                        <ul className="records">
                            {passed.map((row) => (
                                <li key={row.name}>
                                    <span className="name">{row.name}</span>
                                    <span className="value"><span className="chip check-passed">Passed</span></span>
                                    <span className="more-text">{row.message}</span>
                                </li>
                            ))}
                        </ul>
                    </details>
                )}
                {health && <p className="muted" style={{ marginBottom: 0 }}>Unknown means Molly did not measure it. <a href={readinessUrl}>Check another workspace</a></p>}
            </div>
        </Plate>
    );
}
