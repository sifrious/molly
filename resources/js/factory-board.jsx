import { useRef } from 'react';
import { Link } from '@inertiajs/react';
import { Plate, Problem } from './ui';
import { elapsed, FROM_BOARD, StateChip, time } from './factory';
import { accent } from './factory-motion';
import { ReviewQueue } from './factory-review';

/**
 * The lanes, the other states and the roster of the Factory board. It shows what the board it is
 * given says and holds no state of the work. `reduced` only names the motion setting on the root,
 * where the stylesheet reads it. Every card has a data-flip key, its ID, which never changes, and
 * every worker mark names its worker, so the board can be animated between two readings without a
 * stale copy left behind.
 */
export function Board({ factory, lane, setLane, other, setOther, reduced = false, said = '', onAnswered, ref }) {
    const lanes = factory.states.filter((state) => state.lane);
    const others = factory.states.filter((state) => ! state.lane);
    const shownOther = others.find((state) => state.id === other) ?? others[0];
    const workers = new Map(factory.workers.map((worker) => [worker.id, worker]));

    return (
        <div className="factory" ref={ref} data-motion={reduced ? 'reduced' : 'full'}>
            <p className="sr" role="status" aria-live="polite" aria-atomic="true">{said}</p>
            <div className="factory-main">
                <Tabs label="Lanes" states={lanes} selected={lane} select={setLane} prefix="lane" className="factory-lane-tabs" />
                <div className="factory-lanes">
                    {lanes.map((state) => (
                        <section key={state.id} id={`lane-${state.id}`} className="factory-lane" role="tabpanel" aria-labelledby={`lane-tab-${state.id}`} data-active={state.id === lane}>
                            <div className="plate-head"><h2 className="label">{state.label}</h2><span>{state.count}</span></div>
                            <Cards state={state} workers={workers} />
                        </section>
                    ))}
                </div>

                <section aria-labelledby="factory-others">
                    <div className="group-head"><h2 className="label" id="factory-others">Other states</h2></div>
                    <Tabs label="Other states" states={others} selected={shownOther.id} select={setOther} prefix="other" counts />
                    <div id={`other-${shownOther.id}`} role="tabpanel" aria-labelledby={`other-tab-${shownOther.id}`} className="factory-other">
                        <p className="soft">{shownOther.meaning}</p>
                        <Cards state={shownOther} workers={workers} wide />
                    </div>
                </section>
            </div>

            <aside className="factory-side" aria-label="Approvals and capacity">
                <ReviewQueue factory={factory} onAnswered={onAnswered} />
                <Plate title="Capacity" rainbow>
                    <ul className="records">
                        <li><span className="name">Worker slots</span><span className="value"><Fact fact={factory.capacity.slots} /></span></li>
                        <li><span className="name">Executing now</span><span className="value">{count(factory, 'executing')}</span></li>
                        <li><span className="name">Waiting for a worker</span><span className="value">{factory.claimable.start}</span></li>
                        <li><span className="name">May be retried</span><span className="value">{factory.claimable.retry}</span></li>
                        <li><span className="name">Waiting for you</span><span className="value">{count(factory, 'needs_you')}</span></li>
                        <li><span className="name">Lease without a heartbeat</span><span className="value"><Fact fact={factory.capacity.leaseSeconds} unit=" s" /></span></li>
                        <li><span className="name">Memory headroom</span><span className="value"><Fact fact={factory.capacity.memoryHeadroomGb} unit=" GB" /></span></li>
                        <li><span className="name">Memory available</span><span className="value"><Fact fact={factory.capacity.memoryAvailable} /></span></li>
                    </ul>
                    <p className="muted factory-note">{factory.capacity.multiWorkerReason}</p>
                    <p className="muted factory-note">The Factory only reads. It picks no task and starts no worker. Start one with <code>php artisan molly:worker start</code>.</p>
                </Plate>
                <Plate title="Workers" right={<span>{factory.workers.length}</span>}>
                    {factory.workers.length === 0 && <p className="muted">No worker, Orb or lease is on record.</p>}
                    <ul className="factory-workers">
                        {factory.workers.map((worker) => <li key={worker.id} id={`worker-${worker.id}`}><Worker worker={worker} /></li>)}
                    </ul>
                </Plate>
                <Plate title="What each state means">
                    <dl className="factory-legend">
                        {factory.states.map((state) => (
                            <div key={state.id}><dt><StateChip id={state.id} label={state.label} /></dt><dd>{state.meaning}</dd></div>
                        ))}
                    </dl>
                </Plate>
            </aside>
        </div>
    );
}

const count = (factory, id) => factory.states.find((state) => state.id === id)?.count ?? 0;

/** A value with where it comes from: configured, measured, recorded or unknown. */
function Fact({ fact, unit = '' }) {
    return fact.value === null
        ? <span className="muted">Unknown</span>
        : <>{fact.value}{unit} <span className="muted">({fact.basis})</span></>;
}

const WORKER_KINDS = { queue_worker: 'Queue worker', orb: 'Orb', claim: 'Claim outside the queue worker', loop_holder: 'molly-core process' };

/** The card a worker holds. A card outside the workspace in scope has no link and no title. */
function Held({ assignment }) {
    return assignment.url
        ? <><Link href={assignment.url}>{assignment.title}</Link> <span className="muted">{assignment.label}</span></>
        : <span className="muted">{assignment.title}</span>;
}

/** The mark of a worker: its first letter on its colour. Decorative; the text beside it names the worker. */
const MONOGRAM = { queue_worker: 'Q', orb: 'O', claim: 'C', loop_holder: 'M' };

export function Mark({ worker, ...where }) {
    return <span className="factory-mark" style={{ '--mark': accent(worker.id) }} aria-hidden="true" {...where}>{MONOGRAM[worker.kind] ?? 'W'}</span>;
}

function Worker({ worker }) {
    return (
        <article className="factory-worker" aria-label={worker.label}>
            <header>
                <strong><Mark worker={worker} data-worker-mark={worker.id} data-linked={worker.assignment ? 'true' : undefined} /> {worker.label}</strong>
                <span className={`chip worker-${worker.state}`}>{worker.state}</span>
            </header>
            <p className="muted">{WORKER_KINDS[worker.kind]}{worker.slot ? '' : ', outside the configured slots'} · <code>{worker.reason}</code></p>
            {worker.assignment && <p className="factory-linked">Works on <Held assignment={worker.assignment} /></p>}
            {! worker.assignment && worker.lastAssignment && <p>Last held <Held assignment={worker.lastAssignment} /></p>}
            {! worker.assignment && ! worker.lastAssignment && <p className="muted">Holds no card.</p>}
            <dl className="factory-facts">
                {worker.leaseId && <div><dt>Lease</dt><dd>{worker.leaseId}</dd></div>}
                {worker.generation !== null && <div><dt>Generation</dt><dd>{worker.generation}</dd></div>}
                <div><dt>Heartbeat</dt><dd>{worker.heartbeat.heartbeatAt ? time(worker.heartbeat.heartbeatAt) : 'Unknown'}{worker.heartbeat.stale ? ' (stale)' : ''}</dd></div>
                <div><dt>Stale after</dt><dd>{worker.heartbeat.staleAfterSeconds === null ? 'Unknown' : `${worker.heartbeat.staleAfterSeconds} s`}</dd></div>
                {Object.entries(worker.facts).map(([name, fact]) => <div key={name}><dt>{name}</dt><dd><Fact fact={fact} /></dd></div>)}
            </dl>
        </article>
    );
}

/** A row of tabs. The arrow keys, Home and End move between them. */
function Tabs({ label, states, selected, select, prefix, counts = false, className = '' }) {
    const refs = useRef({});
    const move = (event, index) => {
        const to = { ArrowRight: index + 1, ArrowLeft: index - 1, Home: 0, End: states.length - 1 }[event.key];
        if (to === undefined) {
            return;
        }
        event.preventDefault();
        const next = states[(to + states.length) % states.length];
        select(next.id);
        refs.current[next.id]?.focus();
    };

    return (
        <div className={`factory-tabs ${className}`} role="tablist" aria-label={label}>
            {states.map((state, index) => (
                <button
                    key={state.id}
                    ref={(element) => { refs.current[state.id] = element; }}
                    type="button"
                    role="tab"
                    id={`${prefix}-tab-${state.id}`}
                    data-focus-key={`${prefix}-tab-${state.id}`}
                    aria-selected={state.id === selected}
                    aria-controls={`${prefix}-${state.id}`}
                    tabIndex={state.id === selected ? 0 : -1}
                    onClick={() => select(state.id)}
                    onKeyDown={(event) => move(event, index)}
                >
                    {state.label} <span className="muted">{state.count}</span>
                    {counts && state.count === 0 && <span className="sr"> (no cards)</span>}
                </button>
            ))}
        </div>
    );
}

function Cards({ state, workers, wide = false }) {
    return (
        <>
            {state.cards.length === 0 && <p className="muted factory-empty">No cards.</p>}
            <ul className={`factory-cards${wide ? ' wide' : ''}`}>
                {state.cards.map((card) => <li key={card.id}><Card card={card} worker={card.worker?.live ? workers.get(card.workerId) : undefined} /></li>)}
            </ul>
            {state.moreUrl && <p className="factory-more"><Link href={state.moreUrl} preserveScroll>Show all {state.count}</Link> <span className="muted">Showing the first {state.cards.length}.</span></p>}
        </>
    );
}

/** Remember that a card was opened from the board, so its Back link returns here. */
const opened = (card) => window.sessionStorage.setItem(FROM_BOARD, new URL(card.url, window.location.href).pathname);

/** Why a card cannot go on, as a technical blocker. A question for a person is never one of these. */
export const BLOCKERS = {
    capacity: 'Scheduler: no free worker',
    write_scope: 'Scheduler: workspace in use',
    preflight: 'Start refused: a check before the run',
    sandbox: 'Start refused: sandbox unavailable',
    model: 'Start refused: model unavailable',
    package: 'Start refused: linked package missing',
    lease: 'Start refused: another lease holds it',
    attempts: 'No attempt left',
    resources: 'Start refused: not enough memory',
    queue: 'Queue cannot run tasks',
};

/** Where a start or a retry of the task waits, or why that is unknown. */
export function QueuePlace({ queue }) {
    if (! queue.known) {
        return <>Queue order unknown. {queue.why}</>;
    }
    if (! queue.requested) {
        return <>{queue.why}</>;
    }

    return <>{queue.retry ? 'Retry' : 'Start'} {queue.reserved ? 'taken by a worker' : `waits in the queue, ${queue.position} of ${queue.of}`}{queue.name && queue.name !== 'default' ? ` on ${queue.name}` : ''}.</>;
}

function Card({ card, worker }) {
    const heading = `card-${card.id}`;

    return (
        <article className={`factory-card factory-${card.state}`} aria-labelledby={heading} data-flip={card.id} id={`card-${card.id}`}>
            <header>
                <span className="factory-id" title={card.taskId}>{card.ticket ?? card.localId}</span>
                {card.category && <span className="chip">{card.category}</span>}
                {worker && <Mark worker={worker} data-card-mark={card.id} />}
                <StateChip id={card.state} label={card.stateLabel} />
            </header>
            <h3 id={heading}><Link href={card.url} onClick={() => opened(card)} data-focus-key={`card-${card.id}`}>{card.title}</Link></h3>
            <dl className="factory-facts">
                <div><dt>Phase</dt><dd>{card.phase ?? 'Unknown'}</dd></div>
                <div><dt>Attempt</dt><dd>{card.attempt ?? 'None yet'}{card.attempts > 1 ? ` (${card.attempts} runs)` : ''}</dd></div>
                <div><dt>Elapsed</dt><dd>{elapsed(card)}</dd></div>
                <div><dt>Worker</dt><dd>{card.worker
                    ? <>{card.workerId ? <a href={`#worker-${card.workerId}`}>{card.worker.id}</a> : card.worker.id}{card.worker.live ? '' : ' (lease ended)'}</>
                    : 'None'}</dd></div>
            </dl>
            {card.blockers.map((blocker) => <p key={blocker.kind} className="factory-blocker"><span className="chip">{BLOCKERS[blocker.kind] ?? 'Technical blocker'}</span> {blocker.text}</p>)}
            {card.queue && (card.queue.requested || card.state === 'queued') && <p className="factory-blocker muted"><QueuePlace queue={card.queue} /></p>}
            {card.state === 'needs_you' && <p className="factory-blocker"><span className="chip factory-needs_you">Question for you</span> <code>{card.reason}</code></p>}
            {(card.approval || card.delivered.length > 0 || card.ticketStatus || card.review) && (
                <p className="factory-marks">
                    {card.approval && <span className={`chip factory-approval-${card.approval}`}>Approval: {card.approval}</span>}
                    {card.review && <Link className="chip" href={`${card.url}#review`}>{card.review.authority === 'web' ? 'Review here' : card.review.authority === 'terminal' ? 'Approve in a terminal' : 'Cannot be approved now'}<span className="sr"> for {card.title}</span></Link>}
                    {card.review?.gate?.receipt && <span className="chip">Gate approval on record</span>}
                    {card.delivered.map((kind) => <span key={kind} className="chip">{kind.replace('_', ' ')}</span>)}
                    {card.ticketStatus && <span className="muted">Linear: {card.ticketStatus}</span>}
                </p>
            )}
            {card.problems.map((problem) => <Problem key={problem.code} text={`${problem.code}: ${problem.text}`} />)}
            <footer><Link href={`${card.url}#evidence`} onClick={() => opened(card)} data-focus-key={`card-${card.id}-evidence`}>Evidence<span className="sr"> of {card.title}</span></Link></footer>
        </article>
    );
}
