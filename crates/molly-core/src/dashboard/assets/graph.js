let graphData = { nodes: [], edges: [], groups: [], group_edges: [], namespaces: {}, symbol_kinds: {} };
let activeNs = 'all';
let zoom = 1;
// View state only. Nothing here is written back to the knowledge store.
const S = {
  view: 'overview', groupId: null, groupLabel: '', groupNodes: [], groupEdges: [], groupBoundary: [],
  groupTotal: 0, groupHasMore: false, nb: null, nbTypes: new Set(), selectedNodeId: null, selectedEdgeId: null,
  path: null, expanded: new Set(), pathFrom: '', pathTo: ''
};
const nodeCache = new Map();
const edgeCache = new Map();
const COLORS = { framework: '#a78bfa', files: '#64748b', types: '#38bdf8', functions: '#22c55e', work: '#f59e0b' };
function esc(s) {
  return String(s ?? '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;').replace(/'/g,'&#39;');
}
function $(id) { return document.getElementById(id); }
async function postJson(url, body) {
  const r = await fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const d = await r.json().catch(() => ({ ok: false, error: 'Unreadable response' }));
  if (!r.ok && !d.error) d.error = 'HTTP ' + r.status;
  return d;
}
function wsId() { return graphData.active_workspace || undefined; }
function cacheNodes(list) {
  (list || []).forEach(n => {
    if (!n || !n.id) return;
    const had = nodeCache.get(n.id);
    if (!had || !(had.metadata && had.metadata.content)) nodeCache.set(n.id, n);
  });
  const opts = $('path-node-options');
  if (opts) opts.innerHTML = Array.from(nodeCache.values()).slice(0, 400).map(n => '<option value="' + esc(n.id) + '" label="' + esc((n.label || '') + ' (' + (n.type || '') + ')') + '"></option>').join('');
}
function cacheEdges(list) { (list || []).forEach(e => { if (e && e.id) edgeCache.set(e.id, e); }); }
function nodeLabel(id) { const n = nodeCache.get(id); return n ? (n.label || id) : id; }
function matches(n) {
  const q = ($('graph-search').value || '').toLowerCase();
  const matchNs = activeNs === 'all' || n.graph_namespace === activeNs;
  const matchQ = !q || (n.label||'').toLowerCase().includes(q) || (n.type||'').toLowerCase().includes(q) || (n.path||'').toLowerCase().includes(q);
  return matchNs && matchQ;
}
function groupMatches(g) {
  const q = ($('graph-search').value || '').toLowerCase();
  const matchNs = activeNs === 'all' || g.namespace === activeNs;
  return matchNs && (!q || (g.label||'').toLowerCase().includes(q) || (g.sample_kinds||[]).join(' ').toLowerCase().includes(q));
}
function applyGraphData(data) {
  graphData = data || { nodes: [], edges: [], groups: [], group_edges: [], namespaces: {}, symbol_kinds: {} };
  graphData.groups = graphData.groups || [];
  graphData.group_edges = graphData.group_edges || [];
  cacheNodes(graphData.nodes); cacheEdges(graphData.edges);
  const ns = graphData.namespaces || {};
  const cnt = (k, f) => (ns[k] && ns[k][f]) || 0;
  $('ns-fw-nodes').textContent = cnt('framework', 'nodes');
  $('ns-fw-edges').textContent = cnt('framework', 'nodes') ? (cnt('framework', 'edges') + ' edges') : '0 indexed · click Index Framework Docs below';
  $('ns-app-nodes').textContent = cnt('application', 'nodes');
  $('ns-app-edges').textContent = cnt('application', 'nodes') ? (cnt('application', 'edges') + ' dependency edges') : '0 indexed · click Index Application Code below';
  $('ns-work-nodes').textContent = cnt('work', 'nodes');
  $('ns-work-edges').textContent = cnt('work', 'nodes') ? (cnt('work', 'edges') + ' work edges') : '0 indexed · click Index Work / Runs Graph below';
  const kinds = graphData.symbol_kinds || {};
  $('symbol-breakdown').innerHTML = Object.entries(kinds).sort((a,b)=>b[1]-a[1]).map(([k,v]) =>
    '<div class="space-between" style="padding:4px 0;border-bottom:1px solid var(--border)"><code>' + esc(k) + '</code><span class="badge neutral">' + v + '</span></div>'
  ).join('') || '<p class="muted">No nodes indexed yet.</p>';
  renderAll();
  if (!S.selectedNodeId) {
    const edgeIds = new Set();
    (graphData.edges || []).forEach(e => { edgeIds.add(e.from); edgeIds.add(e.to); });
    const hasFile = n => n.path || n.type === 'file';
    const first = (graphData.nodes || []).find(n => edgeIds.has(n.id) && hasFile(n))
      || (graphData.nodes || []).find(n => edgeIds.has(n.id)) || (graphData.nodes || []).find(hasFile) || (graphData.nodes || [])[0];
    if (first) inspectNode(first.id);
  }
}
async function loadGraph() {
  try {
    const r = await fetch('/api/graph/overview');
    S.view = 'overview';
    applyGraphData(await r.json());
  } catch (err) {
    $('graph-canvas').innerHTML = '<div class="notice err" style="margin:16px">Could not load graph overview: ' + esc(err.message) + '</div>';
  }
}

/* ---------- navigation ---------- */
function crumbs() {
  const list = [{ key: 'overview', label: 'Overview (Groups)' }];
  if (S.groupId) list.push({ key: 'group', label: 'Group: ' + S.groupLabel });
  if (S.nb) list.push({ key: 'neighborhood', label: 'Neighborhood: ' + nodeLabel(S.nb.center_node_id) + ' (' + S.nb.depth + ')' });
  if (S.path) list.push({ key: 'path', label: S.path.found ? 'Path: ' + nodeLabel(S.path.from_node_id) + ' → ' + nodeLabel(S.path.to_node_id) : 'Path: none found' });
  if (S.selectedNodeId) list.push({ key: 'node', label: 'Node: ' + nodeLabel(S.selectedNodeId) });
  return list;
}
function renderBreadcrumbs() {
  const items = crumbs();
  $('graph-breadcrumbs').innerHTML = items.map((c, i) =>
    (i ? '<span class="sep" aria-hidden="true">›</span>' : '') +
    '<button type="button" data-act="crumb" data-id="' + c.key + '"' + (c.key === S.view || (c.key === 'node' && S.view === 'node') ? ' aria-current="page"' : '') + '>' + esc(c.label) + '</button>'
  ).join('') + (items.length > 1 ? ' <button type="button" data-act="clear-context">Clear context</button>' : '');
}
function goCrumb(key) {
  if (key === 'node') { if (S.selectedNodeId) inspectNode(S.selectedNodeId); return; }
  S.view = key;
  renderAll();
}
function clearContext() {
  S.view = 'overview'; S.groupId = null; S.nb = null; S.path = null; S.selectedNodeId = null; S.selectedEdgeId = null;
  S.groupNodes = []; S.groupEdges = []; S.groupBoundary = [];
  $('path-result').innerHTML = '';
  renderAll();
}
async function openGroup(gid, append) {
  const offset = append ? S.groupNodes.length : 0;
  $('graph-summary').textContent = 'Loading group…';
  const d = await postJson('/api/graph/group', { group_id: gid, offset, limit: 100, workspace_id: wsId() });
  if (!d.ok) { $('graph-summary').textContent = d.error || 'Could not open group.'; return; }
  cacheNodes(d.nodes); cacheEdges(d.edges); cacheEdges(d.boundary_edges);
  if (append && S.groupId === gid) {
    S.groupNodes = S.groupNodes.concat(d.nodes); S.groupEdges = S.groupEdges.concat(d.edges); S.groupBoundary = S.groupBoundary.concat(d.boundary_edges);
  } else {
    S.groupNodes = d.nodes; S.groupEdges = d.edges; S.groupBoundary = d.boundary_edges;
  }
  S.groupId = gid; S.groupLabel = d.group.label; S.groupTotal = d.group.node_count; S.groupHasMore = d.has_more;
  S.view = 'group';
  renderAll();
}
function nbTypesParam() { return Array.from(S.nbTypes); }
async function expandNeighborhood(id) {
  const target = id || S.selectedNodeId;
  if (!target) { $('nb-status').textContent = 'Select a node first.'; return; }
  $('nb-status').textContent = 'Loading…';
  const d = await postJson('/api/graph/neighborhood', { node_id: target, depth: Number($('nb-depth').value) || 1, edge_types: nbTypesParam(), workspace_id: wsId() });
  if (!d.ok) { $('nb-status').textContent = d.error || 'Neighborhood failed.'; return; }
  cacheNodes(d.nodes); cacheEdges(d.edges);
  S.nb = d; S.view = 'neighborhood';
  $('nb-status').textContent = d.nodes.length + ' node(s), ' + d.edges.length + ' edge(s)' + (d.truncated ? ' (bounded)' : '');
  renderAll();
}

/* ---------- rendering ---------- */
function effectiveView() {
  const v = $('graph-explorer').dataset.view;
  return v === 'auto' ? (window.matchMedia('(max-width: 768px)').matches ? 'list' : 'canvas') : v;
}
function setUiView(v) {
  $('graph-explorer').dataset.view = v;
  document.querySelectorAll('.view-toggle .chip').forEach(b => {
    const on = b.dataset.view === v;
    b.classList.toggle('active', on); b.setAttribute('aria-pressed', on ? 'true' : 'false');
  });
  renderAll();
}
function renderAll() {
  renderBreadcrumbs(); renderNbControls(); renderSummary();
  if (effectiveView() === 'canvas') renderCanvas(); else $('graph-canvas').innerHTML = '';
  renderList();
}
function renderGraph() { renderAll(); }
function renderSummary() {
  const el = $('graph-summary');
  if (S.view === 'overview') {
    const total = graphData.total_nodes || 0;
    el.textContent = total ? ('Showing ' + (graphData.groups || []).length + ' group(s) of ' + total + ' node(s) and ' + (graphData.total_edges || 0) + ' edge(s). Child nodes are not drawn until a group is opened.') : '';
  } else if (S.view === 'group') {
    el.textContent = 'Group ' + S.groupLabel + ': ' + S.groupNodes.length + ' of ' + S.groupTotal + ' node(s) loaded.';
  } else if (S.view === 'neighborhood' && S.nb) {
    el.textContent = 'Neighborhood to depth ' + S.nb.depth + ': ' + S.nb.nodes.length + ' node(s), ' + S.nb.edges.length + ' edge(s)' + (S.nb.edge_types.length ? ' filtered to ' + S.nb.edge_types.join(', ') : '') + '.';
  } else if (S.view === 'path' && S.path) {
    el.textContent = S.path.found ? ('Path of ' + S.path.hop_count + ' hop(s).') : S.path.message;
  } else { el.textContent = ''; }
}
function renderNbControls() {
  const types = new Set(S.nb ? S.nb.available_edge_types : []);
  S.nbTypes.forEach(t => types.add(t));
  if (!types.size) edgeCache.forEach(e => types.add(e.edge_type));
  $('nb-types').innerHTML = Array.from(types).sort().map(t =>
    '<button type="button" class="chip' + (S.nbTypes.has(t) ? ' active' : '') + '" data-act="nb-type" data-id="' + esc(t) + '" aria-pressed="' + S.nbTypes.has(t) + '">' + esc(t) + '</button>'
  ).join('') || '<span class="muted" style="font-size:12px">Edge types appear once relationships are loaded.</span>';
}
function columnOf(n) {
  if (n.graph_namespace === 'framework') return 'framework';
  if (n.graph_namespace === 'work') return 'work';
  if (['struct','enum','trait','class','interface','controller','model','route','framework_seam'].includes(n.type)) return 'types';
  if (['function','method'].includes(n.type)) return 'functions';
  return 'files';
}
function renderCanvas() {
  const el = $('graph-canvas');
  if (S.view === 'overview') return renderGroupsCanvas(el);
  let nodes, edges;
  if (S.view === 'group') { nodes = S.groupNodes; edges = S.groupEdges; }
  else if (S.view === 'neighborhood' && S.nb) { nodes = S.nb.nodes; edges = S.nb.edges; }
  else if (S.view === 'path' && S.path && S.path.found) { nodes = S.path.path_nodes; edges = S.path.path_edges; }
  else { el.innerHTML = '<div style="padding:32px;text-align:center" class="muted">' + esc(S.path && !S.path.found ? S.path.message : 'Nothing loaded for this step yet.') + '</div>'; return; }
  renderColumns(el, nodes.filter(n => S.view === 'path' || matches(n)), edges);
}
function renderGroupsCanvas(el) {
  const groups = (graphData.groups || []).filter(groupMatches);
  if (!groups.length) {
    el.innerHTML = '<div style="padding:32px;text-align:center" class="muted">' + esc(graphData.hint || 'No matching groups. Click "Index Application Code" above to populate the application code graph.') + '</div>';
    return;
  }
  const sample = gid => (graphData.nodes || []).filter(n => n.group_id === gid);
  const cols = 4, boxW = 220, gap = 28, pad = 20;
  const pos = {}; let y = pad; let svg = ''; let linesSvg = '';
  for (let r = 0; r * cols < groups.length; r++) {
    const row = groups.slice(r * cols, r * cols + cols);
    const heights = row.map(g => S.expanded.has(g.id) ? 96 + 18 * Math.min(12, sample(g.id).length) : 76);
    const rowH = Math.max(...heights);
    row.forEach((g, ci) => {
      const x = pad + ci * (boxW + gap), h = heights[ci], open = S.expanded.has(g.id);
      pos[g.id] = { x: x + boxW / 2, y: y + h / 2 };
      svg += '<g data-act="group-toggle" data-id="' + esc(g.id) + '" role="button" tabindex="0" style="cursor:pointer"><rect x="' + x + '" y="' + y + '" width="' + boxW + '" height="' + h + '" rx="9" fill="#151b23" stroke="' + (COLORS[g.namespace === 'application' ? 'types' : g.namespace] || '#64748b') + '" stroke-width="1.6"/>' +
        '<text x="' + (x + 10) + '" y="' + (y + 20) + '" fill="#e6edf3" font-size="12" font-weight="700">' + esc(String(g.label).slice(0, 28)) + '</text>' +
        '<text x="' + (x + 10) + '" y="' + (y + 36) + '" fill="#8b949e" font-size="10">' + esc(g.namespace) + ' · ' + g.node_count + ' node(s) ' + (open ? '▾' : '▸') + '</text>' +
        '<text x="' + (x + 10) + '" y="' + (y + 50) + '" fill="#8b949e" font-size="10">' + esc((g.sample_kinds || []).join(', ').slice(0, 34)) + '</text></g>' +
        '<g data-act="group-open" data-id="' + esc(g.id) + '" role="button" tabindex="0" style="cursor:pointer"><text x="' + (x + 10) + '" y="' + (y + 68) + '" fill="#38bdf8" font-size="11" font-weight="600">Open group ›</text></g>';
      if (open) {
        sample(g.id).slice(0, 12).forEach((n, i) => {
          svg += '<g data-act="node" data-id="' + esc(n.id) + '" role="button" tabindex="0" style="cursor:pointer"><text x="' + (x + 14) + '" y="' + (y + 92 + i * 18) + '" fill="#e6edf3" font-size="11">' + esc(String(n.label || '').slice(0, 30)) + ' <tspan fill="#8b949e" font-size="9">' + esc(n.type) + '</tspan></text></g>';
        });
      }
    });
    y += rowH + gap;
  }
  (graphData.group_edges || []).slice(0, 120).forEach(ge => {
    const a = pos[ge.from_group_id], b = pos[ge.to_group_id];
    if (!a || !b) return;
    linesSvg += '<g data-act="group-edge" data-id="' + esc(ge.id) + '" style="cursor:pointer"><line x1="' + a.x + '" y1="' + a.y + '" x2="' + b.x + '" y2="' + b.y + '" stroke="#38bdf8" stroke-opacity="0.35" stroke-width="' + Math.min(6, 1 + Math.log2(ge.count + 1)) + '"><title>' + ge.count + ' edge(s): ' + esc(ge.edge_types.join(', ')) + '</title></line>' +
      '<text x="' + ((a.x + b.x) / 2) + '" y="' + ((a.y + b.y) / 2) + '" fill="#8b949e" font-size="10" text-anchor="middle">' + ge.count + '</text></g>';
  });
  const W = Math.max(720, pad * 2 + cols * (boxW + gap)), H = Math.max(400, y + pad);
  el.innerHTML = '<svg viewBox="0 0 ' + W + ' ' + H + '" width="' + Math.round(W * zoom) + '" height="' + Math.round(H * zoom) + '" role="img" aria-label="Graph groups with aggregated edge counts">' + linesSvg + svg + '</svg>';
}
function renderColumns(el, nodes, edges) {
  if (!nodes.length) { el.innerHTML = '<div style="padding:32px;text-align:center" class="muted">No matching nodes.</div>'; return; }
  const cols = { framework: [], types: [], functions: [], files: [], work: [] };
  nodes.forEach(n => cols[columnOf(n)].push(n));
  const titles = { framework: 'Framework Docs', files: 'Source Files', types: 'Types / Seams', functions: 'Functions / Methods', work: 'Work / Blockers' };
  const colOrder = ['framework', 'files', 'types', 'functions', 'work'].filter(k => cols[k].length);
  const colW = 210, rowH = 44, padX = 20, padY = 44;
  const pathNodes = new Set(S.path && S.path.found ? S.path.path_nodes.map(n => n.id) : []);
  const pathEdges = new Set(S.path && S.path.found ? S.path.path_edges.map(e => e.id) : []);
  const maxRows = Math.max(1, ...colOrder.map(k => cols[k].length));
  const W = Math.max(720, colOrder.length * colW + padX * 2), H = Math.max(400, maxRows * rowH + padY + 24);
  const pos = {}; let nodesSvg = '', headersSvg = '', edgesSvg = '';
  colOrder.forEach((k, ci) => {
    const x = padX + ci * colW, color = COLORS[k];
    headersSvg += '<text x="' + (x + 8) + '" y="24" fill="' + color + '" font-size="12" font-weight="700">' + esc(titles[k]) + ' (' + cols[k].length + ')</text>';
    cols[k].forEach((n, ri) => {
      const y = padY + ri * rowH;
      pos[n.id] = { x: x + 90, y: y + 16, left: x, right: x + 180 };
      const sel = n.id === S.selectedNodeId, onPath = pathNodes.has(n.id);
      nodesSvg += '<g style="cursor:pointer" data-act="node" data-id="' + esc(n.id) + '" role="button" tabindex="0"><rect x="' + x + '" y="' + y + '" width="180" height="32" rx="7" fill="#151b23" stroke="' + (sel ? '#ffffff' : onPath ? '#f59e0b' : color) + '" stroke-width="' + (sel || onPath ? 2.6 : 1.5) + '"/><text x="' + (x + 8) + '" y="' + (y + 14) + '" fill="#e6edf3" font-size="11" font-weight="600">' + esc(String(n.label||'').slice(0,22)) + '</text><text x="' + (x + 8) + '" y="' + (y + 26) + '" fill="#8b949e" font-size="9">' + esc(n.type) + '</text></g>';
    });
  });
  edges.forEach(e => {
    const a = pos[e.source_id], b = pos[e.target_id];
    if (!a || !b) return;
    const x1 = a.x < b.x ? a.right : a.left, x2 = a.x < b.x ? b.left : b.right, mx = (x1 + x2) / 2;
    const hot = pathEdges.has(e.id) || e.id === S.selectedEdgeId;
    const color = hot ? '#f59e0b' : e.edge_type === 'blocked_by' ? '#ef4444' : e.edge_type === 'calls' ? '#22c55e' : '#38bdf8';
    const d = 'M ' + x1 + ' ' + a.y + ' C ' + mx + ' ' + a.y + ', ' + mx + ' ' + b.y + ', ' + x2 + ' ' + b.y;
    edgesSvg += '<g data-act="edge" data-id="' + esc(e.id) + '" style="cursor:pointer"><path d="' + d + '" fill="none" stroke="transparent" stroke-width="10"/><path d="' + d + '" fill="none" stroke="' + color + '" stroke-opacity="' + (hot ? 0.95 : 0.4) + '" stroke-width="' + (hot ? 3 : 1.3) + '"><title>' + esc(e.edge_type) + '</title></path></g>';
  });
  el.innerHTML = '<svg viewBox="0 0 ' + W + ' ' + H + '" width="' + Math.round(W * zoom) + '" height="' + Math.round(H * zoom) + '">' + headersSvg + edgesSvg + nodesSvg + '</svg>';
}
function nodeButton(id) {
  const n = nodeCache.get(id) || { label: id, type: '' };
  return '<button type="button" class="linklike" data-act="node" data-id="' + esc(id) + '">' + esc(n.label || id) + '</button> <span class="muted" style="font-size:11px">' + esc(n.type || '') + (n.path ? ' · ' + esc(n.path) : '') + '</span>';
}
function edgeButton(e) {
  return '<button type="button" class="linklike" data-act="edge" data-id="' + esc(e.id) + '">' + esc(e.edge_type) + '</button>';
}
function relationItem(e) {
  return '<li' + (e.id === S.selectedEdgeId ? ' class="active"' : '') + '>' + nodeButton(e.source_id) + ' — ' + edgeButton(e) + ' → ' + nodeButton(e.target_id) + '</li>';
}
function renderList() {
  const el = $('graph-list-view');
  if (effectiveView() !== 'list') { el.innerHTML = ''; return; }
  let html = '';
  if (S.view === 'overview') {
    const groups = (graphData.groups || []).filter(groupMatches);
    if (!groups.length) { el.innerHTML = '<p class="muted">' + esc(graphData.hint || 'No matching groups.') + '</p>'; return; }
    html = '<ul>' + groups.map(g => {
      const out = (graphData.group_edges || []).filter(ge => ge.from_group_id === g.id);
      const inc = (graphData.group_edges || []).filter(ge => ge.to_group_id === g.id);
      const sample = (graphData.nodes || []).filter(n => n.group_id === g.id);
      return '<li><details data-group="' + esc(g.id) + '"' + (S.expanded.has(g.id) ? ' open' : '') + '><summary>' + esc(g.label) + ' <span class="badge neutral">' + esc(g.namespace) + '</span> <span class="muted">' + g.node_count + ' node(s)</span></summary>' +
        '<p class="muted" style="font-size:12px">Kinds: ' + esc((g.sample_kinds || []).join(', ')) + '</p>' +
        '<button type="button" class="btn btn-sm" data-act="group-open" data-id="' + esc(g.id) + '">Open group</button>' +
        (sample.length ? '<ul>' + sample.slice(0, 12).map(n => '<li>' + nodeButton(n.id) + '</li>').join('') + '</ul>' : '') +
        '<p style="font-size:12px;margin:8px 0 0">Aggregated edges: ' + (out.concat(inc).map(ge => '<span class="badge neutral">' + (ge.from_group_id === g.id ? '→ ' + esc(ge.to_group_id) : '← ' + esc(ge.from_group_id)) + ' ×' + ge.count + ' (' + esc(ge.edge_types.join(', ')) + ')</span>').join(' ') || 'none') + '</p></details></li>';
    }).join('') + '</ul>';
  } else if (S.view === 'group') {
    html = '<h3>' + esc(S.groupLabel) + ' · ' + S.groupNodes.length + ' of ' + S.groupTotal + '</h3><ul>' +
      S.groupNodes.filter(matches).map(n => '<li' + (n.id === S.selectedNodeId ? ' class="active"' : '') + '>' + nodeButton(n.id) + '</li>').join('') + '</ul>' +
      (S.groupHasMore ? '<p><button type="button" class="btn btn-sm" data-act="group-more">Load more nodes</button></p>' : '') +
      '<h3 class="mt-12">Relationships (' + S.groupEdges.length + ' inside, ' + S.groupBoundary.length + ' crossing the group boundary)</h3><ul>' +
      S.groupEdges.concat(S.groupBoundary).slice(0, 120).map(relationItem).join('') + '</ul>';
  } else if (S.view === 'neighborhood' && S.nb) {
    html = '<h3>Neighborhood of ' + esc(nodeLabel(S.nb.center_node_id)) + ' (depth ' + S.nb.depth + ')</h3><ul>' +
      S.nb.nodes.map(n => '<li' + (n.id === S.selectedNodeId ? ' class="active"' : '') + '>' + nodeButton(n.id) + '</li>').join('') + '</ul>' +
      '<h3 class="mt-12">Relationships (' + S.nb.edges.length + ')</h3><ul>' + S.nb.edges.slice(0, 160).map(relationItem).join('') + '</ul>';
  } else if (S.view === 'path' && S.path) {
    html = pathHtml(S.path);
  } else if (S.view === 'node' && S.selectedNodeId) {
    html = '<p>' + nodeButton(S.selectedNodeId) + '</p><p class="muted" style="font-size:12px">Details are in the inspector.</p>';
  }
  el.innerHTML = html || '<p class="muted">Nothing loaded for this step yet.</p>';
}

/* ---------- inspectors ---------- */
function relationsOf(id) {
  const all = Array.from(edgeCache.values());
  return { out: all.filter(e => e.source_id === id), inc: all.filter(e => e.target_id === id) };
}
window.inspectNode = function(id) {
  const n = nodeCache.get(id);
  if (!n) return;
  S.selectedNodeId = id;
  const { out, inc } = relationsOf(id);
  const meta = n.metadata || {};
  const filePath = n.path || meta.file_path || meta.path || meta.url_or_path || '';
  const contentText = meta.content || meta.summary || meta.rationale || '';
  const lineStart = meta.line_start || meta.start_line || meta.line || null;
  const lineEnd = meta.line_end || meta.end_line || null;
  const relList = list => list.slice(0, 20).map(e => '<div style="font-size:12px;margin-top:3px">' + (list === out ? edgeButton(e) + ' → ' + nodeButton(e.target_id) : nodeButton(e.source_id) + ' ' + edgeButton(e)) + '</div>').join('') || '<div class="muted" style="font-size:12px">None loaded</div>';
  $('node-inspector').innerHTML =
    '<div class="row"><span class="badge purple">' + esc(n.graph_namespace) + '</span><span class="badge info">' + esc(n.type) + '</span></div>' +
    '<h3 class="mt-12">' + esc(n.label) + '</h3>' +
    '<div class="muted" style="font-size:12px;word-break:break-all">Key: <code>' + esc(n.key || n.id) + '</code>' + (filePath ? '<br>File: <code>' + esc(filePath) + (lineStart ? ':' + lineStart : '') + '</code>' : '') + (n.group_id ? '<br>Group: <code>' + esc(n.group_id) + '</code>' : '') + (n.revision ? '<br>Revision: <code>' + esc(String(n.revision).slice(0, 12)) + '</code>' : '') + '</div>' +
    '<div class="row mt-12"><button type="button" class="btn btn-sm" data-act="set-from" data-id="' + esc(id) + '">Path From</button><button type="button" class="btn btn-sm" data-act="set-to" data-id="' + esc(id) + '">Path To</button><button type="button" class="btn btn-sm" data-act="nb" data-id="' + esc(id) + '">Neighborhood</button>' + (n.group_id ? '<button type="button" class="btn btn-sm" data-act="group-open" data-id="' + esc(n.group_id) + '">Open group</button>' : '') + '</div>' +
    (contentText ? '<div class="mt-12"><strong style="font-size:12px">Content / Summary</strong><pre class="code mt-12" style="max-height:200px">' + esc(String(contentText).slice(0, 1400)) + '</pre></div>' : '') +
    '<div id="node-source-box"></div>' +
    '<div class="mt-12"><strong style="font-size:12px">Outgoing (' + out.length + ')</strong>' + relList(out) + '</div>' +
    '<div class="mt-12"><strong style="font-size:12px">Incoming (' + inc.length + ')</strong>' + relList(inc) + '</div>' +
    '<details class="mt-12"><summary style="cursor:pointer;font-size:12px;color:var(--muted)">Metadata JSON</summary><pre class="code mt-12">' + esc(JSON.stringify(meta, null, 2)) + '</pre></details>';
  if (filePath && meta.content_sha256) loadNodeSource(n, $('node-source-box'), lineStart, lineEnd);
  renderBreadcrumbs();
  if (effectiveView() === 'canvas' && S.view !== 'overview') renderCanvas(); else if (effectiveView() === 'list') renderList();
};
function loadNodeSource(n, box, lineStart, lineEnd) {
  const meta = n.metadata || {};
  if (!meta.content_sha256) { box.innerHTML = '<div class="notice mt-12" style="font-size:12px">This node has no frozen indexed source.</div>'; return; }
  box.innerHTML = '<div class="muted" style="font-size:12px;margin-top:8px">Loading frozen indexed source…</div>';
  postJson('/api/graph/node-source', { node_id: n.id, expected_revision: meta.revision || null, expected_sha256: meta.content_sha256 || null, line_start: lineStart || null, line_end: lineEnd || null }).then(d => {
    if (d.ok && d.snippet) {
      const shaShort = d.content_sha256 ? String(d.content_sha256).slice(0, 12) : '';
      box.innerHTML = '<div class="mt-12"><strong style="font-size:12px">Source Code (' + esc(d.path) + ':' + d.line_start + '-' + d.line_end + ')</strong><span class="badge pass" style="margin-left:6px">Frozen indexed source</span>' + (shaShort ? ' <code style="font-size:11px">sha256:' + esc(shaShort) + '</code>' : '') + '<pre class="code mt-12" style="max-height:240px">' + esc(d.snippet) + '</pre></div>';
    } else { box.innerHTML = d.error ? '<div class="notice mt-12" style="font-size:12px">' + esc(d.error) + '</div>' : ''; }
  }).catch(() => { box.innerHTML = ''; });
}
function endpointHtml(role, id, path, line) {
  return '<dt>' + role + '</dt><dd>' + nodeButton(id) + '<br><code>' + esc(path || 'no file path') + (line ? ':' + line : '') + '</code> <button type="button" class="btn btn-sm" data-act="edge-source" data-id="' + esc(id) + '">Open source</button></dd>';
}
window.inspectEdge = function(id) {
  const e = edgeCache.get(id);
  if (!e) return;
  S.selectedEdgeId = id;
  const ev = e.evidence_ref || {};
  $('edge-provenance').innerHTML = '<div class="prov"><dl>' +
    '<dt>Relationship</dt><dd><span class="badge info">' + esc(e.edge_type) + '</span>' + (e.direction ? ' <span class="muted">traversed ' + esc(e.direction) + '</span>' : '') + '</dd>' +
    '<dt>Namespace</dt><dd>' + esc(e.graph_namespace) + ' <span class="muted">(' + esc(e.namespace) + ')</span></dd>' +
    '<dt>Scope version</dt><dd>' + esc(e.scope_version) + '</dd>' +
    '<dt>Revision</dt><dd>' + esc(e.revision || 'not recorded') + '</dd>' +
    endpointHtml('Source', e.source_id, e.source_node_path, e.source_node_line) +
    endpointHtml('Target', e.target_id, e.target_node_path, e.target_node_line) +
    '<dt>Edge id</dt><dd><code>' + esc(e.id) + '</code></dd></dl>' +
    '<details class="mt-12"><summary style="cursor:pointer;font-size:12px;color:var(--muted)">Evidence reference</summary><pre class="code mt-12">' + esc(JSON.stringify(ev, null, 2)) + '</pre></details>' +
    '<div id="edge-source-box"></div></div>';
  renderBreadcrumbs();
  if (effectiveView() === 'canvas' && S.view !== 'overview') renderCanvas(); else if (effectiveView() === 'list') renderList();
};
function inspectGroupEdge(id) {
  const ge = (graphData.group_edges || []).find(x => x.id === id);
  if (!ge) return;
  $('edge-provenance').innerHTML = '<div class="prov"><dl><dt>Aggregated</dt><dd>' + ge.count + ' persisted edge(s)</dd><dt>Types</dt><dd>' + esc(ge.edge_types.join(', ')) + '</dd><dt>From group</dt><dd><button type="button" class="linklike" data-act="group-open" data-id="' + esc(ge.from_group_id) + '">' + esc(ge.from_group_id) + '</button></dd><dt>To group</dt><dd><button type="button" class="linklike" data-act="group-open" data-id="' + esc(ge.to_group_id) + '">' + esc(ge.to_group_id) + '</button></dd></dl><p class="muted" style="font-size:12px">Open a group to see each relationship and its source.</p></div>';
}
function pathHtml(p) {
  if (!p.found) return '<div class="notice">' + esc(p.message) + '</div>';
  const items = [];
  p.path_nodes.forEach((n, i) => {
    items.push('<li' + (n.id === S.selectedNodeId ? ' class="active"' : '') + '>' + (i === 0 ? 'Start: ' : i === p.path_nodes.length - 1 ? 'End: ' : 'Hop ' + i + ': ') + nodeButton(n.id) + '</li>');
    const e = p.path_edges[i];
    if (e) items.push('<li class="hop-edge' + (e.id === S.selectedEdgeId ? ' active' : '') + '">' + edgeButton(e) + ' <span class="muted" style="font-size:11px">' + (e.direction === 'forward' ? esc(nodeLabel(e.traversed_from)) + ' → ' + esc(nodeLabel(e.traversed_to)) : esc(nodeLabel(e.traversed_to)) + ' → ' + esc(nodeLabel(e.traversed_from)) + ' (stored direction, walked in reverse)') + '</span></li>');
  });
  return '<div class="notice ok">Path found: ' + p.hop_count + ' hop(s), ' + (p.directed ? 'following edge direction' : 'either direction') + '.</div><ol class="hop-list mt-12">' + items.join('') + '</ol>';
}
function renderPath() { $('path-result').innerHTML = S.path ? pathHtml(S.path) : ''; }
function resolveNodeInput(raw) {
  const v = (raw || '').trim();
  if (!v) return '';
  if (nodeCache.has(v)) return v;
  const hit = Array.from(nodeCache.values()).find(n => (n.label || '').toLowerCase() === v.toLowerCase());
  return hit ? hit.id : v;
}
async function runPath() {
  const from = resolveNodeInput($('path-from').value), to = resolveNodeInput($('path-to').value);
  if (!from || !to) { $('path-result').innerHTML = '<div class="notice err">Choose both a From and a To node.</div>'; return; }
  $('path-result').innerHTML = '<div class="muted">Searching persisted edges…</div>';
  const d = await postJson('/api/graph/path', { from_node_id: from, to_node_id: to, max_depth: Number($('path-depth').value) || 8, directed: $('path-directed').value === 'true', workspace_id: wsId() });
  if (!d.ok) { $('path-result').innerHTML = '<div class="notice err">' + esc(d.error || 'Path search failed') + '</div>'; return; }
  if (d.found) { cacheNodes(d.path_nodes); cacheEdges(d.path_edges); }
  S.path = d; S.view = 'path';
  renderPath(); renderAll();
}
function setPathEnd(which, id) {
  $('path-' + which).value = id;
  $('path-' + which + '-name').textContent = nodeLabel(id);
  $('path-finder').scrollIntoView && $('path-finder').scrollIntoView({ block: 'nearest' });
}

/* ---------- events ---------- */
function act(target) {
  const el = target.closest('[data-act]');
  if (!el) return false;
  const id = el.dataset.id;
  switch (el.dataset.act) {
    case 'node': inspectNode(id); break;
    case 'edge': inspectEdge(id); break;
    case 'edge-source': { const n = nodeCache.get(id); if (n) loadNodeSource(n, $('edge-source-box'), n.metadata && (n.metadata.line_start || n.metadata.line), n.metadata && n.metadata.line_end); break; }
    case 'group-toggle': if (S.expanded.has(id)) S.expanded.delete(id); else S.expanded.add(id); renderAll(); break;
    case 'group-open': openGroup(id, false); break;
    case 'group-more': openGroup(S.groupId, true); break;
    case 'group-edge': inspectGroupEdge(id); break;
    case 'crumb': goCrumb(id); break;
    case 'clear-context': clearContext(); break;
    case 'nb': S.selectedNodeId = id; expandNeighborhood(id); break;
    case 'nb-type': if (S.nbTypes.has(id)) S.nbTypes.delete(id); else S.nbTypes.add(id); renderNbControls(); break;
    case 'set-from': setPathEnd('from', id); break;
    case 'set-to': setPathEnd('to', id); break;
    default: return false;
  }
  return true;
}
document.addEventListener('click', e => { if (act(e.target)) e.preventDefault(); });
document.addEventListener('keydown', e => {
  if ((e.key === 'Enter' || e.key === ' ') && e.target.matches && e.target.matches('g[data-act]') && act(e.target)) e.preventDefault();
});
$('graph-list-view').addEventListener('toggle', e => {
  const d = e.target; if (!d.dataset || !d.dataset.group) return;
  if (d.open) S.expanded.add(d.dataset.group); else S.expanded.delete(d.dataset.group);
}, true);
document.querySelectorAll('.view-toggle .chip').forEach(b => b.addEventListener('click', () => setUiView(b.dataset.view)));
window.matchMedia('(max-width: 768px)').addEventListener('change', renderAll);
$('nb-run').addEventListener('click', () => expandNeighborhood(null));
$('path-run').addEventListener('click', runPath);
['from', 'to'].forEach(w => $('path-' + w).addEventListener('input', () => { const id = resolveNodeInput($('path-' + w).value); $('path-' + w + '-name').textContent = nodeCache.has(id) ? nodeLabel(id) : ''; }));
document.querySelectorAll('#ns-filters .chip').forEach(b => {
  b.addEventListener('click', () => {
    document.querySelectorAll('#ns-filters .chip').forEach(x => x.classList.remove('active'));
    b.classList.add('active'); activeNs = b.dataset.ns; renderAll();
  });
});
$('graph-search').addEventListener('input', renderAll);
$('zoom-in').addEventListener('click', () => { zoom = Math.min(2.0, zoom + 0.2); renderAll(); });
$('zoom-out').addEventListener('click', () => { zoom = Math.max(0.5, zoom - 0.2); renderAll(); });
$('zoom-reset').addEventListener('click', () => { zoom = 1; renderAll(); });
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
      const obs = (d.observation_only_items || []).length;
      st.innerHTML = '<div class="notice ok">Indexed <b>' + d.work_items + '</b> work item(s) and <b>' + d.receipts + '</b> revision-bound verification receipt(s). Skipped <b>' + (d.skipped_other_workspace || 0) + '</b> run(s) from other workspaces and <b>' + (d.skipped_unverified_receipts || 0) + '</b> run(s) without a verified receipt; <b>' + obs + '</b> item(s) are view-only observations.<br><span class="muted">' + esc(d.authority_note || '') + '</span></div>';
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
