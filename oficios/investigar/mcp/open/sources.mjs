// Extractores especializados sin evasión: arXiv HTML5/PDF, GitHub raw y Jina Reader opcional.
import { assertPublicHttps, guardedGet } from './guard.mjs';
import { MIN_CHARS, openHtml } from './html.mjs';
import { openPdf } from './doc.mjs';

const ARXIV_ID = /^\/(?:abs|pdf|html)\/([a-z\-]+\/\d{7}|\d{4}\.\d{4,5}(?:v\d+)?)(?:\.pdf)?$/i;
const GH_BLOB = /^\/([^/]+)\/([^/]+)\/blob\/(.+)$/;

export function arxivId(raw) {
  try {
    const u = new URL(raw);
    if (!/(^|\.)arxiv\.org$/.test(u.hostname)) return null;
    return u.pathname.match(ARXIV_ID)?.[1] || null;
  } catch {
    return null;
  }
}

export const isArxiv = (raw) => Boolean(arxivId(raw));

export async function openArxiv(raw, deps = { openHtml, openPdf }) {
  const id = arxivId(raw);
  if (!id) return null;
  const htmlUrl = `https://arxiv.org/html/${id}`;
  const h = await deps.openHtml(htmlUrl).catch(() => null);
  if (h?.text?.length >= MIN_CHARS) {
    return { resolved_url: h.resolved_url || htmlUrl, title: h.title || '', text: h.text, via: 'arxiv:html', coverage: 'full' };
  }
  const pdfUrl = `https://arxiv.org/pdf/${id}`;
  const p = await deps.openPdf(pdfUrl).catch(() => null);
  if (p?.text?.length >= MIN_CHARS) {
    return { resolved_url: p.resolved_url || pdfUrl, title: p.title || '', text: p.text, via: 'arxiv:pdf', coverage: 'full' };
  }
  return null;
}

export function githubRawUrl(raw) {
  try {
    const u = new URL(raw);
    if (u.hostname !== 'github.com') return null;
    const m = u.pathname.match(GH_BLOB);
    if (!m) return null;
    return `https://raw.githubusercontent.com/${m[1]}/${m[2]}/${m[3]}`;
  } catch {
    return null;
  }
}

export const isGitHubFile = (raw) => Boolean(githubRawUrl(raw));

export async function openGitHub(raw, get = guardedGet) {
  const rawUrl = githubRawUrl(raw);
  if (!rawUrl) return null;
  const r = await get(rawUrl, { accept: 'text/plain, text/markdown, */*;q=0.5' });
  const text = r.body.toString('utf8').trim();
  return text.length > 0
    ? { resolved_url: rawUrl, title: text.match(/^#\s+(.+)$/m)?.[1] || '', text, via: 'github:raw', coverage: 'full' }
    : null;
}

/** Optional Jina Reader layer (only active when `JINA_READER=1` or `JINA_API_KEY` is set). */
export async function openJina(raw, { fetchImpl = fetch, assertUrl = assertPublicHttps } = {}) {
  const key = process.env.JINA_API_KEY;
  if (process.env.JINA_READER !== '1' && !key) return null;
  await assertUrl(raw);
  const headers = { Accept: 'text/markdown' };
  if (key) headers.Authorization = `Bearer ${key}`;
  const r = await fetchImpl(`https://r.jina.ai/${raw}`, { headers, signal: AbortSignal.timeout(25000) });
  if (!r.ok) {
    await r.body?.cancel?.().catch(() => {});
    return null;
  }
  const text = (await r.text()).trim();
  if (text.length < MIN_CHARS) return null;
  return {
    resolved_url: raw,
    title: text.match(/^#\s+(.+)$/m)?.[1] || '',
    text,
    via: 'jina:reader',
    coverage: 'full',
  };
}
