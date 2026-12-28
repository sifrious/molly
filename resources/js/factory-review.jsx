import { useState } from 'react';
import { Link } from '@inertiajs/react';
import { Plate } from './ui';
import { Digest, moment } from './factory';

/**
 * Human review on the Factory (MME-10117). The page shows what a person approves, by digest, and
 * sends approvals to the inbox's approvals route, which reads each candidate again and answers for
 * each one. The page moves no card on its own: a card changes lane when the board reads it so.
 * Rejecting, sending back and answering stay on the page of the inbox item.
 */

/** What a person sends to approve a candidate as they read it. */
export const approvalOf = (review) => ({ candidate: review.candidate, run: review.runId, digest: review.digest, workspace: review.workspace });

/** The candidates of a board that this page may approve. */
export const approvable = (factory) => factory.states.flatMap((state) => state.cards).filter((card) => card.review?.candidate && card.review.authority === 'web');

const OUTCOMES = { accepted: 'Approved', already_accepted: 'Already approved', stale: 'Stale, not approved', refused: 'Refused' };

function xsrf() {
    const cookie = typeof document === 'undefined' ? '' : document.cookie.split('; ').find((part) => part.startsWith('XSRF-TOKEN='));

    return cookie ? decodeURIComponent(cookie.slice('XSRF-TOKEN='.length)) : '';
}

/** POST the approvals. The same request ID goes with a retry, so the answers can be matched. */
export async function sendApprovals(url, request, items, fetcher = (...args) => window.fetch(...args)) {
    const response = await fetcher(url, {
        method: 'POST',
        credentials: 'same-origin',
        headers: { Accept: 'application/json', 'Content-Type': 'application/json', 'X-Requested-With': 'XMLHttpRequest', 'X-XSRF-TOKEN': xsrf() },
        body: JSON.stringify({ request, items }),
    });
    const body = await response.json().catch(() => null);
    if (! response.ok) {
        const errors = body?.errors ? Object.values(body.errors).flat() : [];
        throw new Error(errors[0] ?? body?.message ?? `Molly answered ${response.status}.`);
    }
    if (body?.request !== request || ! Array.isArray(body.results)) {
        throw new Error('Molly answered another request. Nothing on this page was changed. Read the board again.');
    }

    return body.results;
}

const requestId = () => (globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`).replace(/[^A-Za-z0-9-]/g, '');

/**
 * Send approvals and keep their answers. `retry` sends the same request again after a failure, so
 * a second try never records a second approval.
 */
function useApprovals(url, onAnswered) {
    const [state, setState] = useState({ phase: 'idle', request: null, items: [], results: [], error: null });
    const send = async (items, request = requestId()) => {
        setState({ phase: 'sending', request, items, results: [], error: null });
        try {
            const results = await sendApprovals(url, request, items);
            setState({ phase: 'answered', request, items, results, error: null });
            onAnswered?.();
        } catch (error) {
            setState({ phase: 'failed', request, items, results: [], error: error.message });
        }
    };

    return { ...state, send, retry: () => send(state.items, state.request), reset: () => setState({ phase: 'idle', request: null, items: [], results: [], error: null }) };
}

/**
 * The answers of one request, one line for each candidate, in the order they were sent. They
 * appear only once Molly answered, one after another unless motion is reduced.
 */
export function Receipts({ results }) {
    return (
        <ol className="factory-receipts" role="status" aria-live="polite">
            {results.map((result, index) => (
                <li key={result.candidate} className={`factory-receipt factory-receipt-${result.outcome}`} style={{ '--order': index }}>
                    <strong>{OUTCOMES[result.outcome] ?? result.outcome}</strong> {result.title ?? result.candidate}
                    {result.code && <> <code>{result.code}</code></>}
                    <span className="block soft">{result.message}</span>
                    {result.receipt?.digest && <span className="block muted">Digest <Digest value={result.receipt.digest} /></span>}
                </li>
            ))}
        </ol>
    );
}

/** The candidates of the board in scope, to approve one or several. Terminal approvals are listed with their command. */
export function ReviewQueue({ factory, onAnswered }) {
    const candidates = approvable(factory);
    const terminal = factory.states.flatMap((state) => state.cards).filter((card) => card.review?.authority === 'terminal');
    const [chosen, setChosen] = useState([]);
    const [confirming, setConfirming] = useState(false);
    const approvals = useApprovals(factory.approvalsUrl, onAnswered);
    const picked = candidates.filter((card) => chosen.includes(card.review.candidate));
    const busy = approvals.phase === 'sending';
    const toggle = (candidate) => setChosen((held) => (held.includes(candidate) ? held.filter((one) => one !== candidate) : [...held, candidate]));
    const confirm = () => {
        setConfirming(false);
        approvals.send(picked.map((card) => approvalOf(card.review)));
        setChosen([]);
    };

    return (
        <Plate title="Waiting for your approval" right={<span>{candidates.length}</span>}>
            {candidates.length === 0 && <p className="muted">No verified change in this view waits for an approval this page can give.</p>}
            {candidates.length > 0 && (
                <fieldset className="factory-review-list" disabled={busy}>
                    <legend className="sr">Changes to approve</legend>
                    {candidates.map((card) => (
                        <label key={card.review.candidate} className="factory-review-item">
                            <input type="checkbox" checked={chosen.includes(card.review.candidate)} onChange={() => toggle(card.review.candidate)} />
                            <span>
                                <Link href={`${card.url}#review`}>{card.title}</Link>
                                <span className="block muted">Run {card.review.runId.slice(0, 8)}, attempt {card.review.attempt ?? 'unknown'}, digest <Digest value={card.review.digest} /></span>
                            </span>
                        </label>
                    ))}
                </fieldset>
            )}
            {candidates.length > 0 && ! confirming && (
                <p className="row"><button type="button" className="button ghost" disabled={busy || picked.length === 0} onClick={() => setConfirming(true)}>Approve {picked.length} selected</button></p>
            )}
            {confirming && (
                <div className="factory-confirm" role="alertdialog" aria-labelledby="factory-confirm-text">
                    <p id="factory-confirm-text">Approve these {picked.length} {picked.length === 1 ? 'change' : 'changes'}? Molly checks each one again against the digest shown. A change that moved on stays unapproved. Nothing is committed, pushed or merged.</p>
                    <ul>{picked.map((card) => <li key={card.review.candidate}>{card.title} <Digest value={card.review.digest} /></li>)}</ul>
                    <p className="row">
                        <button type="button" className="button" onClick={confirm}>Yes, approve {picked.length}</button>
                        <button type="button" className="button ghost" onClick={() => setConfirming(false)}>No</button>
                    </p>
                </div>
            )}
            {busy && <p className="muted" role="status">Sending {approvals.items.length} {approvals.items.length === 1 ? 'approval' : 'approvals'}. Each one is checked again.</p>}
            {approvals.phase === 'failed' && (
                <div className="notice errors" role="alert">
                    <p>{approvals.error} No answer came, so this page does not know what was recorded.</p>
                    <button type="button" className="button ghost" onClick={approvals.retry}>Send the same request again</button>
                </div>
            )}
            {approvals.phase === 'answered' && <Receipts results={approvals.results} />}
            {terminal.length > 0 && (
                <details className="factory-terminal-list">
                    <summary>{terminal.length} approved in a terminal only</summary>
                    <ul className="records">
                        {terminal.map((card) => (
                            <li key={card.id}>
                                <span className="name"><Link href={`${card.url}#review`}>{card.title}</Link></span>
                                <span className="value">{card.review.gate?.receipt ? 'Gate approval on record' : 'No gate approval yet'}</span>
                            </li>
                        ))}
                    </ul>
                </details>
            )}
        </Plate>
    );
}

const words = (text) => String(text).replaceAll('_', ' ');

/** Everything a person reads before they approve one card, and the decision that fits it. */
export function ReviewPanel({ card, approvalsUrl, onAnswered }) {
    const review = card.review;
    const approvals = useApprovals(approvalsUrl, onAnswered);
    const [confirming, setConfirming] = useState(false);
    if (! review) {
        return null;
    }
    const tests = card.evidence?.tests;
    const tarpit = card.evidence?.tarpit;
    const open = tarpit ? tarpit.checks.filter((check) => check.status !== 'passed') : [];
    const risks = [
        ...card.problems.map((problem) => `${problem.code}: ${problem.text}`),
        ...card.blockers.map((blocker) => blocker.text),
        ...(tests?.green.blockers ?? []),
        ...(tests?.green.uncertainty ?? []),
    ];

    return (
        <section aria-labelledby="review" className="factory-review">
            <div className="group-head"><h2 className="label" id="review">Review</h2><span className="muted">{review.authority === 'web' ? 'This page can record the decision' : review.authority === 'terminal' ? 'A person decides in a terminal' : 'Nothing can be decided now'}</span></div>
            <div className="columns">
                <Plate title="What you approve" rainbow>
                    <ul className="records">
                        <li><span className="name">Candidate</span><span className="value"><code>{review.candidate ?? 'Not in the inbox'}</code></span></li>
                        <li><span className="name">Run</span><span className="value"><code>{review.runId}</code></span></li>
                        <li><span className="name">Attempt</span><span className="value">{review.attempt ?? 'Unknown'}</span></li>
                        <li><span className="name">Base revision</span><span className="value"><Digest value={review.revision} /></span></li>
                        <li><span className="name">Digest</span><span className="value">{review.digest ? <code className="factory-digest">{review.digest}</code> : 'Unknown'}</span>{review.digestOf && <span className="more-text">{review.digestOf}</span>}</li>
                        <li><span className="name">Diff digest</span><span className="value"><Digest value={review.diffDigest} /></span></li>
                        <li><span className="name">Files in scope</span><span className="value">{review.scope.length}</span><span className="more-text">{review.scope.length === 0 ? 'No file is named.' : review.scope.join(', ')}</span></li>
                        {(tests?.protected ?? []).map((file) => <li key={file.path}><span className="name">Protected</span><span className="value">{file.path}</span><span className="more-text"><Digest value={file.digest} /></span></li>)}
                    </ul>
                </Plate>
                <Plate title="What was checked">
                    <ul className="records">
                        <li><span className="name">RED</span><span className="value">{tests ? words(tests.red.status) : 'Not shown'}</span>{tests?.red.classification && <span className="more-text">{words(tests.red.classification)}</span>}</li>
                        {(tests?.green.commands ?? []).map((command, index) => (
                            <li key={index}><span className="name">GREEN</span><span className="value">{command.ran ? (command.exitStatus === null ? 'Exit status unknown' : `Exit ${command.exitStatus}`) : 'Did not run'}</span><span className="more-text"><code>{command.command ?? 'Unknown command'}</code></span></li>
                        ))}
                        {tests && tests.green.commands.length === 0 && <li><span className="name">GREEN</span><span className="value">No command on record</span></li>}
                        <li><span className="name">Tarpit</span><span className="value">{tarpit ? `${7 - open.length} of 7 passed` : 'Not shown'}</span>{open.length > 0 && <span className="more-text">{open.map((check) => `${check.code} ${words(check.status)}`).join(', ')}</span>}</li>
                        {(tarpit?.findings ?? []).map((finding, index) => <li key={index}><span className="name">Finding</span><span className="value">{finding.code} {finding.path}:{finding.line}</span><span className="more-text">{finding.problem}</span></li>)}
                    </ul>
                    {risks.length === 0 ? <p className="muted">No unresolved risk is on record. That is not a review.</p> : <ul className="factory-risks">{risks.map((risk) => <li key={risk}>{risk}</li>)}</ul>}
                </Plate>
            </div>

            {review.authority === 'web' && review.candidate && (
                <div className="factory-decide">
                    {! confirming && approvals.phase !== 'answered' && (
                        <p className="row">
                            <button type="button" className="button" disabled={approvals.phase === 'sending'} onClick={() => setConfirming(true)}>Approve this change</button>
                            {review.inboxUrl && <a className="button ghost" href={review.inboxUrl}>Reject, send back or answer in the inbox</a>}
                        </p>
                    )}
                    {confirming && (
                        <div className="factory-confirm" role="alertdialog" aria-labelledby="factory-approve-one">
                            <p id="factory-approve-one">Approve run <code>{review.runId}</code> with digest <code>{review.digest.slice(0, 12)}</code>? If the change moved on, nothing is approved. Nothing is committed, pushed or merged.</p>
                            <p className="row">
                                <button type="button" className="button" onClick={() => { setConfirming(false); approvals.send([approvalOf(review)]); }}>Yes, approve</button>
                                <button type="button" className="button ghost" onClick={() => setConfirming(false)}>No</button>
                            </p>
                        </div>
                    )}
                    {approvals.phase === 'failed' && (
                        <div className="notice errors" role="alert">
                            <p>{approvals.error} No answer came, so this page does not know what was recorded.</p>
                            <button type="button" className="button ghost" onClick={approvals.retry}>Send the same request again</button>
                        </div>
                    )}
                    {approvals.phase === 'answered' && <Receipts results={approvals.results} />}
                </div>
            )}
            {review.authority !== 'web' && <p className="notice" role="status">{review.why}</p>}
            {review.terminal && review.authority !== 'web' && (
                <div className="factory-terminal">
                    <p className="label">Run in a terminal</p>
                    <pre className="output" tabIndex={0}><code>{review.terminal}</code></pre>
                    {review.gate && <p className="muted">Check it first with <code>{review.gate.check}</code>. <code>&lt;task.json&gt;</code> is the task file given to molly-core run, and <code>&lt;evidence&gt;</code> the folder given to its <code>--evidence</code>. The Factory does not know either.</p>}
                </div>
            )}
            {review.gate && (
                <p className={review.gate.receipt ? 'notice' : 'muted'} role="status">
                    {review.gate.receipt
                        ? <>The gate log holds approval <code>{review.gate.receipt.id}</code> of this run by {review.gate.receipt.by ?? 'a person'} at {moment(review.gate.receipt.at)}, digest <Digest value={review.gate.receipt.digest} />{review.gate.receipt.withoutPass ? ', recorded without Molly\'s PASS' : ''}. <code>molly-gate audit</code> verifies the whole log.</>
                        : 'The gate log holds no approval of this run.'}
                </p>
            )}
        </section>
    );
}
