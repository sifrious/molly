import { useState } from 'react';
import { Link, router } from '@inertiajs/react';
import { Page, Plate, Problem, WriterName, ago } from '../../ui';

const CHOICES = { accepted: 'You accepted it', rejected: 'You rejected it', set_aside: 'You set it aside' };

export default function Show({ item, evidence, place, of, previous, next, inboxUrl, decideUrl }) {
    return (
        <Page title={item.title}>
            <div className="epic-head">
                <div className="head">
                    <p className="kicker">
                        <Link href={inboxUrl}>Needs you</Link> · {item.ticket?.url ? <a href={item.ticket.url} target="_blank" rel="noreferrer">{item.ticket.key}</a> : item.group}
                        {place && ` · ${place} of ${of}`}
                    </p>
                    <h1 className="display long">{item.title}</h1>
                    <p className="lede">{item.why}</p>
                </div>
                {(previous || next) && (
                    <nav className="row" aria-label="Items in this group" style={{ flex: 'none' }}>
                        {previous && <Link className="button ghost" href={previous}>Previous</Link>}
                        {next && <Link className="button ghost" href={next}>Next</Link>}
                    </nav>
                )}
            </div>

            <div className="workspace">
                <div className="stack" style={{ gap: 20, minWidth: 0 }}>
                    {evidence.problems.length > 0 && (
                        <Plate title="Why it stopped">
                            {evidence.problems.map((problem) => <Problem key={problem} text={problem} />)}
                        </Plate>
                    )}
                    {evidence.request && (
                        <Plate title={item.kind === 'plan' ? 'The plan' : 'What was asked'}>
                            <Long text={evidence.request} />
                            {evidence.acceptance.length > 0 && <><p className="label" style={{ margin: '12px 0 4px' }}>Done when</p><ul style={{ margin: 0, paddingLeft: 18 }}>{evidence.acceptance.map((line) => <li key={line}>{line}</li>)}</ul></>}
                        </Plate>
                    )}
                    {evidence.diffSource && (
                        <Plate title="The change" rainbow>
                            <div className="stack">
                                <p className="soft" style={{ margin: 0 }}>{evidence.diffSource}</p>
                                {evidence.diff && <Diff text={evidence.diff} />}
                            </div>
                        </Plate>
                    )}
                    {evidence.checks.length > 0 && (
                        <Plate title="What the checks said">
                            {evidence.checks.map((check) => (
                                <div key={check.name}>
                                    <p style={{ margin: 0, overflowWrap: 'anywhere' }}><span className={`chip check-${check.passed ? 'passed' : 'failed'}`}>{check.result}</span> {check.name}</p>
                                    {check.output && <pre className="output" tabIndex={0}>{check.output}</pre>}
                                </div>
                            ))}
                        </Plate>
                    )}
                </div>
                <aside className="decision">
                    <Plate title="Your decision">
                        <Decision key={item.key} item={item} evidence={evidence} decideUrl={decideUrl} />
                    </Plate>
                    <Plate title="Facts" className="detail">
                        <dl>
                            {item.writer && <><dt>Written by</dt><dd><WriterName writer={item.writer} /></dd></>}
                            {item.since && <><dt>Waiting</dt><dd>{ago(item.since)}</dd></>}
                            {evidence.facts.map((fact) => <FactRow key={fact.name} fact={fact} />)}
                        </dl>
                    </Plate>
                </aside>
            </div>
        </Page>
    );
}

function FactRow({ fact }) {
    return <><dt>{fact.name}</dt><dd>{fact.value}</dd></>;
}

function Decision({ item, evidence, decideUrl }) {
    const [note, setNote] = useState('');
    const [files, setFiles] = useState(evidence.files.join('\n'));
    const [busy, setBusy] = useState(false);
    const send = (url, data) => router.post(url, data, { onStart: () => setBusy(true), onFinish: () => setBusy(false) });
    const decide = (choice) => send(decideUrl, { items: [item.key], choice, note });
    const aside = (label) => <button type="button" className="button ghost" disabled={busy} onClick={() => decide('set_aside')}>{label}</button>;

    if (item.decision) {
        return (
            <div className="stack">
                <p style={{ margin: 0 }}><strong>{CHOICES[item.decision.choice]}</strong> {ago(item.decision.at)} ago.</p>
                {item.decision.note && <p className="request" style={{ margin: 0 }}>{item.decision.note}</p>}
                <button type="button" className="button ghost" disabled={busy} onClick={() => decide('reopened')} style={{ alignSelf: 'start' }}>Reopen</button>
            </div>
        );
    }

    if (item.kind === 'plan' && evidence.question) {
        return (
            <form className="stack" onSubmit={(event) => { event.preventDefault(); send(item.url, { step: evidence.question.id, answer: note }); }}>
                <label htmlFor="answer"><strong>{evidence.question.text}</strong></label>
                <textarea id="answer" className="field" rows={5} required maxLength={600} value={note} onChange={(event) => setNote(event.target.value)} aria-describedby="answer-help" />
                <p className="hint" id="answer-help" style={{ margin: 0 }}>{evidence.question.help}</p>
                <div className="row"><button type="submit" className="button" disabled={busy}>Save answer</button>{aside('Set aside')}</div>
                <Links links={evidence.links} />
            </form>
        );
    }

    if (item.kind === 'run') {
        return (
            <div className="stack">
                <label htmlFor="note">Note</label>
                <textarea id="note" className="field" rows={4} maxLength={2000} value={note} onChange={(event) => setNote(event.target.value)} aria-describedby="note-help" />
                <p className="hint" id="note-help" style={{ margin: 0 }}>Needed when you reject the change. Say what is wrong with it.</p>
                <div className="row">
                    <button type="button" className="button" disabled={busy} onClick={() => decide('accepted')}>Accept</button>
                    <button type="button" className="button ghost" disabled={busy || note.trim() === ''} onClick={() => decide('rejected')}>Reject</button>
                    {aside('Set aside')}
                </div>
                <p className="hint" style={{ margin: 0 }}>Molly saves your decision. It does not apply the change, commit it, or run the loop again.</p>
            </div>
        );
    }

    return (
        <div className="stack">
            {item.action === 'approve' && <p style={{ margin: 0 }}>Approving records that you accept the change. Molly does not commit it or open a pull request.</p>}
            {item.action === 'lock' && (
                <>
                    <label htmlFor="files">Files the implementation may change</label>
                    <textarea id="files" className="field" rows={4} value={files} onChange={(event) => setFiles(event.target.value)} aria-describedby="files-help" />
                    <p className="hint" id="files-help" style={{ margin: 0 }}>One path per line. Molly runs the test once before locking it, so this can take a minute.</p>
                </>
            )}
            {item.action === 'retry' && evidence.retry && (
                <p style={{ margin: 0 }}>{evidence.retry.limit === null ? 'The attempt limit could not be read. Check Readiness.' : `${evidence.retry.used} of ${evidence.retry.limit} attempts used.`}{evidence.retry.limit !== null && ! evidence.retry.allowed && ' Raise molly.max_attempts to try again.'}</p>
            )}
            <div className="row">
                {item.action === 'approve' && <button type="button" className="button" disabled={busy} onClick={() => send(item.url, { action: 'approve' })}>Approve</button>}
                {item.action === 'lock' && <button type="button" className="button" disabled={busy} onClick={() => send(item.url, { action: 'lock', files })}>{busy ? 'Running the test' : 'Lock the test'}</button>}
                {item.action === 'retry' && <button type="button" className="button" disabled={busy || ! evidence.retry?.allowed} onClick={() => send(item.url, { action: 'retry' })}>Retry</button>}
                {aside(item.kind === 'ticket' ? 'I have dealt with it' : 'Set aside')}
            </div>
            <Links links={evidence.links} />
        </div>
    );
}

function Links({ links }) {
    return links.length > 0 && <ul style={{ margin: 0, paddingLeft: 18 }}>{links.map((link) => <li key={link.href}><a href={link.href}>{link.label}</a></li>)}</ul>;
}

function Long({ text }) {
    const [all, setAll] = useState(false);
    const short = text.length > 700;

    return (
        <>
            <p className="request" style={{ margin: 0 }}>{short && ! all ? `${text.slice(0, 600).trimEnd()}…` : text}</p>
            {short && <button type="button" className="link-button" style={{ marginTop: 8 }} aria-expanded={all} onClick={() => setAll(! all)}>{all ? 'Show less' : 'Show everything'}</button>}
        </>
    );
}

/** A patch, one block for each file. */
function Diff({ text }) {
    const files = text.split(/^(?=diff --git )/m).filter((part) => part.startsWith('diff --git '));

    return files.map((part) => {
        const lines = part.trimEnd().split('\n');
        const start = lines.findIndex((line) => line.startsWith('@@'));
        const body = start < 0 ? lines.slice(1) : lines.slice(start);
        const name = / b\/(.+)$/.exec(lines[0])?.[1] ?? lines[0];
        const count = (sign) => body.filter((line) => line.startsWith(sign)).length;

        return (
            <details className="diff-file" key={name} open>
                <summary><span>{name}</span><span className="muted">+{count('+')} −{count('-')}</span></summary>
                <pre className="diff" tabIndex={0}><code>{body.map((line, index) => <span key={index} className={{ '+': 'add', '-': 'del', '@': 'hunk' }[line[0]] ?? ''}>{line || ' '}</span>)}</code></pre>
            </details>
        );
    });
}
