import { Link } from '@inertiajs/react';
import { useMemo } from 'react';
import {
    Grad, Heading, Page, Plate, StateChip, fetchedOn, indexTickets, useTicketHref,
} from '../../ui';

const HEAD = 176;
const PAD = 20;
const CARD_W = 180;
const CARD_H = 56;
const COL_W = 212;
const ROW_GAP = 12;
const LANE_MIN = 132;

const STROKES = {
    critical: { stroke: 'var(--pop)', width: 3, dash: undefined },
    blocks: { stroke: 'var(--ink)', width: 1.5, dash: undefined },
    soft: { stroke: 'var(--muted)', width: 1.5, dash: '6 5' },
};

export default function Milestones({ graph }) {
    const byKey = useMemo(() => indexTickets(graph), [graph]);
    const href = useTicketHref();
    const board = useMemo(() => layout(graph), [graph]);

    return (
        <Page title="Milestones" wide>
            <Heading
                kicker={`Linear snapshot · fetched ${fetchedOn(graph)} · ${graph.milestones.length} milestones`}
                lede="Each lane is a milestone from the curated order. Cards sit in columns by dependency depth, so every arrow runs left to right. The pink route is the critical path."
            >
                The road, in <Grad>lanes.</Grad>
            </Heading>

            <Plate
                title="Milestone swimlanes"
                rainbow
                right={<Legend />}
            >
                <div className="board">
                    <div className="lane-heads" style={{ width: HEAD, height: board.height }}>
                        {board.lanes.map((lane) => (
                            <div key={lane.id} className="lane-head" style={{ top: lane.top, height: lane.height }}>
                                <span className="lane-id">{lane.id}</span>
                                <b>{lane.name}</b>
                                <span className="muted">{lane.done} of {lane.total} done</span>
                                <div className="meter" aria-hidden="true"><span style={{ width: `${lane.total ? (lane.done / lane.total) * 100 : 0}%` }} /></div>
                            </div>
                        ))}
                    </div>
                    <div className="board-scroll">
                        <div className="lanes" style={{ width: board.width, height: board.height }}>
                            {board.lanes.map((lane) => (
                                <div key={lane.id} className="lane" style={{ top: lane.top, height: lane.height }} />
                            ))}
                            <svg className="edges" width={board.width} height={board.height} aria-hidden="true">
                                <defs>
                                    {Object.entries(STROKES).map(([kind, style]) => (
                                        <marker key={kind} id={`arrow-${kind}`} viewBox="0 0 8 8" refX="7" refY="4" markerWidth="9" markerHeight="9" markerUnits="userSpaceOnUse" orient="auto-start-reverse">
                                            <path d="M0 0 L8 4 L0 8 Z" fill={style.stroke} />
                                        </marker>
                                    ))}
                                </defs>
                                {board.edges.map((edge) => {
                                    const style = STROKES[edge.kind];

                                    return (
                                        <path
                                            key={`${edge.from}-${edge.to}`}
                                            d={edge.d}
                                            fill="none"
                                            stroke={style.stroke}
                                            strokeWidth={style.width}
                                            strokeDasharray={style.dash}
                                            opacity={edge.open || edge.kind === 'critical' ? 1 : 0.35}
                                            markerEnd={`url(#arrow-${edge.kind})`}
                                        />
                                    );
                                })}
                            </svg>
                            {board.cards.map((card) => {
                                const ticket = byKey[card.key];

                                return (
                                    <Link
                                        key={card.key}
                                        href={href(card.key)}
                                        className={`card state-${ticket.state}${ticket.state === 'done' ? ' done' : ''}${card.critical ? ' on-critical' : ''}`}
                                        style={{ left: card.x, top: card.y, width: CARD_W, height: CARD_H }}
                                        title={`${ticket.key} · ${ticket.title} · ${ticket.status}`}
                                    >
                                        <b>{ticket.slice ? `${ticket.slice} · ${ticket.key}` : ticket.key}</b>
                                        <span>{ticket.title}</span>
                                    </Link>
                                );
                            })}
                        </div>
                    </div>
                </div>
                {board.offBoard > 0 && (
                    <p className="muted" style={{ margin: '12px 0 0' }}>
                        {board.offBoard} more links connect these tickets to tickets that are not on a milestone. The tickets page lists them.
                    </p>
                )}
            </Plate>

            <section className="stack" style={{ gap: 8 }}>
                <h2 className="label">Milestones</h2>
                <div className="table-wrap">
                    <table className="ledger">
                        <thead><tr><th scope="col">Milestone</th><th scope="col">What it proves</th><th scope="col">Tickets</th></tr></thead>
                        <tbody>
                            {graph.milestones.map((milestone) => (
                                <tr key={milestone.id}>
                                    <td style={{ whiteSpace: 'nowrap' }}><b>{milestone.id}</b> · {milestone.name}</td>
                                    <td className="soft">{milestone.summary}</td>
                                    <td>
                                        <div className="row" style={{ gap: 6 }}>
                                            {milestone.tickets.filter((key) => byKey[key]).map((key) => (
                                                <Link key={key} href={href(key)} className={`chip state-${byKey[key].state}`} style={{ textDecoration: 'none' }}>
                                                    {byKey[key].slice || key}
                                                </Link>
                                            ))}
                                        </div>
                                    </td>
                                </tr>
                            ))}
                        </tbody>
                    </table>
                </div>
            </section>

            {graph.acceptance.length > 0 && (
                <section className="stack" style={{ gap: 8 }}>
                    <h2 className="label">Acceptance criteria</h2>
                    <div className="table-wrap">
                        <table className="ledger">
                            <thead><tr><th scope="col">Criterion</th><th scope="col">Tickets</th><th scope="col">Evidence</th></tr></thead>
                            <tbody>
                                {graph.acceptance.map((row) => (
                                    <tr key={row.criterion}>
                                        <td>{row.criterion}</td>
                                        <td>
                                            <div className="row" style={{ gap: 6 }}>
                                                {row.tickets.filter((key) => byKey[key]).map((key) => <StateChipLink key={key} ticket={byKey[key]} href={href} />)}
                                            </div>
                                        </td>
                                        <td className="soft">{row.evidence}</td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                </section>
            )}
        </Page>
    );
}

function StateChipLink({ ticket, href }) {
    return (
        <Link href={href(ticket.key)} className={`chip state-${ticket.state}`} style={{ textDecoration: 'none' }} title={ticket.title}>
            {ticket.slice || ticket.key}
        </Link>
    );
}

function Legend() {
    const sample = (kind) => {
        const style = STROKES[kind];

        return (
            <svg width="34" height="8" aria-hidden="true">
                <line x1="0" y1="4" x2="34" y2="4" stroke={style.stroke} strokeWidth={style.width} strokeDasharray={style.dash} />
            </svg>
        );
    };

    return (
        <div className="legend" style={{ textTransform: 'none', letterSpacing: 0, fontWeight: 400 }}>
            <span>{sample('critical')}critical path</span>
            <span>{sample('blocks')}Linear blocks</span>
            <span>{sample('soft')}curated order</span>
        </div>
    );
}

function layout(graph) {
    const lanesOf = new Map();
    graph.milestones.forEach((milestone, index) => {
        milestone.tickets.forEach((key) => {
            if (! lanesOf.has(key) && graph.tickets.some((ticket) => ticket.key === key)) {
                lanesOf.set(key, index);
            }
        });
    });

    const onBoard = (key) => lanesOf.has(key);
    const boardEdges = graph.edges.filter((edge) => onBoard(edge.from) && onBoard(edge.to));
    const offBoard = graph.edges.filter((edge) => onBoard(edge.from) !== onBoard(edge.to)).length;

    const before = new Map();
    boardEdges.forEach((edge) => before.set(edge.to, [...(before.get(edge.to) ?? []), edge.from]));
    const rank = new Map();
    const visiting = new Set();
    const rankOf = (key) => {
        if (rank.has(key)) {
            return rank.get(key);
        }
        visiting.add(key);
        const value = Math.max(-1, ...(before.get(key) ?? []).filter((other) => ! visiting.has(other)).map(rankOf)) + 1;
        visiting.delete(key);
        rank.set(key, value);

        return value;
    };
    [...lanesOf.keys()].forEach(rankOf);

    const slots = new Map();
    const cards = [];
    let top = 0;
    const lanes = graph.milestones.map((milestone, index) => {
        const keys = [...lanesOf.keys()].filter((key) => lanesOf.get(key) === index);
        keys.forEach((key) => {
            const slotKey = `${index}:${rank.get(key)}`;
            const slot = slots.get(slotKey) ?? 0;
            slots.set(slotKey, slot + 1);
            cards.push({ key, lane: index, rank: rank.get(key), slot });
        });
        const depth = Math.max(1, ...keys.map((key) => slots.get(`${index}:${rank.get(key)}`)));
        const height = Math.max(LANE_MIN, PAD * 2 + depth * CARD_H + (depth - 1) * ROW_GAP);
        const tickets = keys.map((key) => graph.tickets.find((ticket) => ticket.key === key));
        const lane = {
            id: milestone.id,
            name: milestone.name,
            top,
            height,
            total: tickets.length,
            done: tickets.filter((ticket) => ticket.state === 'done').length,
        };
        top += height;

        return lane;
    });

    const critical = new Set(graph.critical);
    const criticalEdge = new Set(graph.critical.slice(1).map((key, index) => `${graph.critical[index]}>${key}`));
    const placed = new Map(cards.map((card) => {
        const lane = lanes[card.lane];
        const used = slots.get(`${card.lane}:${card.rank}`);
        const block = used * CARD_H + (used - 1) * ROW_GAP;
        const y = lane.top + (lane.height - block) / 2 + card.slot * (CARD_H + ROW_GAP);
        const x = PAD + card.rank * COL_W;

        return [card.key, { ...card, x, y, critical: critical.has(card.key) }];
    }));

    const edges = boardEdges.map((edge) => {
        const from = placed.get(edge.from);
        const to = placed.get(edge.to);
        const x1 = from.x + CARD_W;
        const y1 = from.y + CARD_H / 2;
        const x2 = to.x - 2;
        const y2 = to.y + CARD_H / 2;
        const bend = to.x - (COL_W - CARD_W) / 2;
        const d = Math.abs(y1 - y2) < 1 ? `M ${x1} ${y1} H ${x2}` : `M ${x1} ${y1} H ${bend} V ${y2} H ${x2}`;
        const kind = criticalEdge.has(`${edge.from}>${edge.to}`) ? 'critical' : edge.kind;

        return { ...edge, kind, d };
    }).sort((a, b) => (a.kind === 'critical') - (b.kind === 'critical'));

    const columns = Math.max(1, ...cards.map((card) => card.rank + 1));

    return {
        width: PAD * 2 + (columns - 1) * COL_W + CARD_W,
        height: top,
        lanes,
        cards: [...placed.values()],
        edges,
        offBoard,
    };
}
