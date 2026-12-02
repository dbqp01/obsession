// Capa JavaScript: Obscura (build SIN stealth) como subproceso. Solo corre si su binario coincide con el hash fijado.
import { execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { promisify } from 'node:util';
import { assertPublicHttps } from './guard.mjs';
import { CHALLENGE } from './html.mjs';

const run = promisify(execFile);
let verified;

async function binary() {
  const bin = process.env.OBSCURA_BIN;
  const want = process.env.OBSCURA_SHA256?.toLowerCase();
  if (!bin || !want) return null;
  verified ??= readFile(bin).then((b) => createHash('sha256').update(b).digest('hex') === want).catch(() => false);
  return (await verified) ? bin : null;
}

/** Returns {title, text} or null when the layer is not configured; throws on render failure. */
export async function openRendered(url) {
  const bin = await binary();
  if (!bin) return null;
  await assertPublicHttps(url);
  // --obey-robots: el render es la capa más pesada para el sitio, así que respeta robots.txt; Obscura además bloquea IPs privadas por defecto.
  const { stdout } = await run(bin, ['fetch', url, '--dump', 'markdown', '--obey-robots', '--timeout', '20', '--quiet'], { timeout: 40000, maxBuffer: 32 << 20, windowsHide: true });
  if (CHALLENGE.test(stdout.slice(0, 5000)) && stdout.length < 5000) return { title: '', text: '', challenge: true };
  return { title: stdout.match(/^#\s+(.+)$/m)?.[1] || '', text: stdout.trim() };
}
