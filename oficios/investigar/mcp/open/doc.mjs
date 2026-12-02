// Capa de documentos: MarkItDown como subproceso para PDF/Office/EPUB (archivo local ya bajado por la guarda) y YouTube (host comprobado).
import { execFile } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { guardedGet } from './guard.mjs';

const run = promisify(execFile);
// Por defecto, el venv de requirements.txt junto al MCP; si no existe, el `markitdown` del PATH.
const LOCAL = fileURLToPath(new URL(process.platform === 'win32' ? '../.venv/Scripts/markitdown.exe' : '../.venv/bin/markitdown', import.meta.url));
const BIN = () => process.env.MARKITDOWN_BIN || (existsSync(LOCAL) ? LOCAL : 'markitdown');
const YT = new Set(['www.youtube.com', 'youtube.com', 'm.youtube.com', 'youtu.be']);

export const isYouTube = (u) => YT.has(new URL(u).hostname);
export const looksLikePdf = (u) => /\.pdf$|\/pdf\/|\/download\//i.test(new URL(u).pathname);
export const looksLikeDoc = (u) => /\.(docx|pptx|xlsx|epub)$/i.test(new URL(u).pathname);

function docExtension(u, contentType = '') {
  const m = new URL(u).pathname.match(/\.(pdf|docx|pptx|xlsx|epub)$/i);
  if (m) return `.${m[1].toLowerCase()}`;
  if (contentType.includes('wordprocessingml')) return '.docx';
  if (contentType.includes('presentationml')) return '.pptx';
  if (contentType.includes('spreadsheetml')) return '.xlsx';
  if (contentType.includes('epub')) return '.epub';
  return '.pdf';
}

async function markitdown(arg) {
  const { stdout } = await run(BIN(), [arg], { timeout: 90000, maxBuffer: 64 << 20, windowsHide: true });
  return stdout.trim();
}

/** Document bytes → Markdown. MarkItDown never sees a URL here, so it cannot reach the network on our behalf. */
export async function docToText(body, ext = '.pdf') {
  const dir = await mkdtemp(join(tmpdir(), 'obs-doc-'));
  try {
    const safeExt = /^\.[a-z0-9]{2,5}$/.test(ext) ? ext : '.pdf';
    const file = join(dir, `doc${safeExt}`);
    await writeFile(file, body);
    return await markitdown(file);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

export async function pdfToText(body) {
  return docToText(body, '.pdf');
}

export async function openPdf(url) {
  const r = await guardedGet(url, { accept: 'application/pdf, */*;q=0.5', timeoutMs: 30000 });
  if (!r.body.subarray(0, 5).toString('latin1').startsWith('%PDF')) return null;
  return { resolved_url: r.url, title: '', text: await pdfToText(r.body) };
}

export async function openDoc(url) {
  const r = await guardedGet(url, {
    accept: 'application/pdf, application/vnd.openxmlformats-officedocument.*, application/epub+zip, */*;q=0.5',
    timeoutMs: 30000,
  });
  const ct = (r.headers.get('content-type') || '').split(';')[0].trim().toLowerCase();
  const isPdfMagic = r.body.subarray(0, 5).toString('latin1').startsWith('%PDF');
  const ext = isPdfMagic ? '.pdf' : docExtension(r.url || url, ct);
  if (ext === '.pdf' && !isPdfMagic) return null;
  const text = await docToText(r.body, ext);
  return { resolved_url: r.url, title: '', text, ext };
}

export async function openYouTube(url) {
  if (!isYouTube(url)) throw new Error('no es YouTube');
  const text = await markitdown(url);
  return { resolved_url: url, title: text.match(/^#\s+(.+)$/m)?.[1] || '', text, transcript: /### Transcript/i.test(text) };
}
