// Aggregates N repeated run_compare results: per model and rival, wins/ties/losses,
// mean paired score difference with a paired bootstrap 95% CI (pairs = task x run).
import { readFileSync } from 'node:fs';

const files = process.argv.slice(2);
if (!files.length) { console.error('uso: node aggregate.mjs results-*.json'); process.exit(1); }

function lcg(seed) { let s = seed >>> 0; return () => ((s = (1664525 * s + 1013904223) >>> 0) / 2 ** 32); }
export function bootstrapCI(diffs, iters = 10000, seed = 7) {
  const rnd = lcg(seed), n = diffs.length, means = [];
  for (let i = 0; i < iters; i++) {
    let sum = 0;
    for (let j = 0; j < n; j++) sum += diffs[Math.floor(rnd() * n)];
    means.push(sum / n);
  }
  means.sort((a, b) => a - b);
  return [means[Math.floor(0.025 * iters)], means[Math.floor(0.975 * iters)]];
}

const rows = new Map(); // key model|rival -> {w,t,l,diffs,byTask}
for (const f of files) {
  const d = JSON.parse(readFileSync(f, 'utf8'));
  for (const { summary, runs } of d.results) {
    for (const r of runs) {
      for (const [rival, j] of [['hermes', r.judge], ['opencode', r.judge_opencode]]) {
        if (!j) continue;
        const k = `${summary.model}|${rival}`;
        const row = rows.get(k) || { w: 0, t: 0, l: 0, diffs: [], byTask: {} };
        if (j.winner === 'obsession') row.w++; else if (j.winner === 'tie') row.t++; else row.l++;
        row.diffs.push((j.obsScore || 0) - (j.hermesScore || 0));
        const bt = (row.byTask[r.task.id] ||= { w: 0, n: 0 });
        bt.n++; if (j.winner === 'obsession') bt.w++;
        rows.set(k, row);
      }
    }
  }
}

const out = [];
for (const [k, r] of rows) {
  const [model, rival] = k.split('|');
  const mean = r.diffs.reduce((a, b) => a + b, 0) / r.diffs.length;
  const [lo, hi] = bootstrapCI(r.diffs);
  out.push({ model, rival, pairs: r.diffs.length, obsession_wins: r.w, ties: r.t, rival_wins: r.l,
    mean_score_diff: +mean.toFixed(2), ci95: [+lo.toFixed(2), +hi.toFixed(2)],
    by_task: Object.fromEntries(Object.entries(r.byTask).map(([t, v]) => [t, `${v.w}/${v.n}`])) });
}
console.log(JSON.stringify(out, null, 2));

// self-check: a constant difference has a degenerate CI at that value
const [a, b] = bootstrapCI([1, 1, 1, 1], 200);
if (a !== 1 || b !== 1) throw new Error('bootstrapCI self-check failed');
