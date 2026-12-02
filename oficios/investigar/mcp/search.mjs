// Adaptador de búsqueda: SearXNG propio (desarrollo y banco) o Tavily con la clave de la persona (demo).
// Motores fijados a los que respondieron en la medición del 2026-12-01 (design.md); google cse queda fuera a propósito.
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const ENGINES = 'brave,bing,yahoo,mojeek,yandex,crossref,openalex,semantic scholar';

const cache = new Map();
/** url -> título del resultado, para que `open` pueda buscar un artículo por título exacto. */
export const titles = new Map();

function diskPath(key) {
  const dir = process.env.SEARCH_CACHE_DIR;
  if (!dir) return null;
  const hash = createHash('sha256').update(key).digest('hex');
  return join(dir, `${hash}.json`);
}

async function searxng(query, limit) {
  const base = process.env.SEARXNG_URL || 'http://127.0.0.1:8888';
  const r = await fetch(`${base}/search?format=json&engines=${encodeURIComponent(ENGINES)}&q=${encodeURIComponent(query)}`, { signal: AbortSignal.timeout(20000) });
  if (!r.ok) { await r.body?.cancel(); return { blocked: `searxng ${r.status}` }; }
  const j = await r.json();
  const results = j.results.map((x) => ({ title: x.title || '', url: x.url, snippet: x.content || '' }));
  if (!results.length && j.unresponsive_engines?.length) return { blocked: j.unresponsive_engines.map(([e, why]) => `${e}: ${why}`).join('; ') };
  return { results };
}

async function tavily(query, limit) {
  const key = process.env.TAVILY_API_KEY;
  if (!key) return { blocked: 'falta TAVILY_API_KEY' };
  const r = await fetch('https://api.tavily.com/search', {
    method: 'POST',
    headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' },
    // search_depth fijo en basic: el modo automático puede pasar a advanced y cobrar el doble.
    body: JSON.stringify({ query, search_depth: 'basic', max_results: limit, auto_parameters: false }),
    signal: AbortSignal.timeout(20000),
  });
  // 429, 432, 433 y 434 son límites de uso: BLOCKED sin reintentar con otra identidad (requisito 4.4).
  if (!r.ok) { await r.body?.cancel(); return { blocked: `tavily ${r.status}` }; }
  const j = await r.json();
  return { results: j.results.map((x) => ({ title: x.title || '', url: x.url, snippet: x.content || '' })) };
}

/** Returns {results: [{title, url, snippet}]} (https only, deduped, <= limit) or {blocked}. */
export async function search(query, limit = 10, provider = process.env.SEARCH_PROVIDER || 'searxng') {
  const key = `${provider}\n${limit}\n${query}`;
  if (cache.has(key)) return cache.get(key);
  const dp = diskPath(key);
  if (dp && existsSync(dp)) {
    try {
      const saved = JSON.parse(readFileSync(dp, 'utf8'));
      cache.set(key, saved);
      if (saved.results) for (const x of saved.results) titles.set(x.url, x.title);
      return saved;
    } catch {
      // Fall through on corrupt cache entry
    }
  }
  let out;
  try {
    out = await (provider === 'tavily' ? tavily : searxng)(query, limit);
  } catch (e) {
    out = { blocked: `${provider}: ${e.name === 'TimeoutError' ? 'timeout' : e.message}` };
  }
  if (out.results) {
    const seen = new Set();
    out.results = out.results.filter((x) => x.url?.startsWith('https://') && !seen.has(x.url) && seen.add(x.url)).slice(0, limit);
    for (const x of out.results) titles.set(x.url, x.title);
  }
  if (!out.blocked) {
    cache.set(key, out);
    if (dp) {
      try {
        mkdirSync(process.env.SEARCH_CACHE_DIR, { recursive: true });
        writeFileSync(dp, JSON.stringify(out), 'utf8');
      } catch {
        // Ignore non-fatal disk cache write errors
      }
    }
  }
  return out;
}
