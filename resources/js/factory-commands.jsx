import { useState } from 'react';
import { moment, postJson } from './factory';

/**
 * Commands of a saved task on the Factory (MME-10118). A command goes to the route of the task
 * page, which answers whether Molly took it. That answer is not the outcome of a run: the page
 * waits until the board reads what the worker recorded, and says so until then.
 */

const LABELS = { start: 'Start', retry: 'Retry', stop: 'Stop', resume: 'Resume' };

const CONFIRM = {
    start: 'Molly queues a start. The queue worker checks the task and its attempts before it runs it.',
    retry: 'Molly queues another attempt. The queue worker checks the attempt limit before it runs it.',
    stop: 'Molly stops the task. A model request or a test that is running may finish first.',
};

const OUTCOMES = { accepted: 'Taken', already_requested: 'Already asked', refused: 'Refused' };

/** POST one command with the status the page showed. */
export async function sendCommand(url, expectedStatus, fetcher) {
    const body = await postJson(url, { expected_status: expectedStatus }, fetcher);
    if (typeof body?.outcome !== 'string') {
        throw new Error('Molly answered without an outcome. Read the board before you send the command again.');
    }

    return body;
}

/**
 * What the board shows since a command was taken. Null while the card is as it was: the worker has
 * not recorded anything yet.
 */
export function recordedSince(sent, card) {
    if (! sent || sent.outcome === 'refused') {
        return null;
    }
    const moved = card.state !== sent.card.state || card.cursor !== sent.card.cursor || card.updatedAt !== sent.card.updatedAt || card.runId !== sent.card.runId;

    return moved ? { state: card.state, stateLabel: card.stateLabel, reason: card.reason } : null;
}

export function Commands({ card, onAnswered }) {
    const [asking, setAsking] = useState(null);
    const [sending, setSending] = useState(false);
    const [sent, setSent] = useState(null);
    const [error, setError] = useState(null);
    if (card.commands.length === 0) {
        return null;
    }
    const send = async (command) => {
        setAsking(null);
        setSending(true);
        setError(null);
        try {
            const answer = await sendCommand(command.url, card.taskStatus);
            setSent({ ...answer, card: { state: card.state, cursor: card.cursor, updatedAt: card.updatedAt, runId: card.runId } });
            onAnswered?.();
        } catch (failure) {
            setError(failure.message);
        } finally {
            setSending(false);
        }
    };
    const recorded = recordedSince(sent, card);

    return (
        <section aria-labelledby="commands" className="factory-commands">
            <div className="group-head"><h2 className="label" id="commands">Commands</h2><span className="muted">Status {card.taskStatus ?? 'unknown'}</span></div>
            <ul className="factory-command-list">
                {card.commands.map((command) => (
                    <li key={command.command}>
                        <button type="button" className="button ghost" disabled={! command.enabled || sending} aria-describedby={command.why ? `why-${command.command}` : undefined} onClick={() => setAsking(command)}>{LABELS[command.command]}</button>
                        {command.why && <span id={`why-${command.command}`} className="soft">{command.why}</span>}
                    </li>
                ))}
            </ul>
            {asking && (
                <div className="factory-confirm" role="alertdialog" aria-labelledby="factory-command-confirm">
                    <p id="factory-command-confirm">{LABELS[asking.command]} {card.title}? {CONFIRM[asking.command]} The answer says whether Molly took the command, not how the run ends.</p>
                    <p className="row">
                        <button type="button" className="button" onClick={() => send(asking)}>Yes, {asking.command}</button>
                        <button type="button" className="button ghost" onClick={() => setAsking(null)}>No</button>
                    </p>
                </div>
            )}
            {error && <p className="notice errors" role="alert">{error} No answer came, so this page does not know whether Molly took the command. Read the board before you send it again.</p>}
            {sent && (
                <div className={`factory-receipt factory-receipt-${sent.outcome}`} role="status">
                    <strong>{OUTCOMES[sent.outcome] ?? sent.outcome}: {sent.command}</strong>{sent.code && <> <code>{sent.code}</code></>} at {moment(sent.at)}
                    <span className="block soft">{sent.message}</span>
                    {sent.outcome !== 'refused' && (recorded
                        ? <span className="block">Recorded since: the card is {recorded.stateLabel} (<code>{recorded.reason}</code>).</span>
                        : <span className="block muted">Waiting for the worker to record what happened. Nothing on this page is the outcome of the run.</span>)}
                </div>
            )}
        </section>
    );
}

/** Each step from a verified change to a deploy, as a receipt on record or the reason there is none. */
export function Provenance({ steps }) {
    const names = { verified: 'Verified', approved: 'Approved', pull_request: 'Pull request', merge: 'Merge', deploy: 'Deploy' };

    return (
        <ol className="factory-provenance">
            {steps.map((step) => (
                <li key={step.step} data-recorded={step.recorded}>
                    <span className="name">{names[step.step] ?? step.step}</span>
                    <span className="value">{step.recorded ? 'On record' : 'Not on record'}</span>
                    <span className="more-text">{step.recorded ? <>{step.receipt}{step.digest && <> <code title={step.digest}>{step.digest.slice(0, 12)}</code></>}</> : step.why}</span>
                </li>
            ))}
        </ol>
    );
}
