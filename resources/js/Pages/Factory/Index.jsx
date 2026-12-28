import { useRef } from 'react';
import { Link, useRemember } from '@inertiajs/react';
import { Grad, Heading, Page } from '../../ui';
import { LiveStatus, time, useSteady } from '../../factory';
import { Board } from '../../factory-board';
import { boardUrl, useLive } from '../../factory-live';
import { useBoardMotion, useMotionSetting } from '../../factory-motion';

export default function Factory({ factory: initial }) {
    const root = useRef(null);
    const measure = useRef(() => {});
    const { value: factory, connection, refresh } = useLive(initial, { url: boardUrl, key: 'board', scope: initial.scope, before: (next) => measure.current(next) });
    const steady = useSteady(root, factory);
    const { reduced, toggle } = useMotionSetting();
    const { before: motion, said } = useBoardMotion(root, factory, connection, reduced);
    measure.current = (next) => {
        motion(next);
        steady(next);
    };
    const lanes = factory.states.filter((state) => state.lane);
    const others = factory.states.filter((state) => ! state.lane);
    const [lane, setLane] = useRemember(lanes[0].id, 'factory-lane');
    const [other, setOther] = useRemember(others.find((state) => state.count > 0)?.id ?? others[0].id, 'factory-other');

    const scope = factory.workspaces.find((workspace) => workspace.key === factory.scope);

    return (
        <Page title="Factory" wide>
            <Heading
                kicker={`${factory.total} ${factory.total === 1 ? 'card' : 'cards'} in ${factory.scope === null ? 'every workspace' : scope?.label ?? factory.scope}`}
                lede="Every task Molly holds, by what its saved records show. While this page is open it asks Molly what changed and changes none of the records. Molly runs the same whether the page is open or not."
            >
                The <Grad>factory.</Grad>
            </Heading>

            <div className="factory-controls">
                <LiveStatus connection={connection} refresh={refresh} />
                <button type="button" className="link-button" aria-pressed={reduced} onClick={toggle}>Reduce motion</button>
            </div>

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

            <Board factory={factory} lane={lane} setLane={setLane} other={other} setOther={setOther} reduced={reduced} said={said} onAnswered={refresh} ref={root} />
        </Page>
    );
}
