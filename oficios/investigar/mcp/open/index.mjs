// `open` por capas: la primera capa que devuelve texto útil gana; si ninguna, BLOCKED con el motivo, sin reintentar.
import { assertPublicHttps, Blocked, drop } from './guard.mjs';
import { isYouTube, looksLikeDoc, looksLikePdf, openDoc, openPdf, openYouTube, pdfToText } from './doc.mjs';
import { MIN_CHARS, openHtml } from './html.mjs';
import { openRendered } from './render.mjs';
import { isScholarly, openScholarly } from './scholar.mjs';
import { isArxiv, isGitHubFile, openArxiv, openGitHub, openJina } from './sources.mjs';

export const MAX_TEXT = 20000;
export const MAX_HEADINGS = 40;
const TTL = 10 * 60 * 1000;
const TRANSIENT_BLOCKED = new Set(['timeout', 'red', 'tiempo agotado']);
const cache = new Map();

const norm = (s) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/\s+/g, ' ').trim();

function scanMarkdownHeadings(text) {
  const out = [];
  let inFence = false;
  let offset = 0;
  const lines = text.split('\n');
  for (let i = 0; i < lines.length; i++) {
    const rawLine = lines[i];
    const line = rawLine.replace(/\r$/, '');
    if (/^\s*(?:```|~~~)/.test(line)) {
      inFence = !inFence;
      offset += rawLine.length + 1;
      continue;
    }
    if (!inFence) {
      const atx = line.match(/^#{1,6}\s+(.+?)\s*#*$/);
      if (atx) {
        const title = atx[1].replace(/\s+/g, ' ').trim();
        if (title.length >= 2 && title.length <= 160) out.push({ title, index: offset });
      } else if (i + 1 < lines.length) {
        const next = lines[i + 1].replace(/\r$/, '');
        if (/^(?:={3,}|-{3,})\s*$/.test(next)) {
          const title = line.replace(/\s+/g, ' ').trim();
          if (title.length >= 2 && title.length <= 160 && !/^[-=*_]+$/.test(title)) {
            out.push({ title, index: offset });
          }
        }
      }
    }
    offset += rawLine.length + 1;
  }
  return out;
}

/** Extracts up to `max` unique markdown/HTML headings from `text` and optional `htmlHeadings`. */
export function extractHeadings(text, htmlHeadings = [], max = MAX_HEADINGS) {
  const out = [];
  const seen = new Set();
  const push = (raw) => {
    const s = (raw || '').replace(/\s+/g, ' ').trim();
    if (s.length < 2 || s.length > 160 || seen.has(s) || out.length >= max) return;
    seen.add(s);
    out.push(s);
  };
  for (const h of scanMarkdownHeadings(text || '')) push(h.title);
  for (const h of htmlHeadings || []) push(h);
  return out;
}

/** Returns a `maxText` window of `text`, centered/starting at the best matching heading or substring when `section` is given. */
export function sliceSection(text, section, htmlHeadings = [], maxText = MAX_TEXT) {
  const truncated = text.length > maxText;
  if (!truncated || !section || !section.trim()) {
    return { text: text.slice(0, maxText), truncated };
  }
  const q = norm(section);
  if (!q) return { text: text.slice(0, maxText), truncated };

  const candidates = scanMarkdownHeadings(text);
  const lowerText = text.toLowerCase();
  for (const h of htmlHeadings || []) {
    const s = (h || '').replace(/\s+/g, ' ').trim();
    if (s.length < 2) continue;
    let idx = text.indexOf(s);
    if (idx === -1) idx = lowerText.indexOf(s.toLowerCase());
    if (idx !== -1) candidates.push({ title: s, index: idx });
  }

  const qTokens = q.split(' ').filter((t) => t.length >= 2);
  let best = null;
  for (const c of candidates) {
    const nh = norm(c.title);
    if (!nh) continue;
    let score = 0;
    if (nh === q) score = 100;
    else if (nh.startsWith(q)) score = 80;
    else if (nh.includes(q)) score = 60;
    else if (nh.length >= 3 && q.includes(nh)) score = 50;
    else if (qTokens.length) {
      const hits = qTokens.filter((t) => nh.includes(t)).length;
      if (hits === qTokens.length) score = 45;
      else if (hits * 2 >= qTokens.length) score = 20 + Math.round((20 * hits) / qTokens.length);
    }
    if (score > 0 && (!best || score > best.score || (score === best.score && c.index < best.index))) {
      best = { ...c, score };
    }
  }

  let start = 0;
  if (best) {
    start = Math.max(0, Math.min(best.index, text.length - maxText));
  } else {
    let idx = lowerText.indexOf(section.trim().toLowerCase());
    if (idx === -1) {
      let offset = 0;
      for (const rawLine of text.split('\n')) {
        if (norm(rawLine).includes(q)) {
          idx = offset;
          break;
        }
        offset += rawLine.length + 1;
      }
    }
    if (idx !== -1) {
      const lead = Math.min(2000, Math.floor(maxText / 4));
      start = Math.max(0, Math.min(idx - lead, text.length - maxText));
    }
  }

  return { text: text.slice(start, start + maxText), truncated };
}

async function wayback(url, openHtmlFn = openHtml) {
  const r = await fetch(`https://archive.org/wayback/available?url=${encodeURIComponent(url)}`, { signal: AbortSignal.timeout(15000) }).then((r) => (r.ok ? r.json() : drop(r).then(() => null))).catch(() => null);
  const snap = r?.archived_snapshots?.closest;
  if (!snap?.available || !/^2\d\d$/.test(snap.status)) return null;
  // `id_` pide el HTML original archivado, sin la barra de la Wayback Machine.
  const raw = `https://web.archive.org/web/${snap.timestamp}id_/${url}`;
  const h = await openHtmlFn(raw).catch(() => null);
  return h?.text?.length >= MIN_CHARS ? { ...h, resolved_url: raw, via: `wayback:${snap.timestamp}`, coverage: 'archived' } : null;
}

async function layers(url, title, deps) {
  if (isYouTube(url)) {
    const y = await deps.openYouTube(url);
    return { ...y, via: 'markitdown:youtube', coverage: y.transcript ? 'transcript' : 'description' };
  }
  if (isArxiv(url) && deps.openArxiv) {
    const ax = await deps.openArxiv(url).catch(() => null);
    if (ax?.text?.length >= MIN_CHARS) return ax;
  }
  if (isGitHubFile(url) && deps.openGitHub) {
    const gh = await deps.openGitHub(url).catch(() => null);
    if (gh?.text?.length) return gh;
  }
  if (looksLikePdf(url)) {
    const p = await deps.openPdf(url).catch(() => null);
    if (p?.text?.length >= MIN_CHARS) return { ...p, via: 'markitdown:pdf', coverage: 'full' };
  } else if (looksLikeDoc(url) && deps.openDoc) {
    const d = await deps.openDoc(url).catch(() => null);
    if (d?.text?.length >= MIN_CHARS) return { ...d, via: 'markitdown:doc', coverage: 'full' };
  }
  const scholar = isScholarly(url) ? await deps.openScholarly(url, title).catch(() => null) : null;
  if (scholar?.full) return { ...scholar, coverage: 'full' };

  let reason = 'js';
  try {
    const h = await deps.openHtml(url);
    if (h.body) {
      const text = await (deps.pdfToText ?? pdfToText)(h.body).catch(() => '');
      if (text?.length >= MIN_CHARS) return { resolved_url: h.resolved_url, title: '', text, via: 'markitdown:pdf', coverage: 'full' };
    }
    if (h.text?.length >= MIN_CHARS) {
      const via = h.structured ? 'html:structured' : h.contentType === 'text/markdown' ? 'markdown' : 'readability';
      return { ...h, via, coverage: 'full' };
    }
    if (h.challenge) reason = 'challenge';
  } catch (e) {
    if (!(e instanceof Blocked)) throw e;
    reason = e.reason;
  }
  // El render sin stealth no pasa retos de Cloudflare (medido 2026-12-01), así que solo se intenta con páginas vacías o 403 sin reto.
  if (reason === 'js' || reason === '403') {
    const r = await deps.openRendered(url).catch(() => null);
    if (r?.text?.length >= MIN_CHARS) return { ...r, resolved_url: url, via: 'obscura', coverage: 'full' };
  }
  if (deps.openJina) {
    const j = await deps.openJina(url).catch(() => null);
    if (j?.text?.length >= MIN_CHARS) return j;
  }
  if (scholar?.text?.length) return { ...scholar, coverage: 'abstract' };
  const w = await deps.wayback(url, deps.openHtml);
  if (w) return w;
  throw new Blocked(reason);
}

const DEFAULT_DEPS = {
  assertUrl: assertPublicHttps,
  openYouTube,
  openArxiv,
  openGitHub,
  openPdf,
  openDoc,
  pdfToText,
  openScholarly,
  openHtml,
  openRendered,
  openJina,
  wayback,
};

function materialize(record, section) {
  if (record.blocked) return record;
  const { text, truncated } = sliceSection(record.fullText, section, record.htmlHeadings);
  const out = {
    url: record.url,
    resolved_url: record.resolved_url,
    host: record.host,
    published_at: record.published_at,
    via: record.via,
    coverage: record.coverage,
    title: record.title,
    text,
    truncated,
  };
  if (truncated) out.headings = record.headings;
  return out;
}

/** Opens one https URL. Returns {url, resolved_url, host, published_at, via, coverage, title, text, truncated, headings?} or {url, blocked}. */
export async function openUrl(url, { title, section, deps = DEFAULT_DEPS, now = Date.now, budgetMs = 60000 } = {}) {
  const hit = cache.get(url);
  if (hit && now() - hit.at < TTL) return materialize(hit.record, section);
  let record;
  try {
    await deps.assertUrl(url);
    // Tope total por llamada: las capas lentas en fila (PDFs, render, Wayback) pasaban de 2 minutos en una sola URL.
    let timer;
    const deadline = new Promise((_, no) => { timer = setTimeout(() => no(new Blocked('tiempo agotado')), budgetMs); });
    const r = await Promise.race([layers(url, title, deps), deadline]).finally(() => clearTimeout(timer));
    const resolved = r.resolved_url || url;
    let host = '';
    try { host = new URL(resolved).hostname; } catch {}
    const htmlHeadings = Array.isArray(r.headings) ? r.headings : [];
    record = {
      url,
      resolved_url: resolved,
      host,
      published_at: r.published_at || '',
      via: r.via,
      coverage: r.coverage,
      title: r.title || '',
      fullText: r.text,
      htmlHeadings,
      headings: extractHeadings(r.text, htmlHeadings),
    };
    cache.set(url, { at: now(), record });
  } catch (e) {
    const reason = e instanceof Blocked ? e.reason : `error: ${e.message.slice(0, 80)}`;
    record = { url, blocked: reason };
    if (!TRANSIENT_BLOCKED.has(reason)) {
      cache.set(url, { at: now(), record });
    }
  }
  return materialize(record, section);
}

export const _cache = cache;
