// Obsession console: lists installed oficios, runs the CLI (kernel or oficio) and streams its JSONL events as SSE.
// Usage: node gui/server.mjs [--port 7777]   |   node gui/server.mjs --check
import http from 'node:http';
import { spawn } from 'node:child_process';
import { readFileSync, writeFileSync, existsSync, mkdirSync, statSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, '..');
const EXE = process.platform === 'win32' ? 'obsession.exe' : 'obsession';
// Newest build wins: a stale release binary may predate the current oficio code.
const BIN = process.env.OBSESSION_BIN
  || [join(ROOT, 'target/release', EXE), join(ROOT, 'target/debug', EXE)].filter(existsSync)
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
const RUNS = join(ROOT, 'runs/gui');
const SAMPLES = HERE; // sample-<oficio>.json ships with the repo so a fresh clone has something to show

// Same source the CLI loads: every oficios/<dir>/obsession-package.json.
export function oficios(dir = join(ROOT, 'oficios')) {
  return readdirSync(dir, { withFileTypes: true }).filter(d => d.isDirectory())
    .map(d => join(dir, d.name, 'obsession-package.json')).filter(existsSync)
    .map(f => {
      const p = JSON.parse(readFileSync(f, 'utf8')), o = p.oficio || {};
      return { id: o.id || p.name, version: p.version, description: p.description, roles: o.roles || {},
        mcp: Object.keys(p.mcp_servers || {}), experts: p.experts || [], skills: p.skills || [],
        max_rounds: o.max_rounds, recheck: o.recheck || [] };
    });
}

// The kernel's laws are doc comments in the core; showing them with file:line keeps the UI honest.
export function laws(dir = join(ROOT, 'crates/core/src')) {
  return readdirSync(dir).filter(f => f.endsWith('.rs')).flatMap(f =>
    readFileSync(join(dir, f), 'utf8').split(/\r?\n/).flatMap((l, i) => {
      const m = l.match(/\/\/\/?\s*Law:\s*(.+)/);
      return m ? [{ text: m[1].replace(/\s+—.*$/, '').trim(), file: `crates/core/src/${f}`, line: i + 1 }] : [];
    }));
}

// A checkpoint has the same draft/verdict as a report but keeps items unsplit.
export function toReport(c) {
  if (c.verified) return c;
  const by = s => c.all_items.filter(i => i.status?.state === s);
  return { oficio_id: c.oficio_id, encargo: c.encargo, contract: c.contract, draft: c.draft, verdict: c.verdict,
    verified: by('verified'), unverified: [...by('failed'), ...by('pending')], blocked: by('blocked'), rounds: c.round };
}

if (process.argv.includes('--check')) {
  const list = oficios();
  assert.ok(list.some(o => o.id === 'investigar'), 'investigar is discovered from oficios/');
  assert.ok(laws().length >= 3, 'kernel laws are found in the core');
  const r = toReport(JSON.parse(readFileSync(join(SAMPLES, 'sample-investigar.json'), 'utf8')));
  assert.ok(r.verified.length > 0 && r.draft.answer, 'sample report has verified items and an answer');
  assert.equal(toReport(r), r, 'reports pass through unchanged');
  console.log(`ok: ${list.length} oficio(s), ${laws().length} laws, sample ${r.verified.length} verified`);
  process.exit(0);
}

function run(req, res, oficio, q) {
  res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' });
  const send = (event, data) => res.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
  if (!BIN) return send('fail', { error: 'No binary found: run `cargo build --release` or set OBSESSION_BIN.' }), res.end();
  const kernel = oficio === 'kernel';
  const args = kernel ? ['run', q] : ['oficio', 'run', oficio, q];
  const child = spawn(BIN, args, { cwd: ROOT, stdio: ['ignore', 'pipe', 'pipe'] });
  let out = '', buf = '', tail = [];
  child.stdout.on('data', d => (out += d));
  child.stderr.on('data', d => {
    buf += d;
    const lines = buf.split(/\r?\n/);
    buf = lines.pop();
    for (const line of lines.filter(Boolean)) {
      tail = [...tail.slice(-20), line];
      try { send('step', JSON.parse(line)); } catch { send('log', line); }
    }
  });
  child.on('error', e => (send('fail', { error: e.message }), res.end()));
  child.on('close', code => {
    if (kernel) {
      if (code === 0) send('answer', { text: out.trim() }); else send('fail', { error: `Kernel exited with code ${code}`, tail });
      return res.end();
    }
    try {
      const report = JSON.parse(out);
      mkdirSync(RUNS, { recursive: true });
      writeFileSync(join(RUNS, `last-${oficio}.json`), out);
      send('report', report);
    } catch {
      send('fail', { error: `The oficio exited with code ${code} without a report`, tail });
    }
    res.end();
  });
  req.on('close', () => child.exitCode === null && child.kill());
}

const json = (res, v) => (res.writeHead(200, { 'content-type': 'application/json' }), res.end(JSON.stringify(v)));
const port = Number(process.argv[process.argv.indexOf('--port') + 1]) || 7777;
http.createServer((req, res) => {
  const url = new URL(req.url, 'http://localhost');
  const id = url.searchParams.get('oficio');
  // Only ids the catalog knows reach spawn() or a file path.
  const known = id === 'kernel' || oficios().some(o => o.id === id);
  if (url.pathname === '/') {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    return res.end(readFileSync(join(HERE, 'index.html')));
  }
  const css = url.pathname.match(/^\/(tokens|base|console)\.css$/);
  if (css) {
    res.writeHead(200, { 'content-type': 'text/css; charset=utf-8' });
    return res.end(readFileSync(join(HERE, `${css[1]}.css`)));
  }
  if (url.pathname === '/api/oficios') return json(res, { oficios: oficios(), laws: laws(), binary: !!BIN });
  if (url.pathname === '/api/run' && known && url.searchParams.get('q')?.trim()) return run(req, res, id, url.searchParams.get('q').trim());
  if (url.pathname === '/api/replay' && known && id !== 'kernel') {
    const file = [join(RUNS, `last-${id}.json`), join(SAMPLES, `sample-${id}.json`)].find(existsSync);
    if (!file) return res.writeHead(404).end();
    return json(res, toReport(JSON.parse(readFileSync(file, 'utf8'))));
  }
  res.writeHead(404).end();
}).listen(port, '127.0.0.1', () => console.log(`Obsession console at http://localhost:${port}  (binary: ${BIN ?? 'not found'})`));
