
let graphData = { nodes: [], edges: [], namespaces: {}, symbol_kinds: {} };
let activeNs = 'all';
let zoom = 1;
function esc(s) {
  return String(s ?? '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');
}
function applyGraphData(data) {
  graphData = data || { nodes: [], edges: [], namespaces: {}, symbol_kinds: {} };
  const ns = graphData.namespaces || {};
  const fwN = (ns.framework && ns.framework.nodes) || 0;
  const fwE = (ns.framework && ns.framework.edges) || 0;
  const appN = (ns.application && ns.application.nodes) || 0;
  const appE = (ns.application && ns.application.edges) || 0;
  const wkN = (ns.work && ns.work.nodes) || 0;
  const wkE = (ns.work && ns.work.edges) || 0;
  document.getElementById('ns-fw-nodes').textContent = fwN;
  document.getElementById('ns-fw-edges').textContent = fwN ? (fwE + ' edges') : '0 indexed · click Index Framework Docs below';
  document.getElementById('ns-app-nodes').textContent = appN;
  document.getElementById('ns-app-edges').textContent = appN ? (appE + ' dependency edges') : '0 indexed · click Index Application Code below';
  document.getElementById('ns-work-nodes').textContent = wkN;
  document.getElementById('ns-work-edges').textContent = wkN ? (wkE + ' work edges') : '0 indexed · click Index Work / Runs Graph below';
  const kinds = graphData.symbol_kinds || {};
  const breakdown = Object.entries(kinds).sort((a,b)=>b[1]-a[1]).map(([k,v]) =>
    '<div class="space-between" style="padding:4px 0;border-bottom:1px solid var(--border)"><code>' + esc(k) + '</code><span class="badge neutral">' + v + '</span></div>'
  ).join('');
  document.getElementById('symbol-breakdown').innerHTML = breakdown || '<p class="muted">No nodes indexed yet.</p>';
  renderGraph();
  const edgeIds = new Set();
  (graphData.edges || []).forEach(e => { edgeIds.add(e.from); edgeIds.add(e.to); });
  const hasFile = n => (n.metadata && (n.metadata.file_path || n.metadata.path)) || n.type === 'file';
  const firstCode = (graphData.nodes || []).find(n => edgeIds.has(n.id) && hasFile(n))
    || (graphData.nodes || []).find(n => edgeIds.has(n.id))
    || (graphData.nodes || []).find(hasFile)
    || (graphData.nodes || [])[0];
  if (firstCode) inspectNode(firstCode.id);
}
async function loadGraph() {
  try {
    const r = await fetch('/api/graph/overview');
    applyGraphData(await r.json());
  } catch (err) {
    document.getElementById('graph-canvas').innerHTML = '<div class="notice err" style="margin:16px">Could not load graph overview: ' + esc(err.message) + '</div>';
  }
}
function renderGraph() {
  const el = document.getElementById('graph-canvas');
  const q = (document.getElementById('graph-search').value || '').toLowerCase();
  const nodes = (graphData.nodes || []).filter(n => {
    const matchNs = activeNs === 'all' || n.graph_namespace === activeNs;
    const matchQ = !q || (n.label||'').toLowerCase().includes(q) || (n.type||'').toLowerCase().includes(q) || JSON.stringify(n.metadata||{}).toLowerCase().includes(q);
    return matchNs && matchQ;
  });
  if (!nodes.length) {
    el.innerHTML = '<div style="padding:32px;text-align:center" class="muted">' + esc(graphData.hint || 'No matching nodes. Click "Index Workspace Code" above to populate the application code graph.') + '</div>';
    return;
  }
  const cols = { framework: [], types: [], functions: [], files: [], work: [] };
  nodes.forEach(n => {
    if (n.graph_namespace === 'framework') cols.framework.push(n);
    else if (n.graph_namespace === 'work') cols.work.push(n);
    else if (['struct','enum','trait','class','interface','controller','model','route','framework_seam'].includes(n.type)) cols.types.push(n);
    else if (['function','method'].includes(n.type)) cols.functions.push(n);
    else cols.files.push(n);
  });
  const colOrder = [
    { key: 'framework', title: 'Framework Docs', color: '#a78bfa' },
    { key: 'files', title: 'Source Files', color: '#64748b' },
    { key: 'types', title: 'Types / Seams', color: '#38bdf8' },
    { key: 'functions', title: 'Functions / Methods', color: '#22c55e' },
    { key: 'work', title: 'Work / Blockers', color: '#f59e0b' }
  ].filter(c => cols[c.key].length > 0);
  const colW = 210, rowH = 44, padX = 20, padY = 44;
  const maxRows = Math.max(1, ...colOrder.map(c => cols[c.key].length));
  const W = Math.max(720, colOrder.length * colW + padX * 2);
  const H = Math.max(400, maxRows * rowH + padY + 24);
  const pos = {};
  let nodesSvg = '', headersSvg = '', edgesSvg = '';
  colOrder.forEach((c, ci) => {
    const x = padX + ci * colW;
    headersSvg += '<text x="' + (x + 8) + '" y="24" fill="' + c.color + '" font-size="12" font-weight="700">' + esc(c.title) + ' (' + cols[c.key].length + ')</text>';
    cols[c.key].forEach((n, ri) => {
      const y = padY + ri * rowH;
      pos[n.id] = { x: x + 90, y: y + 16, left: x, right: x + 180 };
      nodesSvg += '<g style="cursor:pointer" data-node-id="' + esc(n.id) + '" onclick="inspectNode(\'' + esc(n.id) + '\')"><rect x="' + x + '" y="' + y + '" width="180" height="32" rx="7" fill="#151b23" stroke="' + c.color + '" stroke-width="1.5"/><text x="' + (x + 8) + '" y="' + (y + 14) + '" fill="#e6edf3" font-size="11" font-weight="600">' + esc(String(n.label||'').slice(0,22)) + '</text><text x="' + (x + 8) + '" y="' + (y + 26) + '" fill="#8b949e" font-size="9">' + esc(n.type) + '</text></g>';
    });
  });
  (graphData.edges || []).forEach(e => {
    const a = pos[e.from], b = pos[e.to];
    if (!a || !b) return;
    const x1 = a.x < b.x ? a.right : a.left;
    const x2 = a.x < b.x ? b.left : b.right;
    const mx = (x1 + x2) / 2;
    const color = e.relation === 'blocked_by' ? '#ef4444' : e.relation === 'calls' ? '#22c55e' : '#38bdf8';
    edgesSvg += '<path d="M ' + x1 + ' ' + a.y + ' C ' + mx + ' ' + a.y + ', ' + mx + ' ' + b.y + ', ' + x2 + ' ' + b.y + '" fill="none" stroke="' + color + '" stroke-opacity="0.38" stroke-width="1.3"><title>' + esc(e.relation) + '</title></path>';
  });
  el.innerHTML = '<svg viewBox="0 0 ' + W + ' ' + H + '" width="' + Math.round(W * zoom) + '" height="' + Math.round(H * zoom) + '">' + headersSvg + edgesSvg + nodesSvg + '</svg>';
}
window.inspectNode = function(id) {
  const n = (graphData.nodes || []).find(x => x.id === id);
  if (!n) return;
  const outEdges = (graphData.edges || []).filter(e => e.from === id);
  const inEdges = (graphData.edges || []).filter(e => e.to === id);
  const labelOf = nid => ((graphData.nodes || []).find(x => x.id === nid) || {}).label || nid;
  const meta = n.metadata || {};
  const filePath = meta.file_path || meta.path || meta.url_or_path || (n.type === 'file' ? n.label : '');
  const contentText = meta.content || meta.summary || meta.rationale || '';
  const contentBlock = contentText
    ? '<div class="mt-12"><strong style="font-size:12px">Content / Summary</strong><pre class="code mt-12" style="max-height:200px">' + esc(String(contentText).slice(0, 1400)) + '</pre></div>'
    : '';
  const lineStart = meta.line_start || meta.start_line || meta.line || null;
  const lineEnd = meta.line_end || meta.end_line || null;
  document.getElementById('node-inspector').innerHTML =
    '<div class="row"><span class="badge purple">' + esc(n.graph_namespace) + '</span><span class="badge info">' + esc(n.type) + '</span></div>' +
    '<h3 class="mt-12">' + esc(n.label) + '</h3>' +
    '<div class="muted" style="font-size:12px;word-break:break-all">Key: <code>' + esc(n.node_key || n.id) + '</code>' + (filePath ? '<br>File: <code>' + esc(filePath) + (lineStart ? ':' + lineStart : '') + '</code>' : '') + '</div>' +
    contentBlock + '<div id="node-source-box"></div>' +
    '<div class="mt-12"><strong style="font-size:12px">Outgoing (' + outEdges.length + ')</strong>' +
      (outEdges.slice(0,8).map(e => '<div style="font-size:12px;margin-top:3px"><span class="badge neutral">' + esc(e.relation) + '</span> <a href="javascript:inspectNode(\'' + esc(e.to) + '\')">' + esc(labelOf(e.to)) + '</a></div>').join('') || '<div class="muted" style="font-size:12px">None</div>') +
    '</div><div class="mt-12"><strong style="font-size:12px">Incoming (' + inEdges.length + ')</strong>' +
      (inEdges.slice(0,8).map(e => '<div style="font-size:12px;margin-top:3px"><a href="javascript:inspectNode(\'' + esc(e.from) + '\')">' + esc(labelOf(e.from)) + '</a> <span class="badge neutral">' + esc(e.relation) + '</span></div>').join('') || '<div class="muted" style="font-size:12px">None</div>') +
    '</div><details class="mt-12"><summary style="cursor:pointer;font-size:12px;color:var(--muted)">Metadata JSON</summary><pre class="code mt-12">' + esc(JSON.stringify(meta, null, 2)) + '</pre></details>';
  if (filePath && meta.content_sha256) {
    const box = document.getElementById('node-source-box');
    box.innerHTML = '<div class="muted" style="font-size:12px;margin-top:8px">Loading frozen indexed source…</div>';
    fetch('/api/graph/node-source', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        node_id: n.id,
        expected_revision: meta.revision || null,
        expected_sha256: meta.content_sha256 || null,
        line_start: lineStart,
        line_end: lineEnd
      })
    }).then(r => r.json()).then(d => {
      if (d.ok && d.snippet) {
        const shaShort = d.content_sha256 ? String(d.content_sha256).slice(0, 12) : '';
        const metaBadge = '<span class="badge ok" style="margin-left:6px">Frozen indexed source</span>' + (shaShort ? ' <code style="font-size:11px">sha256:' + esc(shaShort) + '</code>' : '');
        box.innerHTML = '<div class="mt-12"><strong style="font-size:12px">Source Code (' + esc(d.path) + ':' + d.line_start + '-' + d.line_end + ')</strong>' + metaBadge + '<pre class="code mt-12" style="max-height:240px">' + esc(d.snippet) + '</pre></div>';
      } else if (d.error) {
        box.innerHTML = '<div class="notice mt-12" style="font-size:12px">' + esc(d.error) + '</div>';
      } else {
        box.innerHTML = '';
      }
    }).catch(() => { box.innerHTML = ''; });
  }
};
document.querySelectorAll('#ns-filters .chip').forEach(b => {
  b.addEventListener('click', () => {
    document.querySelectorAll('#ns-filters .chip').forEach(x => x.classList.remove('active'));
    b.classList.add('active'); activeNs = b.dataset.ns; renderGraph();
  });
});
document.getElementById('graph-search').addEventListener('input', renderGraph);
document.getElementById('zoom-in').addEventListener('click', () => { zoom = Math.min(2.0, zoom + 0.2); renderGraph(); });
document.getElementById('zoom-out').addEventListener('click', () => { zoom = Math.max(0.5, zoom - 0.2); renderGraph(); });
document.getElementById('zoom-reset').addEventListener('click', () => { zoom = 1; renderGraph(); });
document.getElementById('idx-btn').addEventListener('click', async () => {
  const st = document.getElementById('idx-status');
  st.innerHTML = '<div class="notice">Indexing workspace code symbols &amp; dependencies…</div>';
  try {
    const r = await fetch('/api/graph/index', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ workspace_dir: document.getElementById('idx-dir').value.trim(), workspace_id: document.getElementById('idx-ws').value.trim() }) });
    const d = await r.json();
    if (d.ok) {
      st.innerHTML = '<div class="notice ok">Indexed <b>' + d.stats.files_indexed + '</b> files, <b>' + d.stats.symbol_nodes + '</b> symbols, and <b>' + d.stats.edge_count + '</b> dependency edges (workspace: <code>' + esc(d.workspace_id) + '</code>).</div>';
      await loadGraph();
    } else {
      st.innerHTML = '<div class="notice err">' + esc(d.error || 'Indexing failed') + '</div>';
    }
  } catch (err) { st.innerHTML = '<div class="notice err">' + esc(err.message) + '</div>'; }
});

document.getElementById('idx-fw-btn').addEventListener('click', async () => {
  const st = document.getElementById('idx-status');
  st.innerHTML = '<div class="notice">Indexing exact-version framework documentation from composer.lock &amp; docs directory…</div>';
  try {
    const r = await fetch('/api/graph/index-framework-docs', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        workspace_dir: document.getElementById('idx-dir').value.trim(),
        workspace_id: document.getElementById('idx-ws').value.trim(),
        package_name: document.getElementById('idx-fw-pkg').value.trim(),
        docs_dir: document.getElementById('idx-fw-docs').value.trim()
      })
    });
    const d = await r.json();
    if (d.ok) {
      st.innerHTML = '<div class="notice ok">Indexed <b>' + d.docs_indexed + '</b> framework doc(s) for <code>' + esc(d.package_name) + '@' + esc(d.package_version) + '</code>.</div>';
      await loadGraph();
    } else {
      st.innerHTML = '<div class="notice err">' + esc(d.error || 'Framework docs indexing failed') + '</div>';
    }
  } catch (err) { st.innerHTML = '<div class="notice err">' + esc(err.message) + '</div>'; }
});
document.getElementById('idx-work-btn').addEventListener('click', async () => {
  const st = document.getElementById('idx-status');
  st.innerHTML = '<div class="notice">Indexing persisted runs, tasks, and verification receipts into Work / TODO graph…</div>';
  try {
    const r = await fetch('/api/graph/index-work-graph', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        workspace_dir: document.getElementById('idx-dir').value.trim(),
        workspace_id: document.getElementById('idx-ws').value.trim()
      })
    });
    const d = await r.json();
    if (d.ok) {
      st.innerHTML = '<div class="notice ok">Indexed <b>' + d.work_items + '</b> work item(s) and <b>' + d.receipts + '</b> verification receipt(s) into Work / TODO graph.</div>';
      await loadGraph();
    } else {
      st.innerHTML = '<div class="notice err">' + esc(d.error || 'Work graph indexing failed') + '</div>';
    }
  } catch (err) { st.innerHTML = '<div class="notice err">' + esc(err.message) + '</div>'; }
});

document.getElementById('pack-run').addEventListener('click', async () => {
  const statusEl = document.getElementById('pack-status');
  const outEl = document.getElementById('pack-result');
  statusEl.textContent = 'Compiling three-graph evidence pack…';
  try {
    const targets = document.getElementById('pack-targets').value.split(',').map(s=>s.trim()).filter(Boolean);
    const r = await fetch('/api/graph/pack', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ workspace_id: document.getElementById('idx-ws').value.trim(), mode: document.getElementById('pack-mode').value, concept: document.getElementById('pack-concept').value.trim(), explicit_targets: targets, max_context_tokens: Number(document.getElementById('pack-budget').value) || 6000 }) });
    const d = await r.json();
    if (!d.ok) { statusEl.textContent = ''; outEl.innerHTML = '<div class="notice err">' + esc(d.error || 'Compile failed') + '</div>'; return; }
    const pack = d.pack || {};
    const b = pack.budget || {};
    const pct = b.max_context_tokens ? Math.min(100, Math.round(((b.used_tokens || 0) / b.max_context_tokens) * 100)) : 0;
    const items = pack.items || [];
    const blockers = pack.blockers || [];
    statusEl.textContent = 'Pack SHA-256: ' + String(d.pack_sha256||'').slice(0,16) + '…';
    const itemsHtml = items.length
      ? '<table><thead><tr><th>Namespace</th><th>Kind</th><th>Source</th><th>Tokens</th><th>Preview</th></tr></thead><tbody>' + items.map(it => '<tr><td><span class="badge purple">' + esc(it.namespace) + '</span></td><td><code>' + esc(it.kind) + '</code></td><td><code>' + esc(it.source_path || it.title || it.item_id) + '</code></td><td>' + (it.estimated_tokens || 0) + '</td><td class="muted" style="max-width:360px">' + esc(String(it.content||'').slice(0,140)) + '</td></tr>').join('') + '</tbody></table>'
      : '<p class="muted">No items matched this query.</p>';
    outEl.innerHTML = '<div class="space-between"><strong>Token Budget: ' + (b.used_tokens || 0) + ' / ' + (b.max_context_tokens || 0) + ' tokens (' + pct + '%)</strong><span class="muted">' + items.length + ' item(s) · ' + (pack.omissions||[]).length + ' omitted · ' + blockers.length + ' blocker(s)</span></div><div class="budget-bar mt-12"><div class="budget-fill" style="width:' + pct + '%"></div></div>' + (blockers.length ? '<div class="notice err mt-12"><strong>Blockers:</strong> ' + blockers.map(x=>esc(x.code + ': ' + x.message)).join(' · ') + '</div>' : '') + '<div class="mt-12">' + itemsHtml + '</div>';
  } catch (err) { statusEl.textContent = ''; outEl.innerHTML = '<div class="notice err">' + esc(err.message) + '</div>'; }
});
try { const el = document.getElementById('graph-data'); if (el && el.textContent) applyGraphData(JSON.parse(el.textContent)); } catch (_) {}
loadGraph();
