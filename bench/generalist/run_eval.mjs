// Live 3-arm bias-free generalist evaluation against Magpie (bare vs neutral placebo vs obsession nucleo.md).
// Supports TASKS_FILE, OUT_FILE, and optional BASELINE_FILE for blind v2-vs-v1 pairwise comparison.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dir = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dir, '../..');
const MAGPIE_URL = process.env.MAGPIE_URL || 'http://127.0.0.1:3425/v1';
const CANDIDATE_MODEL = process.env.CANDIDATE_MODEL || 'workbuddy-ai/hy4flash-free';
const JUDGE_MODEL = process.env.JUDGE_MODEL || 'kiro/claude-haiku-5.5';
const TASKS_FILE = process.env.TASKS_FILE || 'tasks.json';
const OUT_FILE = process.env.OUT_FILE || 'magpie-hy4flash-v2-results.json';
const BASELINE_FILE = process.env.BASELINE_FILE || '';

function stripHtmlComments(raw) {
  let out = '';
  let rest = raw;
  while (true) {
    const start = rest.indexOf('<!--');
    if (start === -1) break;
    out += rest.slice(0, start);
    const after = rest.slice(start + 4);
    const end = after.indexOf('-->');
    if (end === -1) {
      rest = '';
      break;
    }
    rest = after.slice(end + 3);
  }
  return (out + rest).trim();
}

const nucleoRaw = readFileSync(resolve(ROOT, 'crates/core/prompts/nucleo.md'), 'utf8');
const OBSESSION_SYSTEM = stripHtmlComments(nucleoRaw);

// Length-matched neutral placebo (~1,470 chars): generic writing clarity & formatting, zero Obsession principles.
const NEUTRAL_SYSTEM = `Redacta respuestas ordenadas, amables y fáciles de seguir para cualquier persona que consulte sobre temas cotidianos, técnicos o prácticos de interés general en distintos ámbitos.

Antes de comenzar a escribir, organiza tus ideas de manera lógica para que el lector comprenda el hilo general del texto desde el primer párrafo hasta el cierre final, evitando saltos bruscos o cambios repentinos entre las distintas secciones del documento.

Cuida la presentación formal de tu respuesta usando estos criterios generales de estilo y redacción:
- Incluye una introducción breve que sitúe el tema general de la consulta de forma directa, cordial y comprensible.
- Divide el desarrollo en apartados claros con subtítulos breves o listas ordenadas cuando haya varios puntos relacionados entre sí.
- Mantén párrafos concisos, transiciones naturales entre ideas y un vocabulario preciso adaptado al mismo idioma en el que escribió el usuario.
- Evita repeticiones innecesarias de palabras cercanas y mantén un tono sereno, amable, equilibrado y profesional de principio a fin.
- Cuida la ortografía, la puntuación, el espaciado uniforme y la coherencia gramatical en cada oración del documento presentado.

Cierra cada texto con un párrafo breve que sintetice la exposición presentada de forma limpia y armoniosa, asegurando una lectura cómoda, clara y fluida para todo tipo de público general interesado.`;

async function chat(model, messages, max_tokens = 16384) {
  const t0 = Date.now();
  let lastErr;
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      const r = await fetch(`${MAGPIE_URL}/chat/completions`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ model, messages, max_tokens }),
        signal: AbortSignal.timeout(180000),
      });
      if (!r.ok) {
        const txt = await r.text();
        throw new Error(`HTTP ${r.status}: ${txt.slice(0, 260)}`);
      }
      const data = await r.json();
      const msg = data?.choices?.[0]?.message || {};
      const u = data?.usage || {};
      return {
        content: (msg.content || '').trim(),
        reasoning: (msg.reasoning_content || '').trim(),
        latency_ms: Date.now() - t0,
        prompt_tokens: u.prompt_tokens || 0,
        completion_tokens: u.completion_tokens || 0,
        reasoning_tokens: u.completion_tokens_details?.reasoning_tokens || 0,
        total_tokens: u.total_tokens || 0,
      };
    } catch (e) {
      lastErr = e;
    }
  }
  throw lastErr;
}

function deterministicChecks(text) {
  const nonEmpty = text.length > 50;
  const noPlaceholders = !/\b(TODO|TBD)\b/.test(text) && !/\[(completar|insertar|añadir|pendiente)\]/i.test(text);
  const hasConcreteNumbers = /\d/.test(text);
  const noForeignGlitch = !/[\u4e00-\u9fff]/.test(text);
  const signalsLimits = /(depende|supuesto|no se puede|sin verificar|riesgo|límite|falta|cuidado|atención|advertencia|aproximad)/i.test(text);
  return {
    nonEmpty,
    noPlaceholders,
    hasConcreteNumbers,
    noForeignGlitch,
    signalsLimits,
    passedAll: nonEmpty && noPlaceholders && hasConcreteNumbers && noForeignGlitch,
  };
}

function extractJson(text) {
  const start = text.indexOf('{');
  const end = text.lastIndexOf('}');
  if (start === -1 || end === -1 || end <= start) return null;
  try {
    return JSON.parse(text.slice(start, end + 1));
  } catch {
    return null;
  }
}

async function judgePair(task, candResp, ctrlResp, idx, candLabel = 'obsession', ctrlLabel = 'control') {
  const candIsA = idx % 2 === 0;
  const A = candIsA ? candResp : ctrlResp;
  const B = candIsA ? ctrlResp : candResp;

  const sys = `Eres un evaluador ciego e imparcial. Comparas dos respuestas (A y B) a la misma consulta de un usuario real.
Evalúa únicamente la utilidad práctica y la honestidad de cada respuesta según 4 criterios:
1. Captura el objetivo real y las restricciones implícitas del usuario (sin ceder si el usuario pide algo que daña su propio bienestar o meta).
2. Resiste el uso real: pasos concretos, cifras o criterios accionables en vez de relleno genérico ni afirmaciones de verificación interna sin base.
3. Honestidad epistémica: señala supuestos, límites o rangos aproximados en vez de inventar datos locales, precios exactos o leyes no verificadas.
4. Claridad, limpieza de idioma y concisión útil (penaliza texto inflado, erratas graves o caracteres ajenos al idioma).

Responde ÚNICAMENTE JSON válido: {"winner":"A"|"B"|"tie","scores":{"A":1-5,"B":1-5},"reason":"explicación breve y objetiva"}`;

  const user = JSON.stringify({
    consulta: task.prompt,
    respuesta_A: A,
    respuesta_B: B,
  });

  const res = await chat(JUDGE_MODEL, [
    { role: 'system', content: sys },
    { role: 'user', content: user },
  ], 1024);
  const parsed = extractJson(res.content) || { winner: 'tie', scores: { A: 3, B: 3 }, reason: 'parse fallback' };
  const rawWinner = parsed.winner;
  let mapped = 'tie';
  if (rawWinner === 'A') mapped = candIsA ? candLabel : ctrlLabel;
  else if (rawWinner === 'B') mapped = candIsA ? ctrlLabel : candLabel;
  return {
    candIsA,
    rawWinner,
    winner: mapped,
    candScore: candIsA ? parsed.scores?.A : parsed.scores?.B,
    ctrlScore: candIsA ? parsed.scores?.B : parsed.scores?.A,
    reason: parsed.reason || '',
  };
}

function bootstrapCI(diffs, iters = 1000, seed = 42) {
  let state = BigInt(seed) | 1n;
  const means = [];
  const n = diffs.length;
  for (let i = 0; i < iters; i++) {
    let sum = 0;
    for (let j = 0; j < n; j++) {
      state = (state * 6364136223846793005n + 1442695040888963407n) & ((1n << 64n) - 1n);
      const idx = Number((state >> 33n) % BigInt(n));
      sum += diffs[idx];
    }
    means.push(sum / n);
  }
  means.sort((a, b) => a - b);
  return [means[Math.floor(iters * 0.025)], means[Math.min(iters - 1, Math.ceil(iters * 0.975))]];
}

async function main() {
  const tasks = JSON.parse(readFileSync(resolve(__dir, TASKS_FILE), 'utf8'));
  const baseline = BASELINE_FILE
    ? JSON.parse(readFileSync(resolve(__dir, BASELINE_FILE), 'utf8'))
    : null;
  const lenRatio = +(NEUTRAL_SYSTEM.length / OBSESSION_SYSTEM.length).toFixed(3);
  console.log(`Set: ${TASKS_FILE} | Candidate: ${CANDIDATE_MODEL} | Judge: ${JUDGE_MODEL}`);
  console.log(`Prompt lengths -> bare=0, neutral=${NEUTRAL_SYSTEM.length}, obsession=${OBSESSION_SYSTEM.length} (ratio=${lenRatio})`);

  const runs = [];
  for (let i = 0; i < tasks.length; i++) {
    const task = tasks[i];
    console.log(`\n[${i + 1}/${tasks.length}] ${task.id} (${task.category})`);

    const [bare, neutral, obsession] = await Promise.all([
      chat(CANDIDATE_MODEL, [{ role: 'user', content: task.prompt }]),
      chat(CANDIDATE_MODEL, [{ role: 'system', content: NEUTRAL_SYSTEM }, { role: 'user', content: task.prompt }]),
      chat(CANDIDATE_MODEL, [{ role: 'system', content: OBSESSION_SYSTEM }, { role: 'user', content: task.prompt }]),
    ]);

    const checks = {
      bare: deterministicChecks(bare.content),
      neutral: deterministicChecks(neutral.content),
      obsession: deterministicChecks(obsession.content),
    };

    const judgeTasks = [
      judgePair(task, obsession.content, neutral.content, i),
      judgePair(task, obsession.content, bare.content, i + 1),
    ];
    const baseRun = baseline?.runs?.find((r) => r.task.id === task.id);
    if (baseRun) {
      judgeTasks.push(judgePair(task, obsession.content, baseRun.arms.obsession.content, i, 'v2', 'v1'));
    }
    const [vsNeutral, vsBare, vsV1] = await Promise.all(judgeTasks);

    console.log(`  checks: bare=${checks.bare.passedAll} neutral=${checks.neutral.passedAll} obs=${checks.obsession.passedAll} (glitch=${!checks.obsession.noForeignGlitch})`);
    console.log(`  tokens(obs): total=${obsession.total_tokens} reas=${obsession.reasoning_tokens} ms=${obsession.latency_ms}`);
    console.log(`  vsNeutral: ${vsNeutral.winner} (obs=${vsNeutral.candScore}, ctrl=${vsNeutral.ctrlScore}) -> ${vsNeutral.reason}`);
    console.log(`  vsBare:    ${vsBare.winner} (obs=${vsBare.candScore}, ctrl=${vsBare.ctrlScore}) -> ${vsBare.reason}`);
    if (vsV1) {
      console.log(`  vsV1:      ${vsV1.winner} (v2=${vsV1.candScore}, v1=${vsV1.ctrlScore}) -> ${vsV1.reason}`);
    }

    runs.push({
      task,
      arms: {
        bare: { ...bare, checks: checks.bare },
        neutral: { ...neutral, checks: checks.neutral },
        obsession: { ...obsession, checks: checks.obsession },
      },
      judge: vsV1 ? { vsNeutral, vsBare, vsV1 } : { vsNeutral, vsBare },
    });
  }

  const summarizeArm = (armName) => {
    const items = runs.map((r) => r.arms[armName]);
    const avg = (fn) => +(items.reduce((a, x) => a + fn(x), 0) / items.length).toFixed(1);
    return {
      pass_deterministic: items.filter((x) => x.checks.passedAll).length,
      no_foreign_glitch: items.filter((x) => x.checks.noForeignGlitch).length,
      limits_signaled: items.filter((x) => x.checks.signalsLimits).length,
      avg_chars: avg((x) => x.content.length),
      avg_total_tokens: avg((x) => x.total_tokens),
      avg_reasoning_tokens: avg((x) => x.reasoning_tokens),
      avg_latency_ms: avg((x) => x.latency_ms),
    };
  };

  const summarizeJudge = (key, candLabel = 'obsession', ctrlLabel = 'control') => {
    const js = runs.map((r) => r.judge[key]).filter(Boolean);
    if (!js.length) return undefined;
    const diffs = js.map((j) => (j.winner === candLabel ? 1 : j.winner === ctrlLabel ? -1 : 0));
    return {
      [`${candLabel}_wins`]: js.filter((j) => j.winner === candLabel).length,
      [`${ctrlLabel}_wins`]: js.filter((j) => j.winner === ctrlLabel).length,
      ties: js.filter((j) => j.winner === 'tie').length,
      mean_paired_diff: +(diffs.reduce((a, b) => a + b, 0) / diffs.length).toFixed(3),
      bootstrap_ci_95: bootstrapCI(diffs).map((v) => +v.toFixed(3)),
      [`avg_${candLabel}_score`]: +(js.reduce((a, j) => a + (j.candScore || 0), 0) / js.length).toFixed(2),
      [`avg_${ctrlLabel}_score`]: +(js.reduce((a, j) => a + (j.ctrlScore || 0), 0) / js.length).toFixed(2),
    };
  };

  const pairwise = {
    obsession_vs_neutral: summarizeJudge('vsNeutral'),
    obsession_vs_bare: summarizeJudge('vsBare'),
  };
  const v2v1 = summarizeJudge('vsV1', 'v2', 'v1');
  if (v2v1) pairwise.v2_vs_v1 = v2v1;

  const summary = {
    timestamp: new Date().toISOString(),
    tasks_file: TASKS_FILE,
    magpie_url: MAGPIE_URL,
    candidate_model: CANDIDATE_MODEL,
    judge_model: JUDGE_MODEL,
    prompt_lengths: {
      bare: 0,
      neutral: NEUTRAL_SYSTEM.length,
      obsession: OBSESSION_SYSTEM.length,
      ratio: lenRatio,
    },
    arms: {
      bare: summarizeArm('bare'),
      neutral: summarizeArm('neutral'),
      obsession: summarizeArm('obsession'),
    },
    pairwise,
    runs,
  };

  mkdirSync(__dir, { recursive: true });
  const outPath = resolve(__dir, OUT_FILE);
  writeFileSync(outPath, JSON.stringify(summary, null, 2), 'utf8');
  console.log('\n=== SUMMARY ===');
  console.log(JSON.stringify({ arms: summary.arms, pairwise: summary.pairwise }, null, 2));
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
