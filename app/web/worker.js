// The engine runs here, off the page's thread. Protocol:
//   page → worker  {type: 'open', files: [{name, bytes: ArrayBuffer}], mirror: '/tax/'}
//   worker → page  {type: 'progress', phase, fetched, failed, queued, round, current}
//                  {type: 'result', result, reports: [{uri, name, bytes}], fetched, failed: [uri], millis}
//                  {type: 'error', message}
// The filing is added to the engine in memory and never leaves this worker. Only the public taxonomy files the
// filing references are fetched, through the site's taxonomy mirror (/tax/<scheme>/<host>/<path>).
import init, { Session } from './pkg/crossfoot_wasm.js?v=__V__';

const CONCURRENCY = 8;
const MAX_ROUNDS = 60;
const REPORT = /\.(x?html?)$/i;
const PACKAGE = /\.(zip|xbri|xbr)$/i;
const INSTANCE = /\.(xbrl|xml)$/i;

let ready = null;

const uploadUri = (name) => 'file:///upload/' + name.split('/').map(encodeURIComponent).join('/');

function mirrorUrl(mirror, uri) {
  const m = /^(https?):\/\/(.+)$/.exec(uri);
  if (!m) return null;
  return mirror + m[1] + '/' + m[2];
}

async function fetchAll(session, uris, mirror, state, post) {
  const queue = uris.slice();
  state.queued = queue.length;
  async function one() {
    while (queue.length) {
      const uri = queue.shift();
      state.queued = queue.length;
      state.current = uri;
      const url = mirrorUrl(mirror, uri);
      let ok = false;
      for (let attempt = 0; attempt < 2 && !ok && url; attempt++) {
        try {
          const res = await fetch(url);
          if (res.ok) {
            session.add_document(uri, new Uint8Array(await res.arrayBuffer()));
            ok = true;
          } else if (res.status < 500) {
            break; // refused or not published: no point retrying
          }
        } catch {
          // network error: retry once
        }
      }
      if (ok) state.fetched++;
      else {
        state.failed.push(uri);
        session.mark_unavailable(uri);
      }
      post();
    }
  }
  await Promise.all(Array.from({ length: Math.min(CONCURRENCY, queue.length) }, one));
}

async function open(files, mirror) {
  const t0 = performance.now();
  if (!ready) ready = init({ module_or_path: new URL('./pkg/crossfoot_wasm_bg.wasm?v=__V__', import.meta.url) });
  postMessage({ type: 'progress', phase: 'engine', fetched: 0, failed: 0, queued: 0, round: 0 });
  await ready;
  const session = new Session();
  const named = files.map((f) => ({ ...f, uri: uploadUri(f.name) }));
  for (const f of named) session.add_document(f.uri, new Uint8Array(f.bytes));
  let entries = named.filter((f) => REPORT.test(f.name) || PACKAGE.test(f.name));
  if (!entries.length) entries = named.filter((f) => INSTANCE.test(f.name));
  if (!entries.length) entries = named.slice(0, 1);
  const entryJson = JSON.stringify(entries.map((f) => f.uri));

  const state = { fetched: 0, failed: [], queued: 0, round: 0, current: '' };
  let last = 0;
  const post = (force) => {
    const now = performance.now();
    if (!force && now - last < 80) return;
    last = now;
    postMessage({ type: 'progress', phase: 'fetch', fetched: state.fetched, failed: state.failed.length, queued: state.queued, round: state.round, current: state.current });
  };
  const seen = new Set();
  let result;
  for (;;) {
    state.round++;
    postMessage({ type: 'progress', phase: state.round === 1 ? 'read' : 'discover', fetched: state.fetched, failed: state.failed.length, queued: 0, round: state.round });
    result = JSON.parse(session.run(entryJson));
    if (!result.missing.length) break;
    const todo = result.missing.filter((u) => !seen.has(u));
    if (!todo.length || state.round >= MAX_ROUNDS) {
      for (const u of result.missing) session.mark_unavailable(u);
      continue;
    }
    todo.forEach((u) => seen.add(u));
    await fetchAll(session, todo, mirror, state, post);
    post(true);
  }
  postMessage({ type: 'progress', phase: 'done', fetched: state.fetched, failed: state.failed.length, queued: 0, round: state.round });

  const reports = [];
  const transfer = [];
  for (const [i, uri] of (result.documents || []).entries()) {
    const bytes = session.document_bytes(uri);
    if (!bytes) continue;
    const name = decodeURIComponent(uri.split('/').pop() || `document ${i + 1}`);
    reports.push({ uri, name, bytes: bytes.buffer });
    transfer.push(bytes.buffer);
  }
  session.free();
  postMessage({ type: 'result', result, reports, fetched: state.fetched, failed: state.failed, millis: performance.now() - t0, rounds: state.round }, transfer);
}

onmessage = (e) => {
  const m = e.data;
  if (m?.type !== 'open') return;
  open(m.files, m.mirror || '/tax/').catch((err) => postMessage({ type: 'error', message: String(err?.message || err) }));
};
