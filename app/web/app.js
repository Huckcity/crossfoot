// Crossfoot browser validator: the page. The engine runs in a Web Worker (worker.js); this module handles files,
// progress, the report frame (frame.js) and the fact, facts and validation panels.
import { frameDocument } from './frame.js?v=__V__';
import { explain } from './explain.js?v=__V__';

const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const TICK = '<svg class="tm ok" viewBox="0 0 18 16" aria-hidden="true"><path d="M1.5 8.5 C3.5 9.5 5 11.5 6.2 14 C8.5 8.5 12 4.5 16.5 1.5" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/></svg>';
const CROSS = '<svg class="tm bad" viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 2.5 L13.5 13.5 M13.5 2.5 L2.5 13.5" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/></svg>';
const MIRROR = new URL('/tax/', location.href).href;
const PAGE = 300;
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const BAD = new Set(['error', 'inconsistency', 'fatal']);

const state = {
  worker: null,
  files: [],
  result: null,
  reports: [],
  doc: 0,
  frameUrl: null,
  frameReady: false,
  fit: null,
  selected: -1,
  filtered: [],
  limit: PAGE,
  byOrd: new Map(), // `${doc}:${ord}` → fact index
};

// ---------------------------------------------------------------- formatting

function fmtDate(iso, endOfDay) {
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:T(\d{2}):(\d{2}):(\d{2}))?/.exec(iso || '');
  if (!m) return iso || '';
  let d = new Date(Date.UTC(+m[1], +m[2] - 1, +m[3]));
  const midnight = !m[4] || (m[4] === '00' && m[5] === '00' && m[6] === '00');
  if (endOfDay && midnight && m[4]) d = new Date(d.getTime() - 86400000);
  const s = `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
  return midnight ? s : `${s} ${m[4]}:${m[5]}`;
}

/** Engine period keys: "d:<start>/<end>", "i:<instant>", "f" (forever). Ends and instants are exclusive midnights. */
function fmtPeriod(p) {
  if (!p) return '';
  if (p === 'f' || p.startsWith('f')) return 'Forever';
  const [k, rest = ''] = [p.slice(0, 1), p.slice(2)];
  if (k === 'i') return `At ${fmtDate(rest, true)}`;
  if (k === 'd') {
    const [a, b] = rest.split('/');
    return `${fmtDate(a, false)} to ${fmtDate(b, true)}`;
  }
  return p;
}

function fmtNumber(v) {
  const m = /^(-?)(\d+)(\.\d+)?$/.exec(String(v).trim());
  if (!m) return v;
  return m[1] + m[2].replace(/\B(?=(\d{3})+(?!\d))/g, ',') + (m[3] || '');
}

function fmtValue(f) {
  if (f.nil) return '<span class="nil">nil</span>';
  if (f.numeric) return `${esc(fmtNumber(f.value))}${f.unit ? ` <span class="unit">${esc(f.unit)}</span>` : ''}`;
  const t = f.value.length > 140 ? f.value.slice(0, 140) + '…' : f.value;
  return t ? `<span class="clamp">${esc(t)}</span>` : '<span class="nil">empty</span>';
}

const clean = (s) => String(s ?? '').replaceAll('file:///upload/', '');
const plural = (n, one, many = one + 's') => `${n.toLocaleString('en-GB')} ${n === 1 ? one : many}`;

function say(text) {
  $('live').textContent = text;
}

// ---------------------------------------------------------------- states

function show(which) {
  for (const id of ['empty', 'loading', 'failed', 'results']) $(id).hidden = id !== which;
  document.body.dataset.state = which;
}

function reset() {
  if (state.worker) state.worker.terminate();
  state.worker = null;
  if (state.frameUrl) URL.revokeObjectURL(state.frameUrl);
  state.frameUrl = null;
  state.result = null;
  state.selected = -1;
  $('frame').src = 'about:blank';
  $('file').value = '';
  show('empty');
  document.title = 'Browser validator: check an iXBRL filing on your computer | Crossfoot';
  $('pick').focus();
}

function fail(message) {
  if (state.worker) state.worker.terminate();
  state.worker = null;
  $('failed-msg').textContent = message;
  show('failed');
  say(`The file could not be checked. ${message}`);
  document.querySelector('#failed [data-action=another]').focus();
}

// ---------------------------------------------------------------- loading

const STEP_ORDER = ['engine', 'read', 'fetch', 'validate'];

function setStep(step, extra) {
  const at = STEP_ORDER.indexOf(step);
  for (const li of $('steps').children) {
    const i = STEP_ORDER.indexOf(li.dataset.step);
    li.className = i < at ? 'done' : i === at ? 'now' : '';
    li.querySelector('.st').innerHTML = i < at ? TICK : '';
  }
  if (extra != null) $('fetch-count').textContent = extra;
}

function progress(m) {
  const fetchLabel = () => `${plural(m.fetched, 'file')}${m.failed ? `, ${m.failed} unavailable` : ''}`;
  if (m.phase === 'engine') setStep('engine');
  else if (m.phase === 'read') setStep('read');
  else if (m.phase === 'discover' || m.phase === 'fetch') {
    setStep('fetch', fetchLabel());
    const total = m.fetched + m.failed + m.queued + 1;
    $('meter').style.width = `${Math.min(96, Math.round(((m.fetched + m.failed) / total) * 100))}%`;
    if (m.current) $('current').textContent = m.current;
  } else if (m.phase === 'done') {
    setStep('validate', fetchLabel());
    $('meter').style.width = '100%';
    $('current').textContent = ' ';
  }
}

async function openFiles(fileList) {
  const files = [...fileList].filter((f) => f.size > 0);
  if (!files.length) return;
  const main = files.find((f) => /\.(x?html?|zip|xbri|xbr)$/i.test(f.name)) || files.find((f) => /\.(xbrl|xml)$/i.test(f.name));
  if (!main) {
    fail(`${files[0].name} is not a filing Crossfoot opens here. Choose an iXBRL report (.html, .xhtml), a report package (.zip, .xbri) or an XBRL instance (.xbrl, .xml).`);
    return;
  }
  if (state.worker) state.worker.terminate();
  state.files = files;
  $('loading-name').textContent = main.name;
  $('meter').style.width = '0%';
  $('current').textContent = ' ';
  setStep('engine', '');
  show('loading');
  say(`Checking ${main.name}.`);
  document.title = `Checking ${main.name} | Crossfoot`;
  const payload = await Promise.all(files.map(async (f) => ({ name: f.name, bytes: await f.arrayBuffer() })));
  const worker = new Worker(new URL('./worker.js?v=__V__', import.meta.url), { type: 'module' });
  state.worker = worker;
  worker.onmessage = (e) => {
    if (state.worker !== worker) return;
    const m = e.data;
    if (m.type === 'progress') progress(m);
    else if (m.type === 'error') fail(`The engine stopped: ${m.message}. If this keeps happening with this file, send it to support@crossfoot.dev only if you are free to share it.`);
    else if (m.type === 'result') {
      worker.terminate();
      state.worker = null;
      done(m, main.name);
    }
  };
  worker.onerror = (e) => {
    if (state.worker === worker) fail(`The engine could not start in this browser (${e.message || 'worker error'}). Crossfoot needs a current Chrome, Edge, Firefox or Safari.`);
  };
  worker.postMessage({ type: 'open', files: payload, mirror: MIRROR }, payload.map((p) => p.bytes));
}

// ---------------------------------------------------------------- results

function done(m, name) {
  const r = m.result;
  if (!r.facts.length && !r.dts_documents && r.kind !== 'Taxonomy') {
    const first = r.diagnostics.find((d) => BAD.has(d.severity));
    fail(first ? `${clean(first.message)} (${first.code}). ${explain(first.code)}`.trim() : `${name} has no XBRL facts and no taxonomy reference. Is it an Inline XBRL report?`);
    return;
  }
  state.result = r;
  state.reports = m.reports;
  state.meta = m;
  state.byOrd = new Map();
  r.facts.forEach((f, i) => {
    f.i = i;
    if (f.ord >= 0) state.byOrd.set(`${f.doc}:${f.ord}`, i);
    f.search = `${f.label} ${f.prefix} ${f.concept} ${f.value} ${f.dims.map((d) => d.join(' ')).join(' ')}`.toLowerCase();
  });
  const errors = r.diagnostics.filter((d) => BAD.has(d.severity));
  const warnings = r.diagnostics.filter((d) => d.severity === 'warning');
  state.errors = errors.length;
  state.warnings = warnings.length;

  $('res-name').textContent = name;
  const kind = { Inline: 'Inline XBRL report', Instance: 'XBRL instance', Taxonomy: 'Taxonomy' }[r.kind] || r.kind;
  const extra = state.files.length > 1 ? `, with ${plural(state.files.length - 1, 'other file')}` : '';
  $('res-sub').textContent = `${kind}${extra}. Checked in this browser on ${fmtDate(new Date().toISOString().slice(0, 10))} against XBRL 2.1, Dimensions 1.0${r.kind === 'Inline' ? ', Inline XBRL 1.1' : ''} and calculations.`;

  summary(r, m, errors.length, warnings.length);
  filtersInit(r);
  renderFacts(true);
  renderIssues(r);
  $('n-facts').textContent = r.facts.length.toLocaleString('en-GB');
  $('n-issues').textContent = errors.length ? errors.length.toLocaleString('en-GB') : warnings.length ? warnings.length.toLocaleString('en-GB') : '';
  $('n-issues').className = errors.length ? 'count bad' : 'count';
  $('pane-fact').innerHTML = '<p class="hint">Click a tagged figure in the report, or a row in Facts, to read its fact here.</p>';

  // report documents
  const sel = $('doc-select');
  sel.innerHTML = state.reports.map((d, i) => `<option value="${i}">${esc(d.name)}</option>`).join('');
  sel.hidden = state.reports.length < 2;
  const hasFrame = r.kind === 'Inline' && state.reports.length > 0;
  $('frame').hidden = !hasFrame;
  $('viewer-note').hidden = !hasFrame;
  $('no-frame').hidden = hasFrame;
  $('work').classList.toggle('no-report', !hasFrame);
  if (!hasFrame) $('no-frame').innerHTML = `<p>${r.kind === 'Instance' ? 'An XBRL instance is data only: there is no report page to show. Its facts are listed alongside.' : 'There is no report page to show for this file.'}</p>`;
  else loadDoc(0);

  show('results');
  selectTab(errors.length ? 'issues' : 'facts', false);
  document.title = `${errors.length ? `${errors.length} errors` : 'Valid'}: ${name} | Crossfoot`;
  say(`${name}: ${errors.length ? plural(errors.length, 'error') : 'no errors'}, ${plural(r.facts.length, 'fact')}.`);
  $('res-name').setAttribute('tabindex', '-1');
  $('res-name').focus({ preventScroll: true });
}

function summary(r, m, nErr, nWarn) {
  const verdict = nErr
    ? `<span class="v-bad">${CROSS} ${plural(nErr, 'error')}</span>`
    : `<span class="v-ok">${TICK} Valid</span>`;
  const verdictNote = nErr ? 'Does not agree: see Validation' : nWarn ? plural(nWarn, 'warning') : 'No errors or inconsistencies';
  const secs = m.millis / 1000;
  const cells = [
    ['Verdict', verdict, verdictNote, 'verdict'],
    ['Facts', r.facts.length.toLocaleString('en-GB'), r.footnotes ? plural(r.footnotes, 'footnote') : ''],
    ['Contexts', r.contexts.toLocaleString('en-GB'), r.units ? plural(r.units, 'unit') : ''],
    ['Taxonomy documents', r.dts_documents.toLocaleString('en-GB'), m.fetched ? `${m.fetched.toLocaleString('en-GB')} fetched` : 'none fetched'],
    ['Concepts', r.concepts.toLocaleString('en-GB'), ''],
    ['Time', `${secs < 10 ? secs.toFixed(1) : Math.round(secs)} s`, `engine ${(r.millis / 1000).toFixed(2)} s`],
  ];
  $('summary').innerHTML = cells.map(([k, v, note, cls]) => `<div class="${cls || ''}"><dt>${k}</dt><dd><span class="fig">${v}</span>${note ? `<span class="note">${esc(note)}</span>` : ''}</dd></div>`).join('');
}

// ---------------------------------------------------------------- frame

function loadDoc(i) {
  state.doc = i;
  state.frameReady = false;
  const d = state.reports[i];
  if (state.frameUrl) URL.revokeObjectURL(state.frameUrl);
  const { url } = frameDocument(new Uint8Array(d.bytes), d.name);
  state.frameUrl = url;
  $('frame').src = url;
  $('doc-select').value = String(i);
}

function toFrame(msg) {
  const w = $('frame').contentWindow;
  if (w && state.frameReady) w.postMessage(msg, '*');
}

function markErrors() {
  const ords = state.result.facts.filter((f) => f.doc === state.doc && f.diags.length && f.ord >= 0).map((f) => f.ord);
  toFrame({ cf: 'errors', ords });
}

window.addEventListener('message', (e) => {
  if (e.source !== $('frame').contentWindow || !state.result) return;
  const m = e.data || {};
  if (m.cf === 'ready') {
    state.frameReady = true;
    markErrors();
    if (state.fit == null) state.fit = $('frame').clientWidth < 640;
    toFrame({ cf: 'fit', on: state.fit });
    const f = state.result.facts[state.selected];
    if (f && f.doc === state.doc) toFrame({ cf: 'select', ord: f.ord, scroll: true });
  } else if (m.cf === 'fact') {
    const i = state.byOrd.get(`${state.doc}:${m.ord}`);
    if (i != null) openFact(i, { fromFrame: true });
  } else if (m.cf === 'fit') {
    const b = $('fit');
    b.hidden = !m.wide;
    b.textContent = state.fit ? 'Actual size' : 'Fit to width';
    b.setAttribute('aria-pressed', String(!!state.fit));
  } else if (m.cf === 'key' && m.key === '/') {
    focusSearch();
  }
});

// ---------------------------------------------------------------- tabs

const TABS = ['fact', 'facts', 'issues'];

function selectTab(name, focus = true) {
  for (const t of TABS) {
    const tab = $(`tab-${t}`);
    const on = t === name;
    tab.setAttribute('aria-selected', String(on));
    tab.tabIndex = on ? 0 : -1;
    $(`pane-${t}`).hidden = !on;
  }
  if (focus) $(`tab-${name}`).focus();
}

document.querySelector('.tabs').addEventListener('click', (e) => {
  const b = e.target.closest('[role=tab]');
  if (b) selectTab(b.id.slice(4));
});
document.querySelector('.tabs').addEventListener('keydown', (e) => {
  const cur = TABS.findIndex((t) => $(`tab-${t}`).getAttribute('aria-selected') === 'true');
  let next = -1;
  if (e.key === 'ArrowRight') next = (cur + 1) % TABS.length;
  else if (e.key === 'ArrowLeft') next = (cur + TABS.length - 1) % TABS.length;
  else if (e.key === 'Home') next = 0;
  else if (e.key === 'End') next = TABS.length - 1;
  if (next >= 0) {
    e.preventDefault();
    selectTab(TABS[next]);
  }
});

// ---------------------------------------------------------------- fact panel

function openFact(i, { fromFrame = false, focus = false } = {}) {
  const r = state.result;
  const f = r.facts[i];
  if (!f) return;
  state.selected = i;
  if (f.ord >= 0 && state.reports.length) {
    if (f.doc !== state.doc && state.reports[f.doc]) loadDoc(f.doc);
    else toFrame({ cf: 'select', ord: f.ord, scroll: !fromFrame, smooth: true });
  }
  for (const tr of $('rows').querySelectorAll('tr.sel')) tr.classList.remove('sel');
  $('rows').querySelector(`tr[data-i="${i}"]`)?.classList.add('sel');

  const dims = f.dims.length
    ? `<ul class="dims">${f.dims.map(([d, m]) => `<li><span class="dim">${esc(d)}</span><span class="mem">${esc(m)}</span></li>`).join('')}</ul>`
    : '<span class="muted">None (the default for every dimension)</span>';
  const ns = f.concept.startsWith('{') ? f.concept.slice(1, f.concept.indexOf('}')) : '';
  const issues = f.diags.map((k) => r.diagnostics[k]);
  const pos = f.ord >= 0 ? state.result.facts.filter((g) => g.doc === f.doc && g.ord >= 0) : [];
  pos.sort((a, b) => a.ord - b.ord);
  const at = pos.findIndex((g) => g.i === i);
  const nav = at >= 0
    ? `<div class="fact-nav"><button type="button" class="btn ghost small" data-go="${pos[at - 1]?.i ?? ''}" ${at > 0 ? '' : 'disabled'}>Previous in report</button><span class="small">${(at + 1).toLocaleString('en-GB')} of ${pos.length.toLocaleString('en-GB')}</span><button type="button" class="btn ghost small" data-go="${pos[at + 1]?.i ?? ''}" ${at < pos.length - 1 ? '' : 'disabled'}>Next in report</button></div>`
    : '';
  const rows = [
    ['Concept', `<code class="concept">${esc(f.prefix)}</code>${ns ? `<span class="ns">${esc(ns)}</span>` : ''}`],
    ['Shown in the report', f.display ? `<span class="shown-text">${esc(f.display.length > 400 ? f.display.slice(0, 400) + '…' : f.display)}</span>` : '<span class="muted">Not displayed (hidden fact or XML instance)</span>'],
    ['Value', f.nil ? '<span class="nil">nil</span>' : `<span class="${f.numeric ? 'fig' : 'text-val'}">${esc(f.numeric ? f.value : f.value.length > 1200 ? f.value.slice(0, 1200) + '…' : f.value) || '<span class="muted">empty</span>'}</span>`],
    ['Period', esc(fmtPeriod(f.period))],
    ['Dimensions', dims],
    f.numeric ? ['Unit', f.unit ? `<code>${esc(f.unit)}</code>${f.unit_id && f.unit_id !== f.unit ? ` <span class="muted">(unit id ${esc(f.unit_id)})</span>` : ''}` : '<span class="muted">None</span>'] : null,
    f.numeric ? ['Decimals', f.decimals ? `<code>${esc(f.decimals)}</code> <span class="muted">${decimalsNote(f.decimals)}</span>` : '<span class="muted">Not stated</span>'] : null,
    ['Context', `<code>${esc(f.context)}</code>`],
    f.id ? ['Fact id', `<code>${esc(f.id)}</code>`] : null,
    state.reports.length > 1 ? ['Document', esc(state.reports[f.doc]?.name || '')] : null,
  ].filter(Boolean);

  $('pane-fact').innerHTML = `
    <article class="fact${issues.length ? ' has-err' : ''}">
      <h2>${esc(f.label)}</h2>
      ${f.numeric && !f.nil ? `<p class="fact-figure"><span class="fig">${esc(fmtNumber(f.value))}</span> <span class="unit">${esc(f.unit)}</span></p>` : ''}
      ${issues.length ? `<ul class="fact-issues">${issues.map((d) => `<li>${CROSS}<span><code>${esc(d.code)}</code> ${esc(clean(d.message))}</span></li>`).join('')}</ul>` : `<p class="fact-ok">${TICK} No errors on this fact.</p>`}
      <dl class="kv">${rows.map(([k, v]) => `<dt>${k}</dt><dd>${v}</dd>`).join('')}</dl>
      ${nav}
    </article>`;
  selectTab('fact', false);
  if (fromFrame && window.matchMedia('(max-width: 980px)').matches) $('panel').scrollIntoView({ block: 'start', behavior: 'smooth' });
  if (focus) $('pane-fact').focus({ preventScroll: true });
  say(`${f.label}: ${f.nil ? 'nil' : f.numeric ? fmtNumber(f.value) + ' ' + f.unit : f.value.slice(0, 80)}, ${fmtPeriod(f.period)}.`);
}

function decimalsNote(d) {
  if (d === 'INF') return 'exact';
  const n = +d;
  if (n === 0) return 'rounded to units';
  if (n < 0) return `rounded to ${Math.pow(10, -n).toLocaleString('en-GB')}s`;
  return `${n} decimal place${n === 1 ? '' : 's'}`;
}

$('pane-fact').addEventListener('click', (e) => {
  const b = e.target.closest('[data-go]');
  if (b && b.dataset.go !== '') openFact(+b.dataset.go);
});

// ---------------------------------------------------------------- facts table

function filtersInit(r) {
  const periods = [...new Set(r.facts.map((f) => f.period))].sort();
  $('f-period').innerHTML = `<option value="">All periods</option>` + periods.map((p) => `<option value="${esc(p)}">${esc(fmtPeriod(p))}</option>`).join('');
  const dims = [...new Set(r.facts.flatMap((f) => f.dims.map((d) => d[0])))].sort();
  $('f-dim').innerHTML = `<option value="">Any</option><option value="-">No dimensions</option>` + dims.map((d) => `<option value="${esc(d)}">${esc(d)}</option>`).join('');
  $('q').value = '';
  $('f-err').checked = false;
  $('f-err').disabled = !r.facts.some((f) => f.diags.length);
  $('f-err').parentElement.classList.toggle('off', $('f-err').disabled);
  document.querySelector('.facts-table').classList.toggle('no-errs', $('f-err').disabled);
}

function renderFacts(resetLimit) {
  const r = state.result;
  if (!r) return;
  if (resetLimit) state.limit = PAGE;
  const q = $('q').value.trim().toLowerCase();
  const terms = q ? q.split(/\s+/) : [];
  const period = $('f-period').value;
  const dim = $('f-dim').value;
  const onlyErr = $('f-err').checked;
  state.filtered = r.facts.filter((f) => {
    if (period && f.period !== period) return false;
    if (dim === '-' && f.dims.length) return false;
    if (dim && dim !== '-' && !f.dims.some((d) => d[0] === dim)) return false;
    if (onlyErr && !f.diags.length) return false;
    return terms.every((t) => f.search.includes(t));
  });
  const list = state.filtered.slice(0, state.limit);
  $('rows').innerHTML = list.length
    ? list.map((f) => `<tr tabindex="0" data-i="${f.i}"${f.i === state.selected ? ' class="sel"' : ''}>
      <td class="mk">${f.diags.length ? CROSS : ''}</td>
      <th scope="row"><span class="lbl">${esc(f.label)}</span>${f.dims.length ? `<span class="dimline">${esc(f.dims.map((d) => d[1]).join(', '))}</span>` : ''}<span class="perline">${esc(fmtPeriod(f.period))}</span></th>
      <td class="per">${esc(fmtPeriod(f.period))}</td>
      <td class="num${f.numeric ? '' : ' txt'}">${fmtValue(f)}</td></tr>`).join('')
    : `<tr><td colspan="4" class="none">No facts match. <button type="button" class="linkish" data-action="clear">Clear the filters</button></td></tr>`;
  const n = state.filtered.length;
  $('shown').textContent = n === r.facts.length ? `${plural(n, 'fact')}, in report order.` : `${n.toLocaleString('en-GB')} of ${plural(r.facts.length, 'fact')} match.`;
  $('more').hidden = n <= state.limit;
  $('more').textContent = `Show ${Math.min(PAGE, n - state.limit).toLocaleString('en-GB')} more`;
}

function focusSearch() {
  if (!state.result) return;
  selectTab('facts', false);
  $('q').focus();
  $('q').select();
}

let qTimer = 0;
$('q').addEventListener('input', () => {
  clearTimeout(qTimer);
  qTimer = setTimeout(() => renderFacts(true), 90);
});
$('q').addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && $('q').value) {
    $('q').value = '';
    renderFacts(true);
  } else if (e.key === 'Enter' || e.key === 'ArrowDown') {
    const first = $('rows').querySelector('tr[data-i]');
    if (first) {
      e.preventDefault();
      first.focus();
    }
  }
});
for (const id of ['f-period', 'f-dim', 'f-err']) $(id).addEventListener('change', () => renderFacts(true));
$('more').addEventListener('click', () => {
  state.limit += PAGE;
  renderFacts(false);
});
$('rows').addEventListener('click', (e) => {
  if (e.target.closest('[data-action=clear]')) {
    $('q').value = '';
    $('f-period').value = '';
    $('f-dim').value = '';
    $('f-err').checked = false;
    renderFacts(true);
    return;
  }
  const tr = e.target.closest('tr[data-i]');
  if (tr) openFact(+tr.dataset.i);
});
$('rows').addEventListener('keydown', (e) => {
  const tr = e.target.closest('tr[data-i]');
  if (!tr) return;
  if (e.key === 'Enter' || e.key === ' ') {
    e.preventDefault();
    openFact(+tr.dataset.i, { focus: true });
  } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    const sib = e.key === 'ArrowDown' ? tr.nextElementSibling : tr.previousElementSibling;
    if (sib?.dataset.i) sib.focus();
    else if (e.key === 'ArrowUp') $('q').focus();
  }
});

// ---------------------------------------------------------------- validation panel

function renderIssues(r) {
  const groups = new Map();
  r.diagnostics.forEach((d, k) => {
    if (d.severity === 'info') return;
    const g = groups.get(d.code) || { code: d.code, severity: d.severity, items: [] };
    if (BAD.has(d.severity)) g.severity = d.severity;
    g.items.push({ ...d, k });
    groups.set(d.code, g);
  });
  const list = [...groups.values()].sort((a, b) => (BAD.has(b.severity) - BAD.has(a.severity)) || b.items.length - a.items.length);
  const nErr = r.diagnostics.filter((d) => BAD.has(d.severity)).length;
  const head = nErr
    ? `<p class="verdict-line bad">${CROSS} ${plural(nErr, 'error')} in ${plural(list.filter((g) => BAD.has(g.severity)).length, 'rule')}. Facts with errors are outlined in red in the report.</p>`
    : `<p class="verdict-line ok">${TICK} No errors or inconsistencies.</p>`;
  const checked = `<p class="small checked">Checked: XBRL 2.1 instance and taxonomy rules, XML Schema validity of facts, Dimensions 1.0, ${r.kind === 'Inline' ? 'Inline XBRL 1.1 and its transformation registry, ' : ''}and XBRL 2.1 calculations. Not checked here: filing rules (ESEF, UK FRC/HMRC), Formula assertions.</p>`;
  const body = list.map((g) => {
    const why = explain(g.code);
    const shown = g.items.slice(0, 60);
    return `<section class="issue ${BAD.has(g.severity) ? 'bad' : 'warn'}">
      <h3><code>${esc(g.code)}</code><span class="sev">${esc(sevName(g.severity))}${g.items.length > 1 ? `, ${g.items.length.toLocaleString('en-GB')} times` : ''}</span></h3>
      ${why ? `<p class="why">${esc(why)}</p>` : ''}
      <ol class="msgs">${shown.map((d) => `<li><span class="msg">${esc(clean(d.message))}</span>${where(d)}</li>`).join('')}</ol>
      ${g.items.length > shown.length ? `<p class="small">And ${(g.items.length - shown.length).toLocaleString('en-GB')} more like these.</p>` : ''}
    </section>`;
  }).join('');
  $('pane-issues').innerHTML = head + body + checked;
}

function sevName(s) {
  return { error: 'Error', inconsistency: 'Inconsistency', warning: 'Warning', fatal: 'Error' }[s] || s;
}

function where(d) {
  const facts = d.facts || [];
  const bits = [];
  if (facts.length) {
    const r = state.result;
    bits.push(...facts.slice(0, 4).map((i) => `<button type="button" class="linkish" data-fact="${i}">${esc(r.facts[i].label)}${r.facts[i].period ? `, ${esc(fmtPeriod(r.facts[i].period))}` : ''}</button>`));
    if (facts.length > 4) bits.push(`<span class="muted">and ${facts.length - 4} more</span>`);
  }
  if (d.line && !facts.length) {
    const file = d.doc >= 0 ? state.reports[d.doc]?.name || 'the report' : decodeURIComponent((d.uri || '').split('/').pop() || '');
    bits.push(`<span class="loc">${esc(file)} line ${d.line}${d.line === 1 && d.col > 1 ? `, column ${d.col}` : ''}</span>`);
  }
  return bits.length ? `<span class="where">${bits.join(' ')}</span>` : '';
}

$('pane-issues').addEventListener('click', (e) => {
  const b = e.target.closest('[data-fact]');
  if (b) openFact(+b.dataset.fact, { focus: true });
});

// ---------------------------------------------------------------- files in

$('pick').addEventListener('click', (e) => {
  e.stopPropagation();
  $('file').click();
});
$('drop').addEventListener('click', (e) => {
  if (e.target.closest('a, button, code')) return;
  $('file').click();
});
$('file').addEventListener('change', () => openFiles($('file').files));
$('fit').addEventListener('click', () => {
  state.fit = !state.fit;
  toFrame({ cf: 'fit', on: state.fit });
});
$('doc-select').addEventListener('change', () => loadDoc(+$('doc-select').value));
for (const b of document.querySelectorAll('[data-action=another]')) b.addEventListener('click', reset);

let dragDepth = 0;
window.addEventListener('dragenter', (e) => {
  if (![...(e.dataTransfer?.types || [])].includes('Files')) return;
  dragDepth++;
  $('dropping').hidden = false;
});
window.addEventListener('dragleave', () => {
  dragDepth = Math.max(0, dragDepth - 1);
  if (!dragDepth) $('dropping').hidden = true;
});
window.addEventListener('dragover', (e) => e.preventDefault());
window.addEventListener('drop', (e) => {
  e.preventDefault();
  dragDepth = 0;
  $('dropping').hidden = true;
  if (e.dataTransfer?.files?.length) openFiles(e.dataTransfer.files);
});

document.addEventListener('keydown', (e) => {
  if (e.key !== '/' || e.ctrlKey || e.metaKey || e.altKey) return;
  const t = e.target;
  if (t.closest && t.closest('input, textarea, select, [contenteditable]')) return;
  if (!state.result || $('results').hidden) return;
  e.preventDefault();
  focusSearch();
});

show('empty');
// Warm the engine while the visitor picks a file: fetch the wasm into the HTTP cache.
setTimeout(() => fetch(new URL('./pkg/crossfoot_wasm_bg.wasm?v=__V__', import.meta.url)).catch(() => {}), 600);
