
const run = JSON.parse(document.getElementById('run-data').textContent);
const runId = run.run_id;
const stages = run.stages || {};
const task = stages.task || {};
const retrieval = stages.retrieval || {};
const customSteps = stages.custom_steps || [];
const attempts = (stages.model && stages.model.attempts) || [];
const checks = stages.patch_and_verdict || [];

function esc(s) {
  return String(s ?? '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');
}
function formatDiff(diff) {
  if (!diff) return '<span class="muted">No diff recorded.</span>';
  return diff.split('\n').map(line => {
    const e = esc(line);
    if (line.startsWith('+') && !line.startsWith('+++')) return '<span class="diff-add">' + e + '</span>';
    if (line.startsWith('-') && !line.startsWith('---')) return '<span class="diff-del">' + e + '</span>';
    if (line.startsWith('@@')) return '<span class="diff-hunk">' + e + '</span>';
    return e + '\n';
  }).join('');
}
window.jumpToTurn = function(targetId) {
  const el = document.getElementById(targetId);
  if (!el) return;
  el.scrollIntoView({ behavior: 'smooth', block: 'center' });
  document.querySelectorAll('.turn.highlight').forEach(t => t.classList.remove('highlight'));
  el.classList.add('highlight');
  setTimeout(() => el.classList.remove('highlight'), 2200);
};
window.targetAskStep = function(stepKey) {
  document.getElementById('ask-step-select').value = stepKey;
  document.getElementById('ask-question').focus();
};

function renderPipeline() {
  const el = document.getElementById('pipeline-svg');
  const repairCount = Math.max(0, attempts.length - 1);
  const verdict = (run.result && run.result.verdict) || '—';
  const nodes = [
    { id: 'turn-system', label: 'Task & Scopes', sub: customSteps.length + ' custom step(s)', state: 'info' },
    { id: 'turn-retrieval', label: 'Retrieval', sub: (retrieval.items||[]).length + ' packed', state: 'info' },
    { id: 'turn-attempt-1', label: 'Implement', sub: attempts[0] ? ((attempts[0].request_ms||0) + ' ms') : 'pending', state: attempts[0] ? (attempts[0].error ? 'fail' : 'pass') : 'neutral' },
    { id: 'turn-verify-1', label: 'Verify', sub: checks[0] ? (checks[0].outcome||'—') : 'pending', state: checks[0] ? (checks[0].outcome === 'PASS' ? 'pass' : 'fail') : 'neutral' },
    { id: attempts.length > 1 ? ('turn-attempt-' + attempts.length) : 'turn-verify-1', label: 'Repair Loop', sub: repairCount ? (repairCount + ' retry') : '0 retries', state: repairCount ? 'warn' : 'neutral' },
    { id: 'turn-system', label: 'Conclude', sub: verdict, state: verdict === 'PASS' ? 'pass' : verdict === 'FAIL' ? 'fail' : 'warn' }
  ];
  const colors = { pass: '#22c55e', fail: '#ef4444', info: '#38bdf8', warn: '#f59e0b', neutral: '#475569' };
  const W = 980, H = 128, boxW = 136, boxH = 58, gap = 24;
  let svg = '<svg viewBox="0 0 ' + W + ' ' + H + '" width="' + W + '" height="' + H + '"><defs><marker id="arr" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse"><path d="M0 1L10 5L0 9z" fill="#64748b"/></marker></defs>';
  nodes.forEach((n, i) => {
    const x = 14 + i * (boxW + gap), y = 24;
    const c = colors[n.state] || colors.neutral;
    if (i < nodes.length - 1) svg += '<line x1="' + (x + boxW) + '" y1="' + (y + boxH/2) + '" x2="' + (x + boxW + gap - 4) + '" y2="' + (y + boxH/2) + '" stroke="#64748b" stroke-width="2" marker-end="url(#arr)"/>';
    svg += '<g style="cursor:pointer" onclick="jumpToTurn(\'' + n.id + '\')"><rect x="' + x + '" y="' + y + '" width="' + boxW + '" height="' + boxH + '" rx="10" fill="#1c2430" stroke="' + c + '" stroke-width="2"/><text x="' + (x + boxW/2) + '" y="' + (y + 24) + '" text-anchor="middle" fill="#e6edf3" font-size="12" font-weight="700">' + esc(n.label) + '</text><text x="' + (x + boxW/2) + '" y="' + (y + 43) + '" text-anchor="middle" fill="' + c + '" font-size="11">' + esc(n.sub) + '</text></g>';
  });
  if (repairCount > 0) {
    const xVerify = 14 + 3 * (boxW + gap) + boxW / 2;
    const xRepair = 14 + 4 * (boxW + gap) + boxW / 2;
    svg += '<path d="M ' + xRepair + ' 82 Q ' + ((xRepair+xVerify)/2) + ' 118 ' + xVerify + ' 84" fill="none" stroke="#f59e0b" stroke-width="1.8" stroke-dasharray="4 3" marker-end="url(#arr)"/>';
  }
  el.innerHTML = svg + '</svg>';
}

function renderWaterfall() {
  const el = document.getElementById('waterfall-svg');
  const bars = [];
  if (stages.warmup_ms) bars.push({ label: 'Warmup', ms: stages.warmup_ms, color: '#a78bfa' });
  attempts.forEach(a => {
    bars.push({ label: 'Attempt ' + a.attempt + ' (' + (a.stage || 'model') + ')', ms: a.request_ms || 0, color: a.error ? '#ef4444' : '#38bdf8' });
    const v = checks.find(c => c.attempt === a.attempt);
    if (v && Array.isArray(v.commands)) {
      v.commands.forEach((cmd, idx) => {
        bars.push({ label: 'Verify ' + a.attempt + ' cmd #' + (idx+1), ms: cmd.duration_ms || 0, color: cmd.exit_code === 0 ? '#22c55e' : '#ef4444' });
      });
    }
  });
  if (!bars.length) { el.innerHTML = '<p class="muted">No timing entries recorded.</p>'; return; }
  const total = Math.max(1, bars.reduce((s, b) => s + b.ms, 0));
  const H = bars.length * 26 + 14;
  let acc = 0, out = '';
  bars.forEach((b, i) => {
    const x = 155 + Math.round((acc / total) * 280);
    const w = Math.max(4, Math.round((b.ms / total) * 280));
    const y = 8 + i * 26;
    out += '<text x="0" y="' + (y + 13) + '" fill="#e6edf3" font-size="11">' + esc(b.label) + '</text>';
    out += '<rect x="' + x + '" y="' + (y + 2) + '" width="' + w + '" height="14" rx="3" fill="' + b.color + '"><title>' + esc(b.label) + ': ' + b.ms + ' ms</title></rect>';
    out += '<text x="' + (x + w + 6) + '" y="' + (y + 13) + '" fill="#8b949e" font-size="11">' + b.ms + ' ms</text>';
    acc += b.ms;
  });
  el.innerHTML = '<svg viewBox="0 0 520 ' + H + '" width="520" height="' + H + '">' + out + '</svg>';
}

function renderAttemptMetrics() {
  const el = document.getElementById('attempt-metrics-svg');
  if (!attempts.length) { el.innerHTML = '<p class="muted">No model attempts recorded.</p>'; return; }
  const maxTok = Math.max(1, ...attempts.map(a => (a.prompt_tokens||0) + (a.completion_tokens||0)));
  const H = attempts.length * 32 + 22;
  let out = '';
  attempts.forEach((a, i) => {
    const p = a.prompt_tokens || 0, c = a.completion_tokens || 0;
    const pw = Math.round((p / maxTok) * 240), cw = Math.round((c / maxTok) * 240);
    const y = 18 + i * 32;
    const v = checks.find(x => x.attempt === a.attempt);
    const add = v && v.diff_stats ? v.diff_stats.added : 0;
    const rem = v && v.diff_stats ? v.diff_stats.removed : 0;
    out += '<text x="0" y="' + (y + 13) + '" fill="#e6edf3" font-size="11">Attempt ' + a.attempt + '</text>';
    out += '<rect x="80" y="' + (y + 2) + '" width="' + pw + '" height="14" rx="2" fill="#38bdf8"><title>' + p + ' prompt</title></rect>';
    out += '<rect x="' + (80 + pw) + '" y="' + (y + 2) + '" width="' + cw + '" height="14" rx="2" fill="#22c55e"><title>' + c + ' completion</title></rect>';
    out += '<text x="' + (86 + pw + cw) + '" y="' + (y + 13) + '" fill="#8b949e" font-size="11">' + p + '+' + c + ' tok · +' + add + '/-' + rem + '</text>';
  });
  el.innerHTML = '<svg viewBox="0 0 520 ' + H + '" width="520" height="' + H + '"><text x="80" y="10" fill="#38bdf8" font-size="10">Prompt</text><text x="140" y="10" fill="#22c55e" font-size="10">Completion</text>' + out + '</svg>';
}

function renderConversation() {
  const el = document.getElementById('conversation-thread');
  const stepSel = document.getElementById('ask-step-select');
  stepSel.innerHTML = '<option value="run">Entire Run</option><option value="retrieval">Retrieval Pack</option>';
  let html = '';

  const customHtml = customSteps.length
    ? customSteps.map(s => '<div class="notice mt-12"><span class="badge purple">' + esc(s.scope_kind) + (s.scope_value ? ':' + esc(s.scope_value) : '') + '</span> <span class="badge info">' + esc(s.hook) + '</span> <b>' + esc(s.name) + '</b><div class="muted" style="margin-top:4px;white-space:pre-wrap">' + esc(s.instructions) + '</div></div>').join('')
    : '<p class="muted" style="margin:6px 0 0">No scoped custom loop steps matched this run. <a href="/loop">Add install/project/subset steps in Loop Studio</a></p>';

  html += '<article class="turn role-system" id="turn-system" data-kind="input"><div class="turn-head"><div class="turn-role"><span class="role-dot"></span><span>SYSTEM · Task &amp; Scoped Loop Instructions</span></div><div class="row"><span class="badge neutral">' + esc(task.workflow || 'workflow') + '</span><button class="btn btn-sm" onclick="targetAskStep(\'run\')">Ask about run</button></div></div><div class="turn-body"><p style="margin:0 0 8px">' + esc(task.description || '') + '</p><div class="muted" style="font-size:12px">Authorized: <code>' + esc((task.authorized_files||[]).join(', ')) + '</code> · Protected: <code>' + esc((task.protected||[]).join(', ')) + '</code></div><div class="mt-12"><strong style="font-size:12px">Matched Custom Loop Steps (' + customSteps.length + ')</strong>' + customHtml + '</div></div></article>';

  const items = retrieval.items || [];
  const retTable = items.length
    ? '<table><thead><tr><th>Path</th><th>Reason</th><th>Size</th></tr></thead><tbody>' + items.map(i => '<tr><td><code>' + esc(i.path) + '</code></td><td>' + esc(i.reason) + '</td><td class="muted">' + i.bytes + ' B</td></tr>').join('') + '</tbody></table>'
    : '<p class="muted">No retrieval pack items recorded.</p>';
  html += '<article class="turn role-user" id="turn-retrieval" data-kind="input"><div class="turn-head"><div class="turn-role"><span class="role-dot"></span><span>RETRIEVAL · Context Pack (' + items.length + ' items)</span></div><div class="row"><span class="badge info">' + esc(retrieval.strategy || 'lexical') + '</span><button class="btn btn-sm" onclick="targetAskStep(\'retrieval\')">Ask about retrieval</button></div></div><div class="turn-body">' + retTable + '</div></article>';

  attempts.forEach(a => {
    stepSel.innerHTML += '<option value="attempt-' + a.attempt + '">Attempt ' + a.attempt + ' · ' + esc(a.stage || 'implement') + '</option>';
    const promptText = a.prompt && a.prompt.length
      ? esc(a.prompt)
      : 'Legacy run receipt: prompt text was not stored in this journal (prompt_sha256: ' + esc(a.prompt_sha256 || 'n/a') + '). New runs automatically record the full redacted prompt here.';

    html += '<article class="turn role-user" id="turn-attempt-' + a.attempt + '" data-kind="input"><div class="turn-head"><div class="turn-role"><span class="role-dot"></span><span>USER / INPUT · Attempt ' + a.attempt + ' (' + esc(a.stage || 'implement') + ')</span></div><div class="row"><span class="badge info">' + (a.prompt_tokens || 0) + ' prompt tok</span><button class="btn btn-sm" onclick="targetAskStep(\'attempt-' + a.attempt + '\')">Ask about step</button></div></div><div class="turn-body"><details ' + (a.prompt ? 'open' : '') + '><summary style="cursor:pointer;font-size:12px;color:var(--muted);margin-bottom:8px">Prompt sent to ' + esc(a.model || 'local model') + '</summary><pre class="code">' + promptText + '</pre></details></div></article>';

    html += '<article class="turn role-assistant" id="turn-output-' + a.attempt + '" data-kind="output"><div class="turn-head"><div class="turn-role"><span class="role-dot"></span><span>ASSISTANT / OUTPUT · ' + esc(a.model || 'local model') + ' (Attempt ' + a.attempt + ')</span></div><div class="row"><span class="badge warn">' + (a.completion_tokens || 0) + ' tok · ' + (a.request_ms || 0) + ' ms</span>' + (a.error ? '<span class="badge fail">' + esc(a.error) + '</span>' : '') + '<button class="btn btn-sm" onclick="targetAskStep(\'attempt-' + a.attempt + '\')">Ask about output</button></div></div><div class="turn-body"><pre class="code">' + esc(a.response || '(empty response)') + '</pre></div></article>';

    const v = checks.find(c => c.attempt === a.attempt);
    if (v) {
      stepSel.innerHTML += '<option value="verify-' + a.attempt + '">Verify Attempt ' + a.attempt + ' (' + esc(v.outcome || '—') + ')</option>';
      const vCls = v.outcome === 'PASS' ? 'pass' : 'fail';
      const blockers = (v.blockers || []).length ? '<div class="notice err mt-12"><strong>Blockers:</strong> ' + esc(v.blockers.join(' · ')) + '</div>' : '';
      const cmds = (v.commands || []).map(c => '<tr><td><code>' + esc(c.cmd) + '</code></td><td><span class="badge ' + (c.exit_code===0?'pass':'fail') + '">exit ' + c.exit_code + '</span></td><td class="muted">' + (c.duration_ms||0) + ' ms</td></tr>').join('');
      html += '<article class="turn role-verifier" id="turn-verify-' + a.attempt + '" data-kind="verifier"><div class="turn-head"><div class="turn-role"><span class="role-dot"></span><span>VERIFIER / TOOL · Independent Check (Attempt ' + a.attempt + ')</span></div><div class="row"><span class="badge ' + vCls + '">' + esc(v.outcome || '—') + '</span><button class="btn btn-sm" onclick="targetAskStep(\'verify-' + a.attempt + '\')">Ask about verify</button></div></div><div class="turn-body">' + blockers + (cmds ? '<table class="mt-12"><thead><tr><th>Command</th><th>Exit</th><th>Duration</th></tr></thead><tbody>' + cmds + '</tbody></table>' : '') + '<div class="mt-12"><strong style="font-size:12px">Patch Diff (+' + ((v.diff_stats&&v.diff_stats.added)||0) + ' / -' + ((v.diff_stats&&v.diff_stats.removed)||0) + ')</strong><pre class="code mt-12">' + formatDiff(v.diff) + '</pre></div></div></article>';
    }
  });
  el.innerHTML = html;
}

renderPipeline(); renderWaterfall(); renderAttemptMetrics(); renderConversation();

document.querySelectorAll('#turn-filters .chip').forEach(btn => {
  btn.addEventListener('click', () => {
    document.querySelectorAll('#turn-filters .chip').forEach(b => b.classList.remove('active'));
    btn.classList.add('active');
    const f = btn.dataset.filter;
    document.querySelectorAll('#conversation-thread .turn').forEach(t => {
      t.style.display = (f === 'all' || t.dataset.kind === f) ? '' : 'none';
    });
  });
});

function syncAskProvider() {
  const provider = document.getElementById('ask-provider').value;
  const isExternal = provider === 'openai_compat';
  document.getElementById('custom-model-fields').style.display = isExternal ? 'grid' : 'none';
  const ollamaField = document.getElementById('ollama-model-field');
  if (ollamaField) ollamaField.style.display = isExternal ? 'none' : 'block';
}
async function initAskPanel() {
  syncAskProvider();
  const modelSel = document.getElementById('ask-model');
  try {
    const res = await fetch('/api/models');
    const data = await res.json();
    const raw = (data.models || []).filter(m => m && m.name);
    const chatModels = raw.filter(m => !m.is_embedding).map(m => m.name);
    const list = chatModels.length ? chatModels : (raw.length ? raw.map(m => m.name) : ['qwen3-vl:2b-instruct']);
    modelSel.innerHTML = list.map(m => '<option value="' + esc(m) + '">' + esc(m) + '</option>').join('');
    const customInp = document.getElementById('ask-model-custom');
    if (customInp && !customInp.value) customInp.placeholder = list[0] + ' (or external model)';
  } catch (_) {
    modelSel.innerHTML = '<option value="qwen3-vl:2b-instruct">qwen3-vl:2b-instruct</option>';
  }
  await loadQa();
}
function renderQa(turns) {
  const el = document.getElementById('qa-thread');
  if (!turns || !turns.length) { el.innerHTML = '<p class="muted" style="font-size:12px">No questions asked about this run yet.</p>'; return; }
  el.innerHTML = turns.slice().reverse().map(t => '<div class="qa-item"><div class="space-between" style="margin-bottom:4px"><span class="badge info">' + esc(t.step_label) + '</span><span class="muted" style="font-size:11px">' + esc(t.model) + ' · ' + t.latency_ms + ' ms</span></div><div class="qa-q">Q: ' + esc(t.question) + '</div>' + (t.error ? '<div class="notice err">' + esc(t.error) + '</div>' : '<div class="qa-a">' + esc(t.answer) + '</div>') + '<div class="mt-12"><a class="btn btn-sm" href="/loop?prefill=' + encodeURIComponent(t.answer || t.question) + '">Turn into Custom Step</a></div></div>').join('');
}
async function loadQa() {
  try { const r = await fetch('/api/runs/' + encodeURIComponent(runId) + '/qa'); const d = await r.json(); renderQa(d.turns || []); } catch (_) {}
}
document.getElementById('ask-provider').addEventListener('change', syncAskProvider);
document.querySelectorAll('.quick-q').forEach(btn => {
  btn.addEventListener('click', () => { document.getElementById('ask-question').value = btn.textContent; });
});
document.getElementById('ask-submit').addEventListener('click', async () => {
  const question = document.getElementById('ask-question').value.trim();
  const statusEl = document.getElementById('ask-status');
  if (!question) { statusEl.innerHTML = '<div class="notice err">Enter a question first.</div>'; return; }
  const provider = document.getElementById('ask-provider').value;
  const localDefault = (document.getElementById('ask-model').value || 'qwen3-vl:2b-instruct').trim();
  const model = provider === 'openai_compat'
    ? (document.getElementById('ask-model-custom').value.trim() || localDefault)
    : localDefault;
  const payload = {
    step_key: document.getElementById('ask-step-select').value,
    provider, model,
    endpoint: document.getElementById('ask-endpoint').value.trim(),
    api_key_env: document.getElementById('ask-key-env').value.trim(),
    question
  };
  statusEl.innerHTML = '<div class="notice">Asking ' + esc(model) + '…</div>';
  try {
    const r = await fetch('/api/runs/' + encodeURIComponent(runId) + '/ask', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(payload) });
    const d = await r.json();
    if (d.turns) renderQa(d.turns);
    statusEl.innerHTML = d.ok
      ? '<div class="notice ok">Answer saved to run Q&amp;A thread.</div>'
      : '<div class="notice err">' + esc((d.turn && d.turn.error) || d.error || 'Model request failed') + '</div>';
    document.getElementById('ask-question').value = '';
  } catch (err) {
    statusEl.innerHTML = '<div class="notice err">Request error: ' + esc(err.message) + '</div>';
  }
});
initAskPanel();
