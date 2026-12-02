// Capa HTML estático: fetch nativo + Readability + extracción estructurada (JSON-LD, __NEXT_DATA__, __NUXT__).
import { parseHTML } from 'linkedom';
import { Readability } from '@mozilla/readability';
import { guardedGet } from './guard.mjs';

export const MIN_CHARS = 500;
const CHALLENGE = /just a moment\.\.\.|checking your browser|attention required|cf-chl-|enable javascript and cookies/i;

function collectStrings(node, out, seen) {
  if (!node || out.length > 200) return;
  if (typeof node === 'string') {
    const s = node.replace(/\s+/g, ' ').trim();
    if (s.length >= 80 && !/^https?:\/\//i.test(s) && !/[{};]/.test(s.slice(0, 40)) && !seen.has(s)) {
      seen.add(s);
      out.push(s);
    }
    return;
  }
  if (Array.isArray(node)) {
    for (const item of node) collectStrings(item, out, seen);
  } else if (typeof node === 'object') {
    for (const v of Object.values(node)) collectStrings(v, out, seen);
  }
}

function pushText(parts, seen, val) {
  if (typeof val !== 'string') return;
  const s = val.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim();
  if (s.length > 20 && !seen.has(s)) {
    seen.add(s);
    parts.push(s);
  }
}

/** Extracts text and `published_at` from JSON-LD, meta tags, and hydration blobs (`__NEXT_DATA__`, `__NUXT__`). */
export function extractStructured(document, raw = '') {
  const parts = [];
  const seen = new Set();
  let title = '';
  let publishedAt = '';

  const metaSelectors = [
    'meta[property="article:published_time"]',
    'meta[name="pubdate"]',
    'meta[name="publishdate"]',
    'meta[name="date"]',
    'meta[property="og:updated_time"]',
  ];
  for (const sel of metaSelectors) {
    const c = document?.querySelector?.(sel)?.getAttribute?.('content')?.trim();
    if (c) {
      publishedAt = c;
      break;
    }
  }

  const ldScripts = document?.querySelectorAll?.('script[type="application/ld+json"]') || [];
  for (const el of ldScripts) {
    try {
      const data = JSON.parse(el.textContent || '');
      const items = Array.isArray(data) ? data : (data['@graph'] || [data]);
      for (const obj of items) {
        if (!obj || typeof obj !== 'object') continue;
        if (!title && typeof obj.headline === 'string') title = obj.headline.trim();
        if (!publishedAt && typeof obj.datePublished === 'string') publishedAt = obj.datePublished.trim();
        if (!publishedAt && typeof obj.dateModified === 'string') publishedAt = obj.dateModified.trim();
        pushText(parts, seen, obj.headline);
        pushText(parts, seen, obj.description);
        pushText(parts, seen, obj.articleBody);
        pushText(parts, seen, obj.text);
        if (Array.isArray(obj.mainEntity)) {
          for (const q of obj.mainEntity) {
            pushText(parts, seen, q?.name);
            pushText(parts, seen, q?.acceptedAnswer?.text);
          }
        }
      }
    } catch {
      // Ignore malformed JSON-LD blocks
    }
  }

  const nextEl = document?.getElementById?.('__NEXT_DATA__');
  if (nextEl?.textContent) {
    try {
      const nextJson = JSON.parse(nextEl.textContent);
      collectStrings(nextJson?.props?.pageProps ?? nextJson, parts, seen);
    } catch {
      // Ignore malformed hydration JSON
    }
  }

  const nuxtMatch = raw.match(/window\.__NUXT__\s*=\s*(\{[\s\S]*?\})\s*;?\s*<\/script>/);
  if (nuxtMatch) {
    try {
      collectStrings(JSON.parse(nuxtMatch[1]), parts, seen);
    } catch {
      // Ignore non-JSON Nuxt expressions
    }
  }

  const text = parts.join('\n\n').trim();
  return { title, text, published_at: publishedAt };
}

/** Extracts unique heading text from h1..h6 elements in document order (up to `max`). */
export function extractHtmlHeadings(document, max = 40) {
  const out = [];
  const seen = new Set();
  for (const el of document?.querySelectorAll?.('h1, h2, h3, h4, h5, h6') || []) {
    const s = (el.textContent || '').replace(/\s+/g, ' ').trim();
    if (s.length >= 2 && s.length <= 160 && !seen.has(s)) {
      seen.add(s);
      out.push(s);
      if (out.length >= max) break;
    }
  }
  return out;
}

/** Returns {resolved_url, title, text, contentType, published_at, headings?, structured?}; `text` may be '' when JS is needed. */
export async function openHtml(url, opts) {
  const r = await guardedGet(url, { accept: 'text/markdown, text/html;q=0.9, application/pdf;q=0.8, */*;q=0.1', ...opts });
  const contentType = (r.headers.get('content-type') || '').split(';')[0].trim();
  if (contentType === 'application/pdf') return { resolved_url: r.url, title: '', text: '', contentType, body: r.body };
  const raw = r.body.toString('utf8');
  if (contentType === 'text/markdown') return { resolved_url: r.url, title: raw.match(/^#\s+(.+)$/m)?.[1] || '', text: raw, contentType };
  if (contentType === 'text/plain') return { resolved_url: r.url, title: '', text: raw.trim(), contentType };
  if (CHALLENGE.test(raw.slice(0, 20000)) && raw.length < 60000) return { resolved_url: r.url, title: '', text: '', contentType, challenge: true };
  if (!/html|xml/.test(contentType) && !/^\s*</.test(raw)) return { resolved_url: r.url, title: '', text: '', contentType };
  const { document } = parseHTML(raw);
  // Run structured and heading extraction BEFORE Readability mutates/strips nodes from the DOM in-place.
  const structured = extractStructured(document, raw);
  const docHeadings = extractHtmlHeadings(document);
  const article = document?.documentElement ? new Readability(document).parse() : null;
  const readText = (article?.textContent || '').replace(/\n{3,}/g, '\n\n').trim();
  if (readText.length >= MIN_CHARS) {
    const articleHeadings = article?.content ? extractHtmlHeadings(parseHTML(article.content).document) : [];
    const headings = articleHeadings.length ? articleHeadings : docHeadings;
    return { resolved_url: r.url, title: article?.title || '', text: readText, contentType, published_at: structured.published_at, headings };
  }
  if (structured.text.length >= MIN_CHARS) {
    return {
      resolved_url: r.url,
      title: article?.title || structured.title || document?.title || '',
      text: structured.text,
      contentType,
      published_at: structured.published_at,
      headings: docHeadings,
      structured: true,
    };
  }
  return { resolved_url: r.url, title: article?.title || '', text: readText, contentType, published_at: structured.published_at, headings: docHeadings };
}

export { CHALLENGE };
