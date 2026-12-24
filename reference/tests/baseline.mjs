// Прогон эталонной JS-версии по testdata. Нужны Node 22+ и ffmpeg в PATH.
//   node reference/tests/baseline.mjs            таблица точности
//   node reference/tests/baseline.mjs --write    заодно обновить expected.json и testdata/golden/*.csv
import { execFileSync } from 'node:child_process';
import { readFileSync, readdirSync, writeFileSync, mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { createAnalyzer, createTracker, createGate, wrapBeats } from '../web/tracker.js';
import { createSession } from '../web/session.js';
import { FORM, BARS, compile } from '../web/song.js';

const dir = fileURLToPath(new URL('../../testdata/', import.meta.url)), write = process.argv.includes('--write');
const cycles = compile(FORM, BARS), RTL = .05, LOOK = .1, BLOCK = 512;
const decode = (file, ch) => { const b = execFileSync('ffmpeg', ['-v', 'error', '-i', file, '-f', 'f32le', '-'], { maxBuffer: 1e9 }), all = new Float32Array(b.buffer.slice(b.byteOffset, b.byteOffset + b.length)); return Array.from({ length: ch }, (_, c) => all.filter((_, i) => i % ch === c)); };
const pct = (a, p) => { const s = [...a].sort((x, y) => x - y); return s[Math.min(s.length - 1, Math.floor(p * s.length))]; };

// Покадровые данные: анализ и трекер по отдельности, чтобы искать расхождение по шагам
function golden(name, sr, mic) {
  const an = createAnalyzer(sr), tr = createTracker(sr / an.hop), gate = createGate(), rows = ['frame,end_sample,onset,rms,em,c,g,d,beat,bpm,confidence']; let started = false, k = 0, est = null;
  const f6 = x => +x.toFixed(6);
  an.push(mic, null, f => {
    const g = gate(f); let e = null;
    if (!started) { if (g.start) { tr.reset(0, 83); started = true; est = null; } }
    else { tr.step(f, [0, 1, 2, 3], g.sounding); if (++k % 4 === 0) e = tr.estimate(); }
    rows.push([rows.length - 1, f.end, f6(f.onset), f6(f.rms), ...[...f.scores].map(f6), ...(e ? [f6(e.beat), f6(e.bpm), f6(e.confidence)] : ['', '', ''])].join(','));
  });
  mkdirSync(dir + 'golden', { recursive: true }); writeFileSync(`${dir}golden/${name}.csv`, rows.join('\n') + '\n');
}

const expected = {};
for (const file of readdirSync(dir).filter(f => f.endsWith('.beats.json')).sort()) {
  const name = file.replace('.beats.json', ''), { sample_rate: sr, beats } = JSON.parse(readFileSync(dir + file)), [a] = decode(`${dir}${name}.flac`, 1);
  const truth = t => { let i = 0; while (i + 1 < beats.length && beats[i + 1][0] <= t) i++; if (i + 1 >= beats.length || t < beats[0][0] || beats[i][1] === null) return null; const spb = beats[i + 1][0] - beats[i][0]; return { pos: beats[i][1] + (t - beats[i][0]) / spb, spb }; };
  const an = createAnalyzer(sr), s = createSession({ fps: sr / an.hop, cycles, start: 1, bpm: 83, rtl: RTL }), hits = []; let lock = null;
  for (let p = 0; p + BLOCK <= a.length; p += BLOCK) {
    an.push(a.subarray(p, p + BLOCK), null, f => s.onFrame(f, f.end / sr - f.lag));
    const now = (p + BLOCK) / sr; hits.push(...s.pull(now, LOOK)); if (lock === null && s.view(now).phase === 'playing') lock = now - beats[0][0];
  }
  const r = hits.map(h => { const u = truth(h.when + RTL); return u && { d: wrapBeats(h.beat - u.pos), spb: u.spb }; }).filter(Boolean), ok = r.filter(x => Math.abs(x.d) < .25).map(x => Math.abs(x.d * x.spb * 1000));
  expected[name] = { median_ms: +pct(ok, .5).toFixed(1), p95_ms: +pct(ok, .95).toFixed(1), lost_percent: +(100 * (r.length - ok.length) / r.length).toFixed(1), lock_seconds: +lock.toFixed(1), hits: r.length };
  console.log(name.padEnd(22), JSON.stringify(expected[name]));
  if (write && ['steady-83-acoustic', 'steady-97-44100hz'].includes(name)) golden(name, sr, a);
}
if (write) { writeFileSync(dir + 'expected.json', JSON.stringify(expected, null, 1) + '\n'); golden('real-guitar-80bpm', 48000, decode(dir + 'real-guitar-80bpm.flac', 2)[0]); }
