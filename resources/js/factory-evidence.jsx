import { Plate } from './ui';
import { Digest } from './factory';

const words = (text) => String(text).replaceAll('_', ' ');
const shown = (value) => (value === null || value === undefined || value === '' ? 'Unknown' : String(value));

function Status({ status, was }) {
    return (
        <span className={`chip evidence-${status}`}>
            {words(status)}{was ? <span className="sr">, </span> : null}{was ? ` (was ${words(was)})` : ''}
        </span>
    );
}

/** The twelve steps of the loop as the stored records left them. Nothing here is a progress estimate. */
export function LoopSteps({ loop }) {
    return (
        <section aria-labelledby="loop-steps">
            <div className="group-head"><h2 className="label" id="loop-steps">Loop steps</h2><span className="muted">{loop.steps.filter((step) => step.state !== 'not_executed').length} of 12 have a record</span></div>
            <p className="soft">{loop.note}</p>
            {loop.messages.map((message) => <p key={message} className="notice" role="status">{message}</p>)}
            <div className="table-wrap">
                <table className="ledger">
                    <thead><tr><th scope="col">Step</th><th scope="col">Part</th><th scope="col">State</th><th scope="col">Why</th></tr></thead>
                    <tbody>
                        {loop.steps.map((step, index) => (
                            <tr key={step.step}>
                                <td className="key">{index + 1}. {words(step.step)}</td>
                                <td>{step.group}</td>
                                <td><Status status={step.state} /></td>
                                <td>{step.reason && <code>{step.reason}</code>}{step.detail && <small className="soft block detail-text">{step.detail}</small>}</td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
            <div className="columns">
                <Plate title="What the facilitator says next">
                    {loop.next === null && <p className="muted">{loop.decision === 'stale' ? 'The stored answer is for other loop records, so it is not shown.' : 'No facilitator answer is stored for this run.'}</p>}
                    {loop.next && (
                        <ul className="records">
                            <li><span className="name">Action</span><span className="value">{words(loop.next.action)}</span></li>
                            <li><span className="name">Step</span><span className="value">{loop.next.step ? words(loop.next.step) : 'None'}</span></li>
                            <li><span className="name">Reason</span><span className="value">{loop.next.why ? <code>{loop.next.why}</code> : 'None'}</span>{loop.next.known && <span className="more-text">{loop.next.known}</span>}</li>
                            <li><span className="name">May change code</span><span className="value">{loop.mayAct === null ? 'Unknown' : loop.mayAct ? 'Yes' : 'No'}</span></li>
                            {loop.next.missing.map((missing) => (
                                <li key={missing.field}><span className="name">Missing</span><span className="value">{missing.field}</span><span className="more-text">{missing.why}{missing.needs_person ? ' A person has to supply it.' : ''}</span></li>
                            ))}
                        </ul>
                    )}
                    {loop.closed && <p className="soft">A person closed the run: {shown(loop.closed.reason)}</p>}
                </Plate>
                <Plate title="Open questions" right={<span>{loop.openQuestions.length}</span>}>
                    {loop.openQuestions.length === 0 && <p className="muted">No question is open in the stored records.</p>}
                    <ul className="records">
                        {loop.openQuestions.map((question) => (
                            <li key={question.id}>
                                <span className="name">{shown(question.owner)}</span>
                                <span className="value">{question.affectsPlan ? 'Affects the plan' : 'Does not affect the plan'}</span>
                                <span className="more-text">{shown(question.text)}</span>
                            </li>
                        ))}
                    </ul>
                </Plate>
            </div>
        </section>
    );
}

export function Evidence({ evidence }) {
    const { tarpit, complexity, retrieval, tests } = evidence;
    const counted = Object.entries(tarpit.counts).map(([status, count]) => `${count} ${words(status)}`).join(', ');

    return (
        <>
            <section aria-labelledby="tarpit">
                <div className="group-head"><h2 className="label" id="tarpit">Tarpit review</h2><span className="muted">All seven checks: {counted}</span></div>
                <div className="table-wrap">
                    <table className="ledger">
                        <thead><tr><th scope="col">Check</th><th scope="col">Status</th><th scope="col">Evidence</th></tr></thead>
                        <tbody>
                            {tarpit.checks.map((check) => (
                                <tr key={check.code}>
                                    <th scope="row" className="key">{check.code}. {check.label}</th>
                                    <td><Status status={check.status} was={check.was} /></td>
                                    <td className="detail-text">{check.evidence ?? 'No evidence recorded.'}</td>
                                </tr>
                            ))}
                        </tbody>
                    </table>
                </div>
                <p className="muted">{tarpit.limitation}</p>
                {tarpit.findings.length === 0 && <p className="muted">No finding is recorded. Missing review evidence does not count as a clean review.</p>}
                <ul className="records">
                    {tarpit.findings.map((finding, index) => (
                        <li key={index}>
                            <span className="name">{finding.code} {finding.path}:{finding.line}</span>
                            <span className="value">{finding.severity} / {finding.classification}</span>
                            <span className="more-text">{finding.problem} Suggested change: {finding.recommendation}</span>
                        </li>
                    ))}
                </ul>
            </section>

            <section aria-labelledby="clever">
                <div className="group-head"><h2 className="label" id="clever">Clever measurements</h2><span className="muted">Before: {words(complexity.before.status)}. After: {words(complexity.after.status)}.</span></div>
                {[complexity.before, complexity.after].map((side, index) => side.reason && <p key={index} className="soft">{index === 0 ? 'Before' : 'After'}: {words(side.reason)}</p>)}
                {complexity.probes.length === 0 && <p className="muted">No Clever measurement is on record. Nothing is known about the complexity before or after the change.</p>}
                {complexity.probes.map((probe) => (
                    <div key={probe.key} className="table-wrap factory-probe">
                        <table className="ledger">
                            <caption>{probe.name}: before {words(probe.before)}, after {words(probe.after)}</caption>
                            <thead><tr><th scope="col">Measurement</th><th scope="col">Before</th><th scope="col">After</th><th scope="col">Change</th><th scope="col">Unit</th></tr></thead>
                            <tbody>
                                {probe.rows.length === 0 && <tr><td colSpan={5} className="muted">No number or text was measured.</td></tr>}
                                {probe.rows.map((row) => (
                                    <tr key={row.metric}>
                                        <th scope="row">{words(row.metric)}</th>
                                        <td>{row.before === null ? 'Not measured' : String(row.before)}</td>
                                        <td>{row.after === null ? 'Not measured' : String(row.after)}</td>
                                        <td>{row.change === null ? 'Unknown' : row.change > 0 ? `+${row.change}` : String(row.change)}</td>
                                        <td>{row.unit ?? 'Not recorded'}</td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                        {probe.skipped.map((reason) => <p key={reason} className="soft">Skipped: {reason}</p>)}
                        {probe.limitations.length > 0 && <ul className="factory-links">{probe.limitations.map((limit) => <li key={limit}>{limit}</li>)}</ul>}
                    </div>
                ))}
                <p className="muted">{complexity.limitation}</p>
            </section>

            <section aria-labelledby="retrieval">
                <div className="group-head"><h2 className="label" id="retrieval">Framework documents and graph retrieval</h2><Status status={retrieval.status} /></div>
                {retrieval.reason && <p className="soft">{retrieval.reason}</p>}
                {retrieval.pack && <p className="muted">Pack <code>{shown(retrieval.pack.file)}</code> <Digest value={retrieval.pack.sha256} /> at revision <Digest value={retrieval.pack.revision} />. {retrieval.selectedCount} items.</p>}
                {retrieval.framework && (
                    <div className="columns">
                        <Plate title="Framework documents">
                            <ul className="records">
                                <li><span className="name">Source</span><span className="value"><Status status={retrieval.framework.status} /></span></li>
                                <li><span className="name">Package version in composer.lock</span><span className="value">{shown(retrieval.framework.packageVersion)}</span></li>
                                <li><span className="name">Documents revision</span><span className="value"><Digest value={retrieval.framework.docsRevision} /></span></li>
                                <li><span className="name">Version match</span><span className="value">{shown(retrieval.framework.compatibility)}</span></li>
                                <li><span className="name">Documents selected</span><span className="value">{retrieval.framework.documents.length}</span></li>
                                <li><span className="name">Documents missing</span><span className="value">{retrieval.framework.missing.length}</span></li>
                            </ul>
                            {retrieval.framework.documents.length === 0 && <p className="notice" role="status">No framework document is in the pack.</p>}
                        </Plate>
                        <Plate title="Retrieval budget">
                            {retrieval.budget === null ? <p className="muted">The pack records no budget.</p> : (
                                <ul className="records">
                                    <li><span className="name">Limit</span><span className="value">{shown(retrieval.budget.maxTokens)} tokens</span></li>
                                    <li><span className="name">Estimated</span><span className="value">{shown(retrieval.budget.estimatedTokens)} tokens</span><span className="more-text">Estimator: {shown(retrieval.budget.estimator)}</span></li>
                                    <li><span className="name">Counted by the provider</span><span className="value">{retrieval.budget.providerTokens === null ? 'Unknown' : `${retrieval.budget.providerTokens} tokens`}</span></li>
                                </ul>
                            )}
                        </Plate>
                    </div>
                )}
                {retrieval.graphs.length > 0 && (
                    <div className="table-wrap">
                        <table className="ledger">
                            <thead><tr><th scope="col">Graph</th><th scope="col">Source</th><th scope="col">Selected</th><th scope="col">Missing</th><th scope="col">Manifest</th></tr></thead>
                            <tbody>
                                {retrieval.graphs.map((graph) => (
                                    <tr key={graph.name}>
                                        <th scope="row">{graph.name}{graph.namespace === 'registered' ? ' (registered resource)' : ''}</th>
                                        <td><Status status={graph.status} /></td>
                                        <td>{graph.selected}</td>
                                        <td>{graph.missing}</td>
                                        <td><Digest value={graph.digest} /></td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                )}
                {retrieval.blockers.map((blocker, index) => <p key={index} className="notice" role="status"><strong>{blocker.code}</strong> {blocker.message}</p>)}
                {retrieval.missing.length > 0 && (
                    <details open>
                        <summary>{retrieval.missing.length} left out</summary>
                        <ul className="records">
                            {retrieval.missing.map((missing, index) => (
                                <li key={index}><span className="name">{shown(missing.referent ?? missing.id)}</span><span className="value">{shown(missing.namespace)}</span><span className="more-text">{shown(missing.reason)}</span></li>
                            ))}
                        </ul>
                    </details>
                )}
                {retrieval.selected.length > 0 && (
                    <details>
                        <summary>{retrieval.selectedCount} selected{retrieval.selectedCount > retrieval.selected.length ? `, the first ${retrieval.selected.length} listed` : ''}</summary>
                        <div className="table-wrap">
                            <table className="ledger">
                                <thead><tr><th scope="col">Graph</th><th scope="col">Kind</th><th scope="col">Source</th><th scope="col">Digest</th><th scope="col">Revision</th><th scope="col">Why</th></tr></thead>
                                <tbody>
                                    {retrieval.selected.map((item, index) => (
                                        <tr key={index}>
                                            <td>{shown(item.namespace)}</td><td>{shown(item.kind)}{item.mandatory ? ' (mandatory)' : ''}</td><td>{shown(item.source ?? item.id)}</td>
                                            <td><Digest value={item.sha256} /></td><td><Digest value={item.revision} /></td><td>{shown(item.reason)}</td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        </div>
                    </details>
                )}
                {retrieval.status === 'frozen' && <p className="muted">Reusable structures named in the pack: {retrieval.reusable.length === 0 ? 'none.' : retrieval.reusable.map((item) => shown(item.source ?? item.id)).join(', ')}</p>}
            </section>

            <section aria-labelledby="tests">
                <div className="group-head"><h2 className="label" id="tests">Locked test and verification</h2><Status status={tests.green.status} was={tests.green.was} /></div>
                <div className="columns">
                    <Plate title="RED and GREEN">
                        <ul className="records">
                            <li><span className="name">Locked RED test</span><span className="value">{words(tests.red.status)}</span><span className="more-text">{tests.red.classification ? `${words(tests.red.classification)}. ` : ''}{tests.red.reason ?? ''}</span></li>
                            <li><span className="name">Locked by</span><span className="value">{tests.lock ? shown(tests.lock.approvedBy) : 'Nobody on record'}</span></li>
                            {tests.green.commands.length === 0 && <li><span className="name">GREEN command</span><span className="value">Not recorded</span></li>}
                            {tests.green.commands.map((command, index) => (
                                <li key={index}>
                                    <span className="name">GREEN command</span>
                                    <span className="value">{command.ran ? (command.exitStatus === null ? 'Exit status unknown' : `Exit ${command.exitStatus}`) : 'Did not run'}</span>
                                    <span className="more-text"><code>{shown(command.command)}</code></span>
                                </li>
                            ))}
                            {Object.entries(tests.green.counts).map(([name, count]) => <li key={name}><span className="name">{name}</span><span className="value">{String(count)}</span></li>)}
                        </ul>
                        {tests.green.blockers.map((blocker) => <p key={blocker} className="problem">{blocker}</p>)}
                        {tests.green.uncertainty.map((note) => <p key={note} className="soft">{note}</p>)}
                    </Plate>
                    <Plate title="Protected files and what applies">
                        {tests.protected.length === 0 && <p className="muted">No protected file is on record.</p>}
                        <ul className="records">
                            {tests.protected.map((file) => <li key={file.path}><span className="name">{shown(file.path)}</span><span className="value"><Digest value={file.digest} /></span></li>)}
                            {evidence.applicability.map((check) => (
                                <li key={check.check}><span className="name">{check.check}</span><span className="value">{words(check.applies)}</span><span className="more-text">{words(check.state)}</span></li>
                            ))}
                        </ul>
                        {evidence.applicability.length === 0 && <p className="muted">No record says which checks apply to this run.</p>}
                    </Plate>
                </div>
            </section>
        </>
    );
}
