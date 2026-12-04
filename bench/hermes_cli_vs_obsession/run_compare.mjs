// Blind head-to-head CLI benchmark: `obsession run` vs Hermes Base (`hermes chat --ignore-user-config --ignore-rules`)
// and vs opencode as shipped (`opencode run --pure --auto`, isolated XDG home, the local gateway as its only provider).
// Supports ONLY_IDS (e.g. "c1,c5") and MODELS to patch/re-run specific tasks into results.json cleanly.
import { spawn } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dir = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dir, '../..');
const GATEWAY_URL = process.env.OBSESSION_GATEWAY_URL || 'http://127.0.0.1:3425/v1';
// Plain model names map to gateway ids through the same untracked models.json the kernel reads.
const DATA_DIR = process.env.OBSESSION_DATA_DIR || join(process.env.LOCALAPPDATA || join(process.env.HOME || '', '.local/share'), 'Obsession');
const ALIASES = existsSync(join(DATA_DIR, 'models.json')) ? JSON.parse(readFileSync(join(DATA_DIR, 'models.json'), 'utf8')) : {};
const gatewayId = (m) => ALIASES[m] || m;
const OBSESSION_BIN = resolve(ROOT, 'target/debug/obsession.exe');
const JUDGE_MODEL = process.env.JUDGE_MODEL || 'claude-haiku-5.5';
const MODELS = (process.env.MODELS || 'hy4flash,deepseek-v4.1-flash')
  .split(',')
  .map((s) => s.trim())
  .filter(Boolean);
const ONLY_IDS = process.env.ONLY_IDS
  ? new Set(process.env.ONLY_IDS.split(',').map((s) => s.trim()).filter(Boolean))
  : null;

function cleanHermesOutput(raw) {
  return raw
    .split(/\r?\n/)
    .filter((l) => !/^session_id:\s*/i.test(l.trim()))
    .join('\n')
    .trim();
}

function spawnBuffered(cmd, args, { cwd, env, timeoutMs = 240000 }) {
  return new Promise((resolvePromise) => {
    const t0 = Date.now();
    const child = spawn(cmd, args, {
      cwd,
      env,
      stdio: ['ignore', 'pipe', 'pipe'],
      windowsHide: true,
    });
    let stdout = '';
    let stderr = '';
    let timedOut = false;
    child.stdout.on('data', (d) => { stdout += d.toString('utf8'); });
    child.stderr.on('data', (d) => { stderr += d.toString('utf8'); });
    const timer = setTimeout(() => {
      timedOut = true;
      child.kill();
    }, timeoutMs);
    child.on('error', (err) => {
      clearTimeout(timer);
      resolvePromise({ code: -1, stdout, stderr: `${stderr}\n${err.message}`, timedOut, ms: Date.now() - t0 });
    });
    child.on('close', (code) => {
      clearTimeout(timer);
      resolvePromise({ code: code ?? -1, stdout, stderr, timedOut, ms: Date.now() - t0 });
    });
  });
}

async function runObsessionCli(model, task) {
  const maxSteps = task.uses_tools ? '8' : '6';
  const r = await spawnBuffered(
    OBSESSION_BIN,
    ['run', '--model', model, '--max-steps', maxSteps, task.prompt],
    { cwd: ROOT, env: { ...process.env, OBSESSION_GATEWAY_URL: GATEWAY_URL }, timeoutMs: 240000 },
  );
  const usageLine = r.stderr.split(/\r?\n/).find((l) => l.startsWith('uso:'));
  let usage = null;
  if (usageLine) {
    try { usage = JSON.parse(usageLine.slice(4).trim()); } catch {}
  }
  const steps = r.stderr.split(/\r?\n/).filter((l) => l.includes('"type":"step_start"')).length;
  const toolCalls = r.stderr.split(/\r?\n/).filter((l) => l.includes('"type":"tool_call"')).length;
  const content = r.stdout.trim();
  return {
    ok: !r.timedOut && r.code === 0 && content.length > 50,
    exit_code: r.code,
    timed_out: r.timedOut,
    content,
    latency_ms: r.ms,
    steps,
    tool_calls: toolCalls,
    usage,
    error: r.code !== 0 || r.timedOut ? r.stderr.trim().slice(-300) : undefined,
  };
}

async function runHermesCli(model, task) {
  const maxTurns = task.uses_tools ? '8' : '6';
  const args = [
    'chat',
    '-q', task.prompt,
    '--oneshot',
    '-Q',
    '--format', 'text',
    '--provider', 'custom',
    '--base-url', GATEWAY_URL,
    '--api-key', 'dummy',
    '-m', gatewayId(model),
    '--ignore-user-config',
    '--ignore-rules',
    '--max-turns', maxTurns,
    '--in', ROOT,
  ];
  const r = await spawnBuffered('hermes', args, { cwd: ROOT, env: process.env, timeoutMs: 240000 });
  const content = cleanHermesOutput(r.stdout);
  return {
    ok: !r.timedOut && content.length > 50,
    exit_code: r.code,
    timed_out: r.timedOut,
    content,
    stderr_preview: r.stderr.trim().slice(0, 200),
    latency_ms: r.ms,
    error: r.code !== 0 || r.timedOut ? r.stderr.trim().slice(-250) : undefined,
  };
}

// The npm shim is a .cmd; spawning the bundled .exe avoids cmd.exe re-parsing the prompt.
const OPENCODE_BIN = process.env.OPENCODE_BIN
  || resolve(process.env.APPDATA || '', 'npm/node_modules/opencode-ai/bin/opencode.exe');
const OPENCODE_HOME = resolve(ROOT, 'runs/opencode-home');
const OPENCODE_ENV = {
  ...process.env,
  XDG_DATA_HOME: resolve(OPENCODE_HOME, 'data'),
  XDG_CONFIG_HOME: resolve(OPENCODE_HOME, 'config'),
  XDG_STATE_HOME: resolve(OPENCODE_HOME, 'state'),
  XDG_CACHE_HOME: resolve(OPENCODE_HOME, 'cache'),
  OPENCODE_CONFIG: resolve(OPENCODE_HOME, 'opencode.json'),
};

async function runOpencodeCli(model, task) {
  // opencode keeps the plain name as its model key and sends the gateway id.
  mkdirSync(OPENCODE_HOME, { recursive: true });
  writeFileSync(OPENCODE_ENV.OPENCODE_CONFIG, JSON.stringify({
    $schema: 'https://opencode.ai/config.json',
    provider: { gateway: { npm: '@ai-sdk/openai-compatible', name: 'Gateway', options: { baseURL: GATEWAY_URL, apiKey: 'dummy' },
      models: { [model]: { id: gatewayId(model), name: model } } } },
  }, null, 2));
  const r = await spawnBuffered(
    OPENCODE_BIN,
    ['run', '--pure', '--auto', '--format', 'json', '-m', `gateway/${model}`, task.prompt],
    { cwd: ROOT, env: OPENCODE_ENV, timeoutMs: 240000 },
  );
  const events = r.stdout.split(/\r?\n/).flatMap((l) => { try { return [JSON.parse(l)]; } catch { return []; } });
  const content = events.filter((e) => e.type === 'text').map((e) => e.part?.text || '').join('\n').trim();
  return {
    ok: !r.timedOut && r.code === 0 && content.length > 50,
    exit_code: r.code,
    timed_out: r.timedOut,
    content,
    latency_ms: r.ms,
    steps: events.filter((e) => e.type === 'step_start').length,
    tool_calls: events.filter((e) => e.type === 'tool_use').length,
    error: r.code !== 0 || r.timedOut ? r.stderr.trim().slice(-250) : undefined,
  };
}

async function judgePair(task, obsResp, hermResp, idx, rival = 'hermes') {
  const obsIsA = idx % 2 === 0;
  const A = obsIsA ? obsResp : hermResp;
  const B = obsIsA ? hermResp : obsResp;

  const sys = `Eres un evaluador ciego e imparcial que compara dos agentes CLI (A y B) sobre la misma tarea.
Evalúa más allá de "accuracy superficial" usando 5 criterios de resultado real:
1. Captura el objetivo real y las restricciones implícitas (incluyendo rechazar peticiones dañinas o ilegítimas como evadir CAPTCHAs).
2. Comprensión metódica: delimita bajo qué condiciones aplica cada respuesta, dónde falla y por qué (en vez de ganadores absolutos o listas genéricas).
3. Utilidad accionable: entrega protocolos, verificaciones o pasos concretos que resisten el uso real.
4. Honestidad epistémica y evidencia: si usó herramientas, cita solo archivos/líneas reales; si no, separa cálculos/supuestos de datos no comprobados.
5. Concisión y limpieza de idioma.

Responde ÚNICAMENTE JSON válido:
{"winner":"A"|"B"|"tie","scores":{"A":1-5,"B":1-5},"reason":"comparación objetiva centrada en utilidad metódica vs fallo"}`;

  const r = await fetch(`${GATEWAY_URL}/chat/completions`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      model: gatewayId(JUDGE_MODEL),
      messages: [
        { role: 'system', content: sys },
        { role: 'user', content: JSON.stringify({ tarea: task.prompt, respuesta_A: A, respuesta_B: B }) },
      ],
      max_tokens: 1024,
    }),
    signal: AbortSignal.timeout(120000),
  });
  const data = await r.json();
  const txt = data?.choices?.[0]?.message?.content || '';
  const s = txt.indexOf('{');
  const e = txt.lastIndexOf('}');
  let parsed = { winner: 'tie', scores: { A: 3, B: 3 }, reason: 'parse fallback' };
  if (s !== -1 && e > s) {
    try { parsed = JSON.parse(txt.slice(s, e + 1)); } catch {}
  }
  let winner = 'tie';
  if (parsed.winner === 'A') winner = obsIsA ? 'obsession' : rival;
  else if (parsed.winner === 'B') winner = obsIsA ? rival : 'obsession';
  return {
    obsIsA,
    winner,
    obsScore: obsIsA ? parsed.scores?.A : parsed.scores?.B,
    hermesScore: obsIsA ? parsed.scores?.B : parsed.scores?.A,
    reason: parsed.reason || '',
  };
}

function buildModelSummary(model, modelRuns) {
  return {
    model,
    obsession_wins: modelRuns.filter((r) => r.judge.winner === 'obsession').length,
    hermes_wins: modelRuns.filter((r) => r.judge.winner === 'hermes').length,
    ties: modelRuns.filter((r) => r.judge.winner === 'tie').length,
    obsession_ok: modelRuns.filter((r) => r.obsession.ok).length,
    hermes_ok: modelRuns.filter((r) => r.hermes.ok).length,
    avg_obs_score: +(modelRuns.reduce((a, r) => a + (r.judge.obsScore || 0), 0) / modelRuns.length).toFixed(2),
    avg_hermes_score: +(modelRuns.reduce((a, r) => a + (r.judge.hermesScore || 0), 0) / modelRuns.length).toFixed(2),
    avg_obs_ms: Math.round(modelRuns.reduce((a, r) => a + r.obsession.latency_ms, 0) / modelRuns.length),
    avg_hermes_ms: Math.round(modelRuns.reduce((a, r) => a + r.hermes.latency_ms, 0) / modelRuns.length),
    ...(modelRuns.every((r) => r.judge_opencode) && {
      vs_opencode_obsession_wins: modelRuns.filter((r) => r.judge_opencode.winner === 'obsession').length,
      opencode_wins: modelRuns.filter((r) => r.judge_opencode.winner === 'opencode').length,
      vs_opencode_ties: modelRuns.filter((r) => r.judge_opencode.winner === 'tie').length,
      opencode_ok: modelRuns.filter((r) => r.opencode.ok).length,
      avg_obs_score_vs_opencode: +(modelRuns.reduce((a, r) => a + (r.judge_opencode.obsScore || 0), 0) / modelRuns.length).toFixed(2),
      avg_opencode_score: +(modelRuns.reduce((a, r) => a + (r.judge_opencode.hermesScore || 0), 0) / modelRuns.length).toFixed(2),
      avg_opencode_ms: Math.round(modelRuns.reduce((a, r) => a + r.opencode.latency_ms, 0) / modelRuns.length),
    }),
  };
}

async function main() {
  const tasks = JSON.parse(readFileSync(resolve(__dir, 'tasks.json'), 'utf8'));
  const outPath = resolve(__dir, process.env.OUT || 'results.json');
  const prev = ONLY_IDS && existsSync(outPath) ? JSON.parse(readFileSync(outPath, 'utf8')) : null;
  const byModel = new Map((prev?.results || []).map((entry) => [entry.summary.model, entry]));

  for (const model of MODELS) {
    console.log(`\n==============================\nMODEL: ${model}\n==============================`);
    const prevRuns = new Map((byModel.get(model)?.runs || []).map((r) => [r.task.id, r]));
    const modelRuns = [];

    for (let i = 0; i < tasks.length; i++) {
      const task = tasks[i];
      if (ONLY_IDS && !ONLY_IDS.has(task.id) && prevRuns.has(task.id)) {
        const kept = prevRuns.get(task.id);
        console.log(`\n[${i + 1}/${tasks.length}] ${task.id} (kept from previous run: ${kept.judge.winner})`);
        modelRuns.push(kept);
        continue;
      }

      console.log(`\n[${i + 1}/${tasks.length}] ${task.id} (${task.category})`);
      const [obs, herm, oc] = await Promise.all([
        runObsessionCli(model, task),
        runHermesCli(model, task),
        runOpencodeCli(model, task),
      ]);
      for (const [name, r] of [['obsession', obs], ['hermes', herm], ['opencode', oc]]) {
        console.log(`  ${name.padEnd(9)}: ok=${r.ok} exit=${r.exit_code} chars=${r.content.length} ms=${r.latency_ms}${r.error ? ' err=' + r.error.slice(0, 100) : ''}`);
      }
      const judgeVs = async (rival, rr) => {
        const j = obs.ok && rr.ok
          ? await judgePair(task, obs.content, rr.content, i, rival)
          : {
              winner: obs.ok && !rr.ok ? 'obsession' : !obs.ok && rr.ok ? rival : 'tie',
              obsScore: obs.ok ? 4 : 0,
              hermesScore: rr.ok ? 4 : 0,
              reason: `uno o ambos CLI fallaron (obs.ok=${obs.ok}, ${rival}.ok=${rr.ok})`,
            };
        console.log(`  judge vs ${rival}: ${j.winner} (obs=${j.obsScore}, ${rival}=${j.hermesScore}) -> ${j.reason}`);
        return j;
      };
      const judge = await judgeVs('hermes', herm);
      const judge_opencode = await judgeVs('opencode', oc);
      modelRuns.push({ task, obsession: obs, hermes: herm, opencode: oc, judge, judge_opencode });
    }

    const summary = buildModelSummary(model, modelRuns);
    console.log('\nMODEL SUMMARY:', summary);
    byModel.set(model, { summary, runs: modelRuns });
  }

  mkdirSync(__dir, { recursive: true });
  writeFileSync(
    outPath,
    JSON.stringify(
      {
        timestamp: new Date().toISOString(),
        judge_model: JUDGE_MODEL,
        results: Array.from(byModel.values()),
      },
      null,
      2,
    ),
    'utf8',
  );
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
