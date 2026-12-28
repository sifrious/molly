import { useRef } from 'react';
import { Link, useRemember } from '@inertiajs/react';
import { Grad, Heading, Page, Plate, Problem } from '../../ui';
import { elapsed, FROM_BOARD, LiveStatus, StateChip, time, useSteady } from '../../factory';
import { boardUrl, useLive } from '../../factory-live';

export default function Factory({ factory: initial }) {
    const root = useRef(null);
    const steady = useRef(() => {});
    const { value: factory, connection, refresh } = useLive(initial, { url: boardUrl, key: 'board', scope: initial.scope, before: (next) => steady.current(next) });
    steady.current = useSteady(root, factory);
    const lanes = factory.states.filter((state) => state.lane);
    const others = factory.states.filter((state) => ! state.lane);
    const [lane, setLane] = useRemember(lanes[0].id, 'factory-lane');
    const [other, setOther] = useRemember(others.find((state) => state.count > 0)?.id ?? others[0].id, 'factory-other');

    const shownOther = others.find((state) => state.id === other) ?? others[0];
    const scope = factory.workspaces.find((workspace) => workspace.key === factory.scope);

    return (
        <Page title="Factory" wide>
            <Heading
                kicker={`${factory.total} ${factory.total === 1 ? 'card' : 'cards'} in ${factory.scope === null ? 'every workspace' : scope?.label ?? factory.scope}`}
                lede="Every task Molly holds, by what its saved records show. While this page is open it asks Molly what changed and changes none of the records. Molly runs the same whether the page is open or not."
            >
                The <Grad>factory.</Grad>
            </Heading>

            <LiveStatus connection={connection} refresh={refresh} />

            {factory.error && <p className="notice errors" role="alert">{factory.error}</p>}
            {factory.problems.map((problem) => <p key={problem.code} className="notice" role="status">{problem.text}</p>)}

            <nav className="factory-scope" aria-label="Workspace">
                <span className="label">Workspace</span>
                <Link href={factory.allUrl} aria-current={factory.scope === null ? 'true' : undefined}>Every workspace</Link>
                {factory.workspaces.map((workspace) => (
                    <Link key={workspace.key} href={workspace.url} aria-current={factory.scope === workspace.key ? 'true' : undefined} title={workspace.key}>
                        {workspace.label} <span className="muted">{workspace.origin === 'task' ? 'saved tasks' : 'loop runs'} {workspace.cards}</span>
                    </Link>
                ))}
                <span className="muted factory-fresh">Read at <time dateTime={new Date(factory.observedAt).toISOString()}>{time(factory.observedAt)}</time> from {factory.cursor.records} records</span>
            </nav>

            <div className="stats four" role="group" aria-label="Cards in each lane">
                {lanes.map((state) => (
                    <a key={state.id} className={`stat factory-${state.id}`} href={`#lane-${state.id}`} onClick={() => setLane(state.id)}>
                        <span className="stat-n">{state.count}</span><span className="stat-l">{state.label}</span>
                    </a>
                ))}
            </div>

            <div className="factory" ref={root}>
                <div className="factory-main">
                    <Tabs label="Lanes" states={lanes} selected={lane} select={setLane} prefix="lane" className="factory-lane-tabs" />
                    <div className="factory-lanes">
                        {lanes.map((state) => (
                            <section key={state.id} id={`lane-${state.id}`} className="factory-lane" role="tabpanel" aria-labelledby={`lane-tab-${state.id}`} data-active={state.id === lane}>
                                <div className="plate-head"><h2 className="label">{state.label}</h2><span>{state.count}</span></div>
                                <Cards state={state} />
                            </section>
                        ))}
                    </div>

                    <section aria-labelledby="factory-others">
                        <div className="group-head"><h2 className="label" id="factory-others">Other states</h2></div>
                        <Tabs label="Other states" states={others} selected={shownOther.id} select={setOther} prefix="other" counts />
                        <div id={`other-${shownOther.id}`} role="tabpanel" aria-labelledby={`other-tab-${shownOther.id}`} className="factory-other">
                            <p className="soft">{shownOther.meaning}</p>
                            <Cards state={shownOther} wide />
                        </div>
                    </section>
                </div>

                <aside className="factory-side" aria-label="Capacity">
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
        </Page>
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

function Worker({ worker }) {
    return (
        <article className="factory-worker" aria-label={worker.label}>
            <header>
                <strong>{worker.label}</strong>
                <span className={`chip worker-${worker.state}`}>{worker.state}</span>
            </header>
            <p className="muted">{WORKER_KINDS[worker.kind]}{worker.slot ? '' : ', outside the configured slots'} · <code>{worker.reason}</code></p>
            {worker.assignment && <p>Works on <Held assignment={worker.assignment} /></p>}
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

function Cards({ state, wide = false }) {
    return (
        <>
            {state.cards.length === 0 && <p className="muted factory-empty">No cards.</p>}
            <ul className={`factory-cards${wide ? ' wide' : ''}`}>
                {state.cards.map((card) => <li key={card.id}><Card card={card} /></li>)}
            </ul>
            {state.moreUrl && <p className="factory-more"><Link href={state.moreUrl} preserveScroll>Show all {state.count}</Link> <span className="muted">Showing the first {state.cards.length}.</span></p>}
        </>
    );
}

/** Remember that a card was opened from the board, so its Back link returns here. */
const opened = (card) => window.sessionStorage.setItem(FROM_BOARD, new URL(card.url, window.location.href).pathname);

/** Why the scheduler leaves a card where it is. A question for a person is not one of these. */
const BLOCKERS = { capacity: 'Scheduler: capacity', write_scope: 'Scheduler: workspace in use', preflight: 'Scheduler: start refused' };

function Card({ card }) {
    const heading = `card-${card.id}`;

    return (
        <article className={`factory-card factory-${card.state}`} aria-labelledby={heading}>
            <header>
                <span className="factory-id" title={card.taskId}>{card.ticket ?? card.localId}</span>
                {card.category && <span className="chip">{card.category}</span>}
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
            {card.blockers.map((blocker) => <p key={blocker.kind} className="factory-blocker"><span className="chip">{BLOCKERS[blocker.kind]}</span> {blocker.text}</p>)}
            {card.state === 'needs_you' && <p className="factory-blocker"><span className="chip factory-needs_you">Question for you</span> <code>{card.reason}</code></p>}
            {(card.approval || card.delivered.length > 0 || card.ticketStatus) && (
                <p className="factory-marks">
                    {card.approval && <span className={`chip factory-approval-${card.approval}`}>Approval: {card.approval}</span>}
                    {card.delivered.map((kind) => <span key={kind} className="chip">{kind.replace('_', ' ')}</span>)}
                    {card.ticketStatus && <span className="muted">Linear: {card.ticketStatus}</span>}
                </p>
            )}
            {card.problems.map((problem) => <Problem key={problem.code} text={`${problem.code}: ${problem.text}`} />)}
            <footer><Link href={`${card.url}#evidence`} onClick={() => opened(card)} data-focus-key={`card-${card.id}-evidence`}>Evidence<span className="sr"> of {card.title}</span></Link></footer>
        </article>
    );
}
