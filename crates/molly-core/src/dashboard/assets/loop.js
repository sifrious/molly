
let steps = [];
function esc(s) {
  return String(s ?? '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');
}
function renderArchSvg() {
  const el = document.getElementById('loop-arch-svg');
  const counts = {};
  steps.filter(s => s.enabled).forEach(s => { counts[s.hook] = (counts[s.hook]||0) + 1; });
  const boxes = [
    { label: 'Retrieval', hook: null, color: '#64748b' },
    { label: 'Before Impl', hook: 'before_implement', color: '#a78bfa' },
    { label: 'Implement', hook: 'during_implement', color: '#38bdf8' },
    { label: 'Verify', hook: 'after_verify', color: '#22c55e' },
    { label: 'Repair', hook: 'before_repair', color: '#f59e0b' },
    { label: 'Custom Stage', hook: 'custom_stage', color: '#ec4899' }
  ];
  const W = 940, H = 92, bw = 132, gap = 22;
  let svg = '<svg viewBox="0 0 ' + W + ' ' + H + '" width="' + W + '" height="' + H + '">';
  boxes.forEach((b, i) => {
    const x = 14 + i * (bw + gap), y = 16;
    const cnt = b.hook ? (counts[b.hook] || 0) : null;
    if (i < boxes.length - 1) svg += '<line x1="' + (x+bw) + '" y1="' + (y+28) + '" x2="' + (x+bw+gap) + '" y2="' + (y+28) + '" stroke="#475569" stroke-width="2"/>';
    svg += '<rect x="' + x + '" y="' + y + '" width="' + bw + '" height="56" rx="10" fill="#1c2430" stroke="' + b.color + '" stroke-width="2"/>';
    svg += '<text x="' + (x+bw/2) + '" y="' + (y+24) + '" text-anchor="middle" fill="#e6edf3" font-size="12" font-weight="700">' + b.label + '</text>';
    svg += '<text x="' + (x+bw/2) + '" y="' + (y+42) + '" text-anchor="middle" fill="' + (cnt ? b.color : '#8b949e') + '" font-size="11">' + (cnt === null ? 'Three-Graph' : cnt + ' active step(s)') + '</text>';
  });
  el.innerHTML = svg + '</svg>';
}
function renderSteps() {
  renderArchSvg();
  document.getElementById('steps-count').textContent = steps.length + ' step(s) configured';
  const el = document.getElementById('steps-list');
  if (!steps.length) { el.innerHTML = '<p class="muted">No custom steps yet. Add one above to customize Molly for your install, a specific project, or a file subset.</p>'; return; }
  el.innerHTML = '<table><thead><tr><th>Order</th><th>Step &amp; Instructions</th><th>Hook</th><th>Scope</th><th>Model</th><th>Actions</th></tr></thead><tbody>' +
    steps.map((s, idx) => '<tr style="' + (s.enabled ? '' : 'opacity:0.55') + '"><td><div class="row" style="gap:4px"><button class="btn btn-sm" onclick="moveStep(\'' + esc(s.id) + '\', -1)" ' + (idx===0?'disabled':'') + '>↑</button><button class="btn btn-sm" onclick="moveStep(\'' + esc(s.id) + '\', 1)" ' + (idx===steps.length-1?'disabled':'') + '>↓</button></div></td><td><strong>' + esc(s.name) + '</strong> ' + (s.enabled ? '<span class="badge pass">enabled</span>' : '<span class="badge neutral">disabled</span>') + '<div class="muted" style="font-size:12px;white-space:pre-wrap;margin-top:4px">' + esc(s.instructions) + '</div></td><td><span class="badge info">' + esc(s.hook) + '</span></td><td><span class="badge purple">' + esc(s.scope_kind) + '</span>' + (s.scope_value ? ' <code>' + esc(s.scope_value) + '</code>' : '') + '</td><td><code>' + esc(s.model || 'default') + '</code></td><td><div class="row" style="gap:6px"><button class="btn btn-sm" onclick="toggleStep(\'' + esc(s.id) + '\')">' + (s.enabled ? 'Disable' : 'Enable') + '</button><button class="btn btn-sm" onclick="editStep(\'' + esc(s.id) + '\')">Edit</button><button class="btn btn-sm btn-danger" onclick="deleteStep(\'' + esc(s.id) + '\')">Delete</button></div></td></tr>').join('') + '</tbody></table>';
}
async function loadSteps() {
  const r = await fetch('/api/loop/steps');
  const d = await r.json();
  steps = d.steps || [];
  renderSteps();
  await previewResolve();
}
async function previewResolve() {
  const r = await fetch('/api/loop/resolve', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ project: document.getElementById('prev-project').value.trim(), task_id: document.getElementById('prev-task').value.trim(), files: document.getElementById('prev-files').value.split(',').map(s=>s.trim()).filter(Boolean), is_repair: document.getElementById('prev-stage').value === 'true' }) });
  const d = await r.json();
  const matched = d.matched || [];
  document.getElementById('prev-out').innerHTML = matched.length
    ? '<div class="notice ok"><b>' + matched.length + '</b> step(s) matched: ' + matched.map(s=>'<span class="badge purple">' + esc(s.name) + '</span>').join(' ') + '</div><pre class="code mt-12">' + esc(d.rendered || '') + '</pre>'
    : '<div class="notice">No enabled custom steps match this project/file combination.</div>';
}
window.editStep = function(id) {
  const s = steps.find(x => x.id === id);
  if (!s) return;
  document.getElementById('form-title').textContent = 'Edit Custom Loop Step';
  document.getElementById('step-id').value = s.id;
  document.getElementById('step-name').value = s.name;
  document.getElementById('step-hook').value = s.hook;
  document.getElementById('step-scope-kind').value = s.scope_kind;
  document.getElementById('step-scope-value').value = s.scope_value || '';
  document.getElementById('step-model').value = s.model || '';
  document.getElementById('step-instructions').value = s.instructions;
  syncScopeInput();
};
window.toggleStep = async function(id) {
  const s = steps.find(x => x.id === id);
  if (!s) return;
  await fetch('/api/loop/steps/' + encodeURIComponent(id), { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ ...s, enabled: !s.enabled }) });
  await loadSteps();
};
window.moveStep = async function(id, dir) {
  const idx = steps.findIndex(x => x.id === id);
  if (idx < 0 || idx + dir < 0 || idx + dir >= steps.length) return;
  const a = steps[idx], b = steps[idx + dir];
  await fetch('/api/loop/steps/' + encodeURIComponent(a.id), { method: 'PUT', headers: {'Content-Type':'application/json'}, body: JSON.stringify({ ...a, order: idx + dir }) });
  await fetch('/api/loop/steps/' + encodeURIComponent(b.id), { method: 'PUT', headers: {'Content-Type':'application/json'}, body: JSON.stringify({ ...b, order: idx }) });
  await loadSteps();
};
window.deleteStep = async function(id) {
  await fetch('/api/loop/steps/' + encodeURIComponent(id), { method: 'DELETE' });
  await loadSteps();
};
function syncScopeInput() {
  const kind = document.getElementById('step-scope-kind').value;
  const inp = document.getElementById('step-scope-value');
  inp.disabled = (kind === 'install');
  if (kind === 'install') inp.value = '';
}
document.getElementById('step-scope-kind').addEventListener('change', syncScopeInput);
document.getElementById('step-reset').addEventListener('click', () => {
  document.getElementById('form-title').textContent = 'Add Custom Loop Step';
  document.getElementById('step-id').value = '';
  document.getElementById('step-name').value = '';
  document.getElementById('step-scope-value').value = '';
  document.getElementById('step-model').value = '';
  document.getElementById('step-instructions').value = '';
  syncScopeInput();
});
document.getElementById('step-save').addEventListener('click', async () => {
  const st = document.getElementById('step-status');
  const existingId = document.getElementById('step-id').value.trim();
  const payload = {
    name: document.getElementById('step-name').value.trim(),
    hook: document.getElementById('step-hook').value,
    scope_kind: document.getElementById('step-scope-kind').value,
    scope_value: document.getElementById('step-scope-value').value.trim(),
    model: document.getElementById('step-model').value.trim() || null,
    instructions: document.getElementById('step-instructions').value.trim(),
    enabled: true
  };
  const url = existingId ? ('/api/loop/steps/' + encodeURIComponent(existingId)) : '/api/loop/steps';
  const method = existingId ? 'PUT' : 'POST';
  const r = await fetch(url, { method, headers: {'Content-Type':'application/json'}, body: JSON.stringify(payload) });
  const d = await r.json();
  if (d.ok) {
    st.innerHTML = '<div class="notice ok">Step saved to <code>loop-steps.json</code>.</div>';
    document.getElementById('step-reset').click();
    await loadSteps();
  } else {
    st.innerHTML = '<div class="notice err">' + esc(d.error || 'Could not save step') + '</div>';
  }
});
document.getElementById('prev-run').addEventListener('click', previewResolve);
(async () => {
  try {
    const r = await fetch('/api/models');
    const d = await r.json();
    document.getElementById('local-models-list').innerHTML = (d.models||[]).map(m => '<option value="' + esc(m.name) + '">').join('');
  } catch (_) {}
  const params = new URLSearchParams(window.location.search);
  if (params.get('prefill')) {
    document.getElementById('step-name').value = 'Rule from Run Q&A';
    document.getElementById('step-instructions').value = params.get('prefill');
  }
  try { const el = document.getElementById('loop-steps-data'); if (el && el.textContent) { steps = JSON.parse(el.textContent) || []; renderSteps(); } } catch (_) {}
  syncScopeInput();
  await loadSteps();
})();
