// Capa académica: APIs oficiales y gratuitas (Europe PMC, Unpaywall, OpenAlex, Semantic Scholar) en vez de la página del editor.
import { parseHTML } from 'linkedom';
import { drop, UA } from './guard.mjs';
import { openPdf } from './doc.mjs';

const EPMC = 'https://www.ebi.ac.uk/europepmc/webservices/rest';
const HOSTS = /(^|\.)(sciencedirect\.com|jamanetwork\.com|bmj\.com|thelancet\.com|cell\.com|wiley\.com|oup\.com|cochranelibrary\.com|nature\.com|springer\.com|tandfonline\.com|researchgate\.net|nih\.gov|europepmc\.org|nutrition\.org|frontiersin\.org|mdpi\.com|plos\.org|sagepub\.com|nejm\.org|doi\.org)$/;

const getJson = (url) =>
  fetch(url, { headers: { 'User-Agent': UA, Accept: 'application/json' }, signal: AbortSignal.timeout(20000) })
    .then((r) => (r.ok ? r.json() : drop(r).then(() => null))).catch(() => null);

export const normTitle = (s) => s.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim();

/** Strips the site suffix a search engine appends; returns null when the title is truncated and cannot match exactly. */
export function cleanSearchTitle(t) {
  if (!t || /(\.\.\.|…)\s*$/.test(t)) return null;
  return t.replace(/\s+[|\-–—]\s+[^|\-–—]{2,60}$/, '').trim() || null;
}

export function ids(url) {
  const u = new URL(url);
  let s = u.pathname + u.search;
  try {
    s = decodeURIComponent(s);
  } catch {
    // Keep raw path+search if URL contains malformed %-escapes
  }
  return {
    pmcid: s.match(/PMC\d{4,9}/)?.[0],
    pmid: (/(^|\.)pubmed\.ncbi\.nlm\.nih\.gov$/.test(u.hostname) && s.match(/^\/(\d{5,9})/)?.[1]) || s.match(/\/article\/MED\/(\d{5,9})/)?.[1],
    doi: s.match(/10\.\d{4,9}\/[^\s?#]+?(?=\/full(text)?$|\/abstract$|\/pdf$|$|[?#])/)?.[0],
  };
}

export const isScholarly = (url) => {
  const i = ids(url);
  return Boolean(i.pmcid || i.pmid || i.doi || HOSTS.test(new URL(url).hostname));
};

async function fullText(pmcid) {
  const r = await fetch(`${EPMC}/${pmcid}/fullTextXML`, { headers: { 'User-Agent': UA }, signal: AbortSignal.timeout(30000) }).catch(() => null);
  if (!r?.ok) { await drop(r); return null; }
  const xml = (await r.text()).replace(/<\?xml[^>]*\?>|<!DOCTYPE[^>]*>/g, '').replace(/></g, '> <');
  return parseHTML(`<html><body>${xml}</body></html>`).document.body.textContent.replace(/\s+/g, ' ').trim();
}

function openalexAbstract(inv) {
  const words = [];
  for (const [w, pos] of Object.entries(inv || {})) for (const p of pos) words[p] = w;
  return words.join(' ');
}

/** Resolves an academic URL to {resolved_url, title, text, via, full}; null when nothing official has it. */
export async function openScholarly(url, searchTitle, deps = {}) {
  const fetchJson = deps.getJson || getJson;
  const fetchPdf = deps.openPdf || openPdf;
  const fetchFullText = deps.fullText || fullText;

  const { pmcid, pmid, doi: urlDoi } = ids(url);
  if (pmcid) {
    const text = await fetchFullText(pmcid);
    if (text) return { resolved_url: `https://europepmc.org/article/PMC/${pmcid}`, title: '', text, via: 'europepmc:fulltext', full: true };
  }
  const title = cleanSearchTitle(searchTitle);
  const query = pmcid ? `PMCID:${pmcid}` : pmid ? `EXT_ID:${pmid} AND SRC:MED` : urlDoi ? `DOI:"${urlDoi}"` : title ? `TITLE:"${title.replace(/"/g, '')}"` : null;
  let w = null;
  if (query) {
    const r = await fetchJson(`${EPMC}/search?query=${encodeURIComponent(query)}&resultType=core&format=json&pageSize=3`);
    const hits = r?.resultList?.result || [];
    // Por título solo vale la coincidencia exacta: un título parecido trae otro artículo.
    w = pmcid || urlDoi || pmid ? hits[0] : hits.find((h) => normTitle(h.title || '') === normTitle(title));
  }
  if (w?.pmcid && w.isOpenAccess === 'Y') {
    const text = await fetchFullText(w.pmcid);
    if (text) return { resolved_url: `https://europepmc.org/article/PMC/${w.pmcid}`, title: w.title, text, via: 'europepmc:fulltext', full: true };
  }
  const doi = w?.doi || urlDoi;
  const oa = doi ? await fetchJson(`https://api.openalex.org/works/doi:${encodeURIComponent(doi)}`) : null;
  const pubYear = String(w?.pubYear || oa?.publication_year || '');
  const pdfs = new Set();
  if (doi && process.env.UNPAYWALL_EMAIL) {
    const up = await fetchJson(`https://api.unpaywall.org/v2/${encodeURIComponent(doi)}?email=${encodeURIComponent(process.env.UNPAYWALL_EMAIL)}`);
    // Primero las copias de repositorio (PMC, Zenodo, institucionales): el editor suele ser el que bloquea.
    for (const l of (up?.oa_locations || []).sort((a, b) => (a.host_type === 'repository' ? -1 : 1) - (b.host_type === 'repository' ? -1 : 1))) {
      if (l.url_for_pdf) pdfs.add(l.url_for_pdf);
    }
  }
  if (oa?.best_oa_location?.pdf_url) pdfs.add(oa.best_oa_location.pdf_url);
  for (const pdf of [...pdfs].slice(0, 2)) {
    const r = await fetchPdf(pdf).catch(() => null);
    if (r?.text?.length >= 500) return { ...r, title: w?.title || oa?.title || '', published_at: pubYear, via: 'oa:pdf', full: true };
  }

  // Fallback a Semantic Scholar Graph API (cuando Europe PMC y OpenAlex no tienen texto completo).
  const s2 = doi
    ? await fetchJson(`https://api.semanticscholar.org/graph/v1/paper/DOI:${encodeURIComponent(doi)}?fields=title,abstract,year,openAccessPdf`)
    : null;
  const finalPubYear = pubYear || String(s2?.year || '');
  if (s2?.openAccessPdf?.url) {
    const r = await fetchPdf(s2.openAccessPdf.url).catch(() => null);
    if (r?.text?.length >= 500) return { ...r, title: s2.title || w?.title || '', published_at: finalPubYear, via: 'semanticscholar:pdf', full: true };
  }

  if (w?.abstractText) {
    const text = parseHTML(`<p>${w.abstractText}</p>`).document.body.textContent.trim();
    return { resolved_url: `https://europepmc.org/article/${w.source}/${w.id}`, title: w.title, published_at: finalPubYear, text, via: 'europepmc:abstract', full: false };
  }
  if (oa?.abstract_inverted_index) {
    return { resolved_url: `https://doi.org/${doi}`, title: oa.title || '', published_at: finalPubYear, text: openalexAbstract(oa.abstract_inverted_index), via: 'openalex:abstract', full: false };
  }
  if (s2?.abstract) {
    return { resolved_url: `https://doi.org/${doi}`, title: s2.title || '', published_at: finalPubYear, text: s2.abstract, via: 'semanticscholar:abstract', full: false };
  }
  return null;
}
