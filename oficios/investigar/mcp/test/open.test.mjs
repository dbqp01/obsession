import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parseHTML } from 'linkedom';
import { assertPublicHttps, Blocked, guardedGet, isPrivateIp } from '../open/guard.mjs';
import { openUrl, _cache } from '../open/index.mjs';
import { extractStructured, openHtml } from '../open/html.mjs';
import { looksLikeDoc, looksLikePdf } from '../open/doc.mjs';
import { cleanSearchTitle, ids, normTitle, openScholarly } from '../open/scholar.mjs';
import { arxivId, githubRawUrl, openArxiv, openGitHub, openJina } from '../open/sources.mjs';
import { search, titles } from '../search.mjs';
import { createServer } from '../server.mjs';

const pub = async () => [{ address: '93.184.216.34' }];

test('guarda: solo https e IPs públicas', async () => {
  await assert.rejects(assertPublicHttps('http://example.com', pub), (e) => e instanceof Blocked && e.reason === 'solo https');
  for (const ip of ['127.0.0.1', '10.1.2.3', '172.20.0.1', '192.168.1.1', '169.254.169.254', '100.64.0.1', '::1', 'fd00::1', 'fe80::1', '::ffff:127.0.0.1']) {
    assert.ok(isPrivateIp(ip), ip);
    await assert.rejects(assertPublicHttps('https://x.test', async () => [{ address: ip }]), /ip privada/);
  }
  assert.ok(!isPrivateIp('93.184.216.34'));
  await assertPublicHttps('https://x.test', pub);
});

test('guarda: una redirección a una IP privada se bloquea', async (t) => {
  const real = globalThis.fetch;
  t.after(() => { globalThis.fetch = real; });
  globalThis.fetch = async () => new Response(null, { status: 302, headers: { location: 'https://internal.test/admin' } });
  const resolve = async (host) => [{ address: host === 'internal.test' ? '127.0.0.1' : '93.184.216.34' }];
  await assert.rejects(guardedGet('https://public.test/', { resolve }), /ip privada/);
});

test('scholar: ids y título exacto', () => {
  assert.deepEqual(ids('https://pubmed.ncbi.nlm.nih.gov/35919268/'), { pmcid: undefined, pmid: '35919268', doi: undefined });
  assert.equal(ids('https://onlinelibrary.wiley.com/doi/10.1002/oby.70322').doi, '10.1002/oby.70322');
  assert.equal(ids('https://www.cochranelibrary.com/cdsr/doi/10.1002/14651858.CD015610.pub2/full').doi, '10.1002/14651858.CD015610.pub2');
  assert.equal(ids('https://pmc.ncbi.nlm.nih.gov/articles/PMC10945168/').pmcid, 'PMC10945168');
  assert.equal(ids('https://europepmc.org/article/MED/40731344').pmid, '40731344');
  assert.equal(cleanSearchTitle('Intermittent fasting and health outcomes - ScienceDirect'), 'Intermittent fasting and health outcomes');
  assert.equal(cleanSearchTitle('Intermittent fasting and health outco...'), null);
  assert.equal(normTitle('Ayuno  intermitente: ¿Efectos?'), normTitle('ayuno intermitente efectos'));
});

const fail = async () => { throw new Blocked('403'); };
const deps = (over) => ({ assertUrl: (u) => assertPublicHttps(u, pub), openYouTube: fail, openPdf: async () => null, openScholarly: async () => null, openHtml: fail, openRendered: async () => null, wayback: async () => null, ...over });
const long = 'x'.repeat(600);

test('open: orden de capas y BLOCKED sin reintento', async () => {
  _cache.clear();
  // HTML vacío (necesita JS) → Obscura
  let r = await openUrl('https://a.test/', { deps: deps({ openHtml: async () => ({ text: '', resolved_url: 'https://a.test/' }), openRendered: async () => ({ title: 't', text: long }) }) });
  assert.equal(r.via, 'obscura');
  // reto de Cloudflare: no se intenta el render, cae al resumen académico
  let rendered = 0;
  r = await openUrl('https://www.bmj.com/content/1', { deps: deps({
    openHtml: async () => ({ text: '', challenge: true }),
    openRendered: async () => { rendered++; return { text: long }; },
    openScholarly: async () => ({ resolved_url: 'https://europepmc.org/article/MED/1', text: 'resumen', via: 'europepmc:abstract', full: false }),
  }) });
  assert.equal(rendered, 0);
  assert.equal(r.coverage, 'abstract');
  assert.equal(r.resolved_url, 'https://europepmc.org/article/MED/1');
  // texto completo académico gana antes de tocar la página del editor
  let html = 0;
  r = await openUrl('https://www.thelancet.com/x', { deps: deps({ openHtml: async () => { html++; return { text: long }; }, openScholarly: async () => ({ text: long, via: 'europepmc:fulltext', full: true }) }) });
  assert.equal(html, 0);
  assert.equal(r.coverage, 'full');
  // nada funciona → BLOCKED con el motivo de la capa HTML
  r = await openUrl('https://b.test/', { deps: deps({}) });
  assert.deepEqual(r, { url: 'https://b.test/', blocked: '403' });
  // http se rechaza antes de cualquier capa
  r = await openUrl('http://c.test/', { deps: deps({}) });
  assert.equal(r.blocked, 'solo https');
  // una capa colgada no traba la llamada
  r = await openUrl('https://slow.test/', { budgetMs: 50, deps: deps({ openHtml: () => new Promise(() => {}) }) });
  assert.equal(r.blocked, 'tiempo agotado');
});

test('open: caché de 10 minutos y texto cortado a 20.000', async () => {
  _cache.clear();
  let calls = 0;
  const d = deps({ openHtml: async () => { calls++; return { text: 'y'.repeat(25000), resolved_url: 'https://d.test/' }; } });
  let t = 0;
  const now = () => t;
  const r = await openUrl('https://d.test/', { deps: d, now });
  assert.equal(r.text.length, 20000);
  assert.equal(r.truncated, true);
  t = 9 * 60 * 1000;
  await openUrl('https://d.test/', { deps: d, now });
  assert.equal(calls, 1);
  t = 11 * 60 * 1000;
  await openUrl('https://d.test/', { deps: d, now });
  assert.equal(calls, 2);
});

test('html: extracción estructurada de __NEXT_DATA__ y JSON-LD', () => {
  const body = 'Párrafo largo extraído de hidratación Next.js que contiene evidencia técnica comprobable sobre agentes de IA y su evaluación rigurosa en producción.';
  const raw = `<!doctype html><html><head>
    <script type="application/ld+json">{"@type":"Article","headline":"Título LD","articleBody":"Cuerpo largo en JSON-LD que Readability pudo ignorar por estar dentro de metadatos estructurados en la cabecera."}</script>
  </head><body><div id="__next"></div>
    <script id="__NEXT_DATA__" type="application/json">${JSON.stringify({ props: { pageProps: { article: { text: body } } } })}</script>
  </body></html>`;
  const { document } = parseHTML(raw);
  const res = extractStructured(document, raw);
  assert.equal(res.title, 'Título LD');
  assert.ok(res.text.includes('Cuerpo largo en JSON-LD'));
  assert.ok(res.text.includes('hidratación Next.js'));
});

test('sources: arXiv HTML5, GitHub raw, doc extensions y Jina opcional', async () => {
  assert.equal(arxivId('https://arxiv.org/abs/2610.30571'), '2610.30571');
  assert.equal(arxivId('https://arxiv.org/pdf/2402.14207v2.pdf'), '2402.14207v2');
  assert.equal(
    githubRawUrl('https://github.com/stanford-oval/storm/blob/main/README.md'),
    'https://raw.githubusercontent.com/stanford-oval/storm/main/README.md',
  );
  assert.ok(looksLikeDoc('https://example.com/report.docx'));
  assert.ok(looksLikePdf('https://example.com/paper.pdf'));

  const ax = await openArxiv('https://arxiv.org/abs/2610.30571', {
    openHtml: async (u) => ({ resolved_url: u, title: 'Paper', text: long }),
    openPdf: async () => null,
  });
  assert.equal(ax.via, 'arxiv:html');
  assert.equal(ax.coverage, 'full');

  const gh = await openGitHub('https://github.com/a/b/blob/main/doc.md', async (u) => ({
    url: u,
    body: Buffer.from('# Titulo\nContenido markdown directo.'),
  }));
  assert.equal(gh.via, 'github:raw');
  assert.equal(gh.title, 'Titulo');

  // Jina Reader stays disabled unless configured
  delete process.env.JINA_READER;
  delete process.env.JINA_API_KEY;
  assert.equal(await openJina('https://example.com/a'), null);
});

test('scholar: fallback a Semantic Scholar cuando Europe PMC y OpenAlex no tienen fulltext', async () => {
  const s2Pdf = await openScholarly('https://doi.org/10.1234/test.1', undefined, {
    getJson: async (u) => {
      if (u.includes('semanticscholar.org')) {
        return { title: 'S2 Paper', openAccessPdf: { url: 'https://repo.test/s2.pdf' }, abstract: 'abs' };
      }
      return null;
    },
    openPdf: async (u) => ({ resolved_url: u, text: long }),
    fullText: async () => null,
  });
  assert.equal(s2Pdf.via, 'semanticscholar:pdf');
  assert.equal(s2Pdf.full, true);
});

test('search: caché en disco compartida por SEARCH_CACHE_DIR', async (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'obs-scache-'));
  const realFetch = globalThis.fetch;
  process.env.SEARCH_CACHE_DIR = dir;
  t.after(() => {
    delete process.env.SEARCH_CACHE_DIR;
    globalThis.fetch = realFetch;
    rmSync(dir, { recursive: true, force: true });
  });

  let hits = 0;
  globalThis.fetch = async () => {
    hits++;
    return new Response(JSON.stringify({ results: [{ title: 'A', url: 'https://a.test/1', content: 'snip' }] }), { status: 200 });
  };
  const r1 = await search('consulta-cache-test', 5, 'searxng');
  assert.equal(r1.results.length, 1);
  assert.equal(hits, 1);

  // Different query string bypasses memory cache only if uncached; same query with fresh key hits disk
  const r2 = await search('consulta-cache-test', 5, 'searxng');
  assert.equal(r2.results[0].url, 'https://a.test/1');
  assert.equal(hits, 1);
});

test('html: openHtml extrae __NEXT_DATA__ y datePublished antes de que Readability mute el DOM', async (t) => {
  const realFetch = globalThis.fetch;
  t.after(() => { globalThis.fetch = realFetch; });
  const bigBody = 'Contenido técnico completo en hidratación Next.js que supera los quinientos caracteres para probar que Readability no borra los scripts antes de extractStructured. '.repeat(4);
  const html = `<!doctype html><html><head>
    <script type="application/ld+json">{"@type":"Article","headline":"Nota SSR","datePublished":"2026-11-10"}</script>
  </head><body><div id="__next">Cargando...</div>
    <script id="__NEXT_DATA__" type="application/json">${JSON.stringify({ props: { pageProps: { body: bigBody } } })}</script>
  </body></html>`;
  globalThis.fetch = async () => new Response(html, { status: 200, headers: { 'content-type': 'text/html' } });
  const resolve = async () => [{ address: '93.184.216.34' }];
  const res = await openHtml('https://ssr.test/post', { resolve });
  assert.equal(res.structured, true);
  assert.equal(res.published_at, '2026-11-10');
  assert.ok(res.text.includes('Readability no borra'));
});

test('scholar y open: URL con % malformado no lanza y bloqueos transitorios no se cachean', async () => {
  assert.doesNotThrow(() => ids('https://example.com/%E0%A4%A/paper'));
  _cache.clear();
  let tries = 0;
  const d = deps({
    openHtml: async () => {
      tries++;
      if (tries === 1) throw new Blocked('timeout');
      return { resolved_url: 'https://retry.test/1', text: long, published_at: '2026-12-01' };
    },
  });
  const r1 = await openUrl('https://retry.test/1', { deps: d });
  assert.equal(r1.blocked, 'timeout');
  const r2 = await openUrl('https://retry.test/1', { deps: d });
  assert.equal(r2.host, 'retry.test');
  assert.equal(r2.published_at, '2026-12-01');
  assert.equal(tries, 2);
});

test('open: headings en docs truncados (máx 40) y extracción de ventana por section', async () => {
  _cache.clear();
  const filler = 'Contenido de relleno para superar el límite de veinte mil caracteres. '.repeat(200); // ~14k
  const extraHeadings = Array.from({ length: 45 }, (_, i) => `## Seccion Extra ${i + 1}\nTexto breve ${i + 1}.`).join('\n');
  const fullMd = [
    '# Título Principal',
    '```python',
    '# comentario dentro de codigo',
    '```',
    filler,
    '## Métodos Experimentales',
    'Aquí se describe la metodología exacta con marcador-unico-42 en medio del cuerpo.',
    filler,
    '## Resultados Finales',
    'Hallazgo clave de resultados finales: reducción del 37% en latencia.',
    filler,
    filler,
    extraHeadings,
  ].join('\n\n');

  let calls = 0;
  const d = deps({ openHtml: async () => { calls++; return { resolved_url: 'https://long.test/doc', contentType: 'text/markdown', text: fullMd }; } });

  // Sin section: devuelve primeros 20k + headings (máx 40, sin comentarios de código)
  const r0 = await openUrl('https://long.test/doc', { deps: d });
  assert.equal(r0.truncated, true);
  assert.equal(r0.text.length, 20000);
  assert.ok(Array.isArray(r0.headings));
  assert.equal(r0.headings.length, 40);
  assert.equal(r0.headings[0], 'Título Principal');
  assert.ok(r0.headings.includes('Métodos Experimentales'));
  assert.ok(r0.headings.includes('Resultados Finales'));
  assert.ok(!r0.headings.includes('comentario dentro de codigo'));

  // Con section por heading (past 20k): usa caché (0 fetches extra) y abre ventana en Resultados Finales
  const rSec = await openUrl('https://long.test/doc', { section: 'Resultados Finales', deps: d });
  assert.equal(calls, 1);
  assert.equal(rSec.truncated, true);
  assert.equal(rSec.text.length, 20000);
  assert.ok(rSec.text.startsWith('## Resultados Finales'));
  assert.ok(rSec.text.includes('reducción del 37% en latencia'));

  // Con section por subcadena (no es heading): devuelve ventana centrada/con contexto que contiene la subcadena
  const rSub = await openUrl('https://long.test/doc', { section: 'marcador-unico-42', deps: d });
  assert.equal(calls, 1);
  assert.equal(rSub.text.length, 20000);
  assert.ok(rSub.text.includes('marcador-unico-42'));
  assert.ok(rSub.text.includes('## Métodos Experimentales'));

  // Documento corto (<20k): truncated es false y no incluye headings
  const rShort = await openUrl('https://short.test/doc', { deps: deps({ openHtml: async () => ({ resolved_url: 'https://short.test/doc', text: '# Corto\n' + long }) }) });
  assert.equal(rShort.truncated, false);
  assert.equal(rShort.headings, undefined);
});

test('html y open: extrae headings HTML h1..h6 y permite abrir sección en documento Readability', async (t) => {
  _cache.clear();
  const realFetch = globalThis.fetch;
  t.after(() => { globalThis.fetch = realFetch; });
  const para = '<p>' + 'Párrafo extenso de análisis empírico sobre modelos y evaluación en producción. '.repeat(180) + '</p>';
  const html = `<!doctype html><html><head><title>Estudio Largo</title></head><body><article>
    <h1>Estudio Principal</h1>
    <h2>Introducción</h2>${para}
    <h2>Discusión Técnica</h2><p>Conclusión verificable de la discusión técnica: alfa igual a 0.91.</p>${para}
  </article></body></html>`;
  globalThis.fetch = async () => new Response(html, { status: 200, headers: { 'content-type': 'text/html' } });
  const resolve = async () => [{ address: '93.184.216.34' }];

  const h = await openHtml('https://html-long.test/paper', { resolve });
  assert.ok(h.headings.includes('Introducción'));
  assert.ok(h.headings.includes('Discusión Técnica'));

  const d = deps({ openHtml: () => openHtml('https://html-long.test/paper', { resolve }) });
  const r0 = await openUrl('https://html-long.test/paper', { deps: d });
  assert.equal(r0.truncated, true);
  assert.ok(r0.headings.includes('Discusión Técnica'));

  const rSec = await openUrl('https://html-long.test/paper', { section: 'Discusion Tecnica', deps: d });
  assert.ok(rSec.text.includes('alfa igual a 0.91'));
});

test('server y open: reenvía title (con fallback a titles.get) y section a openUrl', async (t) => {
  const prevAllow = process.env.OPEN_ALLOW_ANY;
  process.env.OPEN_ALLOW_ANY = '1';
  t.after(() => {
    if (prevAllow === undefined) delete process.env.OPEN_ALLOW_ANY;
    else process.env.OPEN_ALLOW_ANY = prevAllow;
    titles.delete('https://scholar.test/paper-1');
    titles.delete('https://scholar.test/paper-2');
  });

  const seen = [];
  const server = createServer({
    openUrl: async (url, opts) => {
      seen.push({ url, opts });
      return { url, resolved_url: url, via: 'europepmc:fulltext', coverage: 'full', title: opts.title || '', text: 'ok', truncated: false };
    },
  });
  const openTool = server._registeredTools.open;

  // Esquema acepta url, title y section
  const parsed = openTool.inputSchema.parse({
    url: 'https://scholar.test/paper-1',
    title: 'Explicit Recheck Title',
    section: 'Methods',
  });
  assert.equal(parsed.title, 'Explicit Recheck Title');
  assert.equal(parsed.section, 'Methods');

  // Con title explícito: tiene prioridad sobre titles.get(url)
  titles.set('https://scholar.test/paper-1', 'Search Cached Title');
  await openTool.handler({ url: 'https://scholar.test/paper-1', title: 'Explicit Recheck Title', section: 'Methods' });
  assert.deepEqual(seen[0], {
    url: 'https://scholar.test/paper-1',
    opts: { title: 'Explicit Recheck Title', section: 'Methods' },
  });

  // Sin title explícito: usa fallback titles.get(url)
  titles.set('https://scholar.test/paper-2', 'Search Cached Title 2');
  await openTool.handler({ url: 'https://scholar.test/paper-2' });
  assert.deepEqual(seen[1], {
    url: 'https://scholar.test/paper-2',
    opts: { title: 'Search Cached Title 2', section: undefined },
  });

  // openUrl pasa title a openScholarly
  _cache.clear();
  let scholarTitle;
  const r = await openUrl('https://www.thelancet.com/recheck-1', {
    title: 'Forwarded Scholarly Title',
    deps: deps({
      openScholarly: async (_u, titleArg) => {
        scholarTitle = titleArg;
        return { resolved_url: 'https://europepmc.org/article/MED/99', text: long, via: 'europepmc:fulltext', full: true };
      },
    }),
  });
  assert.equal(scholarTitle, 'Forwarded Scholarly Title');
  assert.equal(r.coverage, 'full');
});

test('open: PDF fallido o corto no llama a openDoc (sin descargas duplicadas)', async () => {
  _cache.clear();
  assert.equal(looksLikeDoc('https://example.com/paper.pdf'), false);
  assert.equal(looksLikeDoc('https://example.com/pdf/123'), false);
  assert.equal(looksLikeDoc('https://example.com/download/123'), false);

  let pdfCalls = 0;
  let docCalls = 0;
  const rNull = await openUrl('https://pdf.test/paper.pdf', {
    deps: deps({
      openPdf: async () => { pdfCalls++; return null; },
      openDoc: async () => { docCalls++; return { resolved_url: 'https://pdf.test/paper.pdf', text: long }; },
    }),
  });
  assert.equal(pdfCalls, 1);
  assert.equal(docCalls, 0);
  assert.equal(rNull.blocked, '403');

  const rShort = await openUrl('https://pdf.test/download/42', {
    deps: deps({
      openPdf: async () => { pdfCalls++; return { resolved_url: 'https://pdf.test/download/42', text: 'corto' }; },
      openDoc: async () => { docCalls++; return { resolved_url: 'https://pdf.test/download/42', text: long }; },
    }),
  });
  assert.equal(pdfCalls, 2);
  assert.equal(docCalls, 0);
  assert.equal(rShort.blocked, '403');

  // Un documento Office no-PDF sí entra en openDoc
  const rDocx = await openUrl('https://doc.test/report.docx', {
    deps: deps({
      openDoc: async (u) => { docCalls++; return { resolved_url: u, text: long }; },
    }),
  });
  assert.equal(docCalls, 1);
  assert.equal(rDocx.via, 'markitdown:doc');
});

test('open: pdfToText fallando sobre h.body cae a capas posteriores en lugar de abortar con error', async () => {
  _cache.clear();
  let pdfToTextCalls = 0;
  let jinaCalls = 0;
  const r = await openUrl('https://html-pdf.test/article', {
    deps: deps({
      openHtml: async (u) => ({ resolved_url: u, title: '', text: '', contentType: 'application/pdf', body: Buffer.from('%PDF-1.4') }),
      pdfToText: async () => { pdfToTextCalls++; throw new Error('ENOENT markitdown'); },
      openJina: async (u) => { jinaCalls++; return { resolved_url: u, title: 'Via Jina', text: long, via: 'jina', coverage: 'full' }; },
    }),
  });
  assert.equal(pdfToTextCalls, 1);
  assert.equal(jinaCalls, 1);
  assert.equal(r.blocked, undefined);
  assert.equal(r.via, 'jina');
  assert.equal(r.text, long);
});
