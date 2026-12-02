// Guarda de red de `open`: solo https, solo IPs públicas, en cada salto de redirección y con tope de tamaño.
import { lookup } from 'node:dns/promises';
import { isIP } from 'node:net';

export const UA = process.env.OPEN_USER_AGENT || 'ObsessionInvestigar/0.1 (+https://github.com/dbqp01/obsession; research agent)';
export const MAX_BYTES = 10 * 1024 * 1024;

/** Discards a body we will not read; an unread body can crash undici when the socket closes. */
export const drop = (r) => r?.body?.cancel().catch(() => {});

export class Blocked extends Error {
  constructor(reason) { super(reason); this.reason = reason; }
}

function privateV4(ip) {
  const [a, b] = ip.split('.').map(Number);
  return a === 0 || a === 10 || a === 127 || a >= 224 || (a === 100 && b >= 64 && b < 128) ||
    (a === 169 && b === 254) || (a === 172 && b >= 16 && b < 32) || (a === 192 && b === 168) || (a === 198 && (b === 18 || b === 19));
}

export function isPrivateIp(ip) {
  if (isIP(ip) === 4) return privateV4(ip);
  const v6 = ip.toLowerCase();
  const mapped = v6.match(/^::ffff:(\d+\.\d+\.\d+\.\d+)$/);
  if (mapped) return privateV4(mapped[1]);
  return v6 === '::' || v6 === '::1' || /^f[cd]/.test(v6) || /^fe[89ab]/.test(v6) || v6.startsWith('ff');
}

/** Throws Blocked unless `raw` is https and every address it resolves to is public. */
export async function assertPublicHttps(raw, resolve = lookup) {
  let u;
  try { u = new URL(raw); } catch { throw new Blocked('url inválida'); }
  if (u.protocol !== 'https:') throw new Blocked('solo https');
  const host = u.hostname.replace(/^\[|\]$/g, '');
  const addrs = isIP(host) ? [{ address: host }] : await resolve(host, { all: true }).catch(() => { throw new Blocked('dns'); });
  if (!addrs.length || addrs.some((a) => isPrivateIp(a.address))) throw new Blocked('ip privada');
  return u;
}

// shortcut: la IP se comprueba antes de fetch y fetch resuelve otra vez (DNS rebinding posible); fijar la IP con un dispatcher de undici si el MCP se expone a terceros.
/** GET guarded on every redirect hop; returns {url, status, headers, body: Buffer}. */
export async function guardedGet(raw, { accept = 'text/html', timeoutMs = 15000, resolve } = {}) {
  let url = raw;
  for (let hop = 0; hop <= 5; hop++) {
    await assertPublicHttps(url, resolve);
    let r;
    try {
      r = await fetch(url, { redirect: 'manual', headers: { 'User-Agent': UA, Accept: accept }, signal: AbortSignal.timeout(timeoutMs) });
    } catch (e) {
      throw new Blocked(e.name === 'TimeoutError' ? 'timeout' : 'red');
    }
    if (r.status >= 300 && r.status < 400 && r.headers.get('location')) {
      await drop(r);
      url = new URL(r.headers.get('location'), url).href;
      continue;
    }
    const early = r.headers.get('cf-mitigated') === 'challenge' ? 'challenge' : !r.ok ? String(r.status) : Number(r.headers.get('content-length') || 0) > MAX_BYTES ? 'demasiado grande' : null;
    if (early) { await drop(r); throw new Blocked(early); }
    // shortcut: sin content-length el cuerpo se lee entero (lo acota el timeout); leerlo por trozos con for-await tumbó undici con 8 en paralelo (assert !this.paused, Node 24.22).
    let body;
    try { body = Buffer.from(await r.arrayBuffer()); } catch (e) { throw new Blocked(e.name === 'TimeoutError' ? 'timeout' : 'red'); }
    if (body.length > MAX_BYTES) throw new Blocked('demasiado grande');
    return { url, status: r.status, headers: r.headers, body };
  }
  throw new Blocked('demasiadas redirecciones');
}
