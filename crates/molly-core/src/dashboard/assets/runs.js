
const runs = JSON.parse(document.getElementById('runs-data').textContent || '[]');
function esc(s) {
  return String(s ?? '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');
}
function renderVerdictChart() {
  const el = document.getElementById('chart-verdicts');
  if (!runs.length) { el.innerHTML = '<p class="muted">No run data yet.</p>'; return; }
  const counts = { PASS: 0, FAIL: 0, OTHER: 0 };
  runs.forEach(r => { if (r.verdict === 'PASS') counts.PASS++; else if (r.verdict === 'FAIL') counts.FAIL++; else counts.OTHER++; });
  const total = runs.length;
  const segments = [
    { label: 'PASS', value: counts.PASS, color: '#22c55e' },
    { label: 'FAIL', value: counts.FAIL, color: '#ef4444' },
    { label: 'OTHER', value: counts.OTHER, color: '#f59e0b' }
  ];
  const R = 56, C = 2 * Math.PI * R;
  let offset = 0, circles = '', legend = '';
  segments.forEach(s => {
    if (!s.value) return;
    const len = (s.value / total) * C;
    circles += '<circle cx="80" cy="80" r="' + R + '" fill="none" stroke="' + s.color + '" stroke-width="18" stroke-dasharray="' + len + ' ' + (C - len) + '" stroke-dashoffset="' + (-offset) + '" transform="rotate(-90 80 80)"><title>' + s.label + ': ' + s.value + '</title></circle>';
    offset += len;
  });
  segments.forEach((s, i) => {
    const pct = Math.round((s.value / total) * 100);
    legend += '<g transform="translate(185, ' + (36 + i * 34) + ')"><rect width="12" height="12" rx="3" fill="' + s.color + '"/><text x="20" y="10" fill="#e6edf3" font-size="13" font-weight="600">' + s.label + '</text><text x="110" y="10" fill="#8b949e" font-size="13">' + s.value + ' (' + pct + '%)</text></g>';
  });
  el.innerHTML = '<svg viewBox="0 0 380 160" width="380" height="160"><circle cx="80" cy="80" r="' + R + '" fill="none" stroke="#1c2430" stroke-width="18"/>' + circles + '<text x="80" y="76" text-anchor="middle" fill="#e6edf3" font-size="20" font-weight="700">' + Math.round((counts.PASS/total)*100) + '%</text><text x="80" y="95" text-anchor="middle" fill="#8b949e" font-size="11">PASS RATE</text>' + legend + '</svg>';
}
function renderTokenChart() {
  const el = document.getElementById('chart-tokens');
  const slice = runs.slice(0, 8).reverse();
  if (!slice.length) { el.innerHTML = '<p class="muted">No run data yet.</p>'; return; }
  const max = Math.max(1, ...slice.map(r => (r.prompt_tokens || 0) + (r.completion_tokens || 0)));
  const W = 520, H = 170, padB = 34, barW = Math.min(44, Math.floor((W - 40) / slice.length) - 10);
  let bars = '';
  slice.forEach((r, i) => {
    const p = r.prompt_tokens || 0, c = r.completion_tokens || 0;
    const x = 24 + i * ((W - 40) / slice.length);
    const pH = Math.round((p / max) * (H - padB - 24));
    const cH = Math.round((c / max) * (H - padB - 24));
    const yBase = H - padB;
    bars += '<rect x="' + x + '" y="' + (yBase - pH) + '" width="' + barW + '" height="' + pH + '" fill="#38bdf8" rx="2"><title>' + esc(r.run_id) + ': ' + p + ' prompt tokens</title></rect>';
    bars += '<rect x="' + x + '" y="' + (yBase - pH - cH) + '" width="' + barW + '" height="' + cH + '" fill="#22c55e" rx="2"><title>' + esc(r.run_id) + ': ' + c + ' completion tokens</title></rect>';
    bars += '<text x="' + (x + barW/2) + '" y="' + (H - 12) + '" text-anchor="middle" fill="#8b949e" font-size="10">' + esc(String(r.run_id).slice(0, 10)) + '</text>';
  });
  el.innerHTML = '<svg viewBox="0 0 ' + W + ' ' + H + '" width="' + W + '" height="' + H + '">' + bars + '<g transform="translate(24,8)"><rect width="10" height="10" rx="2" fill="#38bdf8"/><text x="14" y="9" fill="#8b949e" font-size="11">Prompt</text><rect x="74" width="10" height="10" rx="2" fill="#22c55e"/><text x="88" y="9" fill="#8b949e" font-size="11">Completion</text></g></svg>';
}
function renderLatencyChart() {
  const el = document.getElementById('chart-latency');
  const slice = runs.slice(0, 6);
  if (!slice.length) { el.innerHTML = '<p class="muted">No run data yet.</p>'; return; }
  const max = Math.max(1, ...slice.map(r => r.wall_ms || 0));
  const H = 26 * slice.length + 14;
  let rowsSvg = '';
  slice.forEach((r, i) => {
    const w = r.wall_ms || 0;
    const bw = Math.max(4, Math.round((w / max) * 280));
    const y = 8 + i * 26;
    const color = r.verdict === 'PASS' ? '#22c55e' : r.verdict === 'FAIL' ? '#ef4444' : '#f59e0b';
    rowsSvg += '<text x="0" y="' + (y + 13) + '" fill="#e6edf3" font-size="11">' + esc(String(r.run_id).slice(0, 14)) + '</text>';
    rowsSvg += '<rect x="115" y="' + (y + 2) + '" width="' + bw + '" height="14" rx="4" fill="' + color + '" opacity="0.85"><title>' + esc(r.run_id) + ': ' + w + ' ms</title></rect>';
    rowsSvg += '<text x="' + (122 + bw) + '" y="' + (y + 13) + '" fill="#8b949e" font-size="11">' + w + ' ms · ' + (r.attempts || 0) + ' att</text>';
  });
  el.innerHTML = '<svg viewBox="0 0 520 ' + H + '" width="520" height="' + H + '">' + rowsSvg + '</svg>';
}
function renderChurnChart() {
  const el = document.getElementById('chart-churn');
  const slice = runs.slice(0, 6);
  if (!slice.length) { el.innerHTML = '<p class="muted">No run data yet.</p>'; return; }
  const max = Math.max(1, ...slice.map(r => Math.max(r.diff_added || 0, r.diff_removed || 0)));
  const H = 26 * slice.length + 14;
  let rowsSvg = '';
  slice.forEach((r, i) => {
    const add = r.diff_added || 0, rem = r.diff_removed || 0;
    const aw = Math.round((add / max) * 140), rw = Math.round((rem / max) * 140);
    const y = 8 + i * 26;
    rowsSvg += '<text x="0" y="' + (y + 13) + '" fill="#e6edf3" font-size="11">' + esc(String(r.run_id).slice(0, 14)) + '</text>';
    rowsSvg += '<rect x="' + (260 - rw) + '" y="' + (y + 3) + '" width="' + rw + '" height="12" rx="3" fill="#ef4444"><title>-' + rem + ' lines</title></rect>';
    rowsSvg += '<rect x="264" y="' + (y + 3) + '" width="' + aw + '" height="12" rx="3" fill="#22c55e"><title>+' + add + ' lines</title></rect>';
    rowsSvg += '<text x="415" y="' + (y + 13) + '" fill="#8b949e" font-size="11">+' + add + ' / -' + rem + '</text>';
  });
  el.innerHTML = '<svg viewBox="0 0 520 ' + H + '" width="520" height="' + H + '"><line x1="262" y1="4" x2="262" y2="' + (H - 4) + '" stroke="#2a3441"/>' + rowsSvg + '</svg>';
}
renderVerdictChart(); renderTokenChart(); renderLatencyChart(); renderChurnChart();
const searchInput = document.getElementById('run-search');
const verdictFilter = document.getElementById('verdict-filter');
if (verdictFilter) {
  const seen = new Set();
  for (const r of runs) {
    if (r.verdict) seen.add(r.verdict);
  }
  for (const v of ['PASS', 'FAIL', 'NOT_RUN']) {
    if (seen.has(v)) {
      const opt = document.createElement('option');
      opt.value = v;
      opt.textContent = v;
      verdictFilter.appendChild(opt);
    }
  }
  for (const v of seen) {
    if (!['PASS', 'FAIL', 'NOT_RUN'].includes(v)) {
      const opt = document.createElement('option');
      opt.value = v;
      opt.textContent = v;
      verdictFilter.appendChild(opt);
    }
  }
}
function applyFilter() {
  const q = (searchInput.value || '').toLowerCase();
  const v = verdictFilter.value;
  document.querySelectorAll('#runs-table tbody tr[data-verdict]').forEach(tr => {
    const matchText = !q || tr.dataset.text.includes(q);
    const matchV = !v || tr.dataset.verdict === v;
    tr.style.display = (matchText && matchV) ? '' : 'none';
  });
}
searchInput.addEventListener('input', applyFilter);
verdictFilter.addEventListener('change', applyFilter);
