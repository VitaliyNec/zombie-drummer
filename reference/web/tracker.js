// Слух: превращает звук гитары в позицию внутри четырёхтактового цикла и темп.
// Здесь нет ни DOM, ни Web Audio, поэтому модуль целиком проверяется в Node.

import { makeFFT } from './fft.js';
import { createCanceller } from './echo.js';

export const BEATS = 16;                       // цикл = 4 такта по 4 доли
const clamp = (x, a, b) => Math.min(b, Math.max(a, x));
export const wrapBeats = d => d - BEATS * Math.round(d / BEATS);   // в [-8, 8]

// ---------- Аккорды ----------
// root — класс высоты баса, notes — состав. E=4, F#=6, G=7, A=9, B=11, C=0, D=2.
export const CHORDS = {
  Em:   { bass: 4, notes: [4, 7, 11] },
  C:    { bass: 0, notes: [0, 4, 7] },
  G:    { bass: 7, notes: [7, 11, 2] },
  'D/F#': { bass: 6, notes: [2, 6, 9] },
};
const HARMONICS = [[0, 1], [7, .35], [4, .12]];   // обертоны струны: октава+квинта, октавы+терция

function template({ bass, notes }, shift) {
  const v = new Float32Array(24);               // 12 басовых классов + 12 верхних
  const add = (off, pc, w) => { v[off + ((pc + shift) % 12 + 12) % 12] += w; };
  add(0, bass, 1.2);
  if (bass === 6) add(0, 2, .7);                // D/F# часто берут как обычный D
  add(0, (bass + 7) % 12, bass === 6 ? 0 : .35);
  notes.forEach((n, i) => HARMONICS.forEach(([h, w]) => add(12, n + h, w * (i === 1 ? .8 : 1))));
  return normalize(v);
}
function normalize(v) {
  for (const o of [0, 12]) {
    let m = 0, e = 0;
    for (let i = 0; i < 12; i++) m += v[o + i] / 12;
    for (let i = 0; i < 12; i++) { v[o + i] -= m; e += v[o + i] ** 2; }
    const g = e > 1e-12 ? Math.sqrt((o ? .6 : .4) / e) : 0;
    for (let i = 0; i < 12; i++) v[o + i] *= g;
  }
  return v;
}

// ---------- Прореживание до ~12 кГц: гитаре выше не нужно, а вычитать барабаны так дешевле ----------
export function createDecimator(sr) {
  const dec = Math.max(1, Math.round(sr / 12000)), taps = dec * 12 + 1, fir = new Float32Array(taps), hist = new Float32Array(taps * 2);
  let h = 0, n = 0, sum = 0;
  for (let i = 0; i < taps; i++) {
    const x = i - (taps - 1) / 2, fc = .42 / dec;
    fir[i] = (x ? Math.sin(2 * Math.PI * fc * x) / (Math.PI * x) : 2 * fc) * (.54 - .46 * Math.cos(2 * Math.PI * i / (taps - 1))); sum += fir[i];
  }
  for (let i = 0; i < taps; i++) fir[i] /= sum;
  const push = x => {                             // новый отсчёт или null
    hist[h] = hist[h + taps] = x; h = (h + 1) % taps;
    if (++n % dec) return null;
    let y = 0; for (let i = 0; i < taps; i++) y += fir[i] * hist[h + i];
    return y;
  };
  return { rate: sr / dec, push };
}

// ---------- Анализатор: блоки звука -> кадры ~100 Гц ----------
// path — измеренный путь барабанов в микрофон (см. echo.js) или null, если их не слышно
export function createAnalyzer(sr, { shift = 0, path = null } = {}) {
  const hop = Math.round(sr / 100), names = Object.keys(CHORDS);
  const templates = names.map(n => template(CHORDS[n], shift));
  const LAG = .028;                              // от удара по струнам до пика onset, измерено тестом
  const inMic = createDecimator(sr), inRef = createDecimator(sr), sr2 = inMic.rate;
  let cancel = path && createCanceller(path, sr2);
  const KEEP = Math.round(sr2 * 5), rawMic = new Float32Array(KEEP), rawRef = new Float32Array(KEEP); let kept = 0;   // последние 5 с до вычитания
  const N1 = 256, N2 = 2048, clean = new Float32Array(N2), drums = new Float32Array(N1), fftOn = makeFFT(N1), fftCh = makeFFT(N2);
  let hc = 0, hd = 0, count = 0, total = 0, tick = 0;

  // Полосы для атак, 90 Гц..5 кГц; внизу полосы не уже одного бина
  const top = Math.min(N1 / 2, Math.round(N1 * 5000 / sr2)), edges = [2];
  for (let i = 1; edges.at(-1) < top; i++) edges.push(Math.min(top, Math.max(edges.at(-1) + 1, Math.round(2 * 1.2 ** i))));
  const B = edges.length - 1, bands = [0, 1, 2].map(() => new Float32Array(B)), own = new Float32Array(B);
  // Карта бинов для хромы
  const map = [];
  for (let k = 1; k < N2 / 2; k++) {
    const f = k * sr2 / N2; if (f < 74 || f > 1500) continue;
    const midi = 69 + 12 * Math.log2(f / 440), pc = Math.round(midi), w = Math.exp(-.5 * ((midi - pc) / .28) ** 2);
    map.push([k, (f < 205 ? 0 : 12) + ((pc % 12) + 12) % 12, w]);
  }
  let mean = 0, peak = .2;
  const scores = new Float32Array(names.length), chroma = new Float32Array(24);
  const sumBand = (m, b) => { let s = 0; for (let k = edges[b]; k < edges[b + 1]; k++) s += m[k]; return s / (edges[b + 1] - edges[b]); };

  function frame() {
    if (cancel) { const m = fftOn.magnitude(drums, hd); for (let b = 0; b < B; b++) own[b] = sumBand(m, b); }
    const m1 = fftOn.magnitude(clean, hc), cur = bands[tick % 3], ref = bands[(tick + 1) % 3]; let flux = 0;
    for (let b = 0; b < B; b++) {
      const s = sumBand(m1, b);                   // что фильтр не довычел, гасим по спектру
      cur[b] = Math.log1p(400 * Math.max(s * .15, s - .35 * own[b]));
      flux += Math.max(0, cur[b] - ref[b]) / B;
    }
    let e = 0; for (let i = 1; i <= N1; i++) e += clean[(hc + N2 - i) % N2] ** 2;
    const rms = Math.sqrt(e / N1);
    mean += (flux - mean) * .008;
    peak = Math.max(flux, peak + (Math.max(.12, mean * 3) - peak) * .004);
    const onset = clamp((flux - 1.4 * mean) / (peak * .75 - 1.4 * mean + 1e-6), 0, 1);

    if (tick % 2 === 0) {
      const m2 = fftCh.magnitude(clean, hc);
      chroma.fill(0);
      for (const [k, i, w] of map) chroma[i] += w * Math.sqrt(m2[k]);
      normalize(chroma);
      for (let c = 0; c < names.length; c++) { let d = 0; for (let i = 0; i < 24; i++) d += chroma[i] * templates[c][i]; scores[c] = d; }
    }
    tick++;
    return { onset, rms, scores, end: total, lag: LAG };
  }

  return {
    hop, names,
    setPath(p) { cancel = p && createCanceller(p, sr2); },
    recent() {
      if (kept < KEEP) return null;
      const from = kept % KEEP, order = a => { const o = new Float32Array(KEEP); o.set(a.subarray(from)); o.set(a.subarray(0, from), KEEP - from); return o; };
      return { mic: order(rawMic), ref: order(rawRef), rate: sr2 };
    },
    // mic и ref — одновременные блоки: микрофон и то, что мы сами отдали на выход
    push(mic, ref, onFrame) {
      for (let i = 0; i < mic.length; i++) {
        const x = inMic.push(mic[i]), r = inRef.push(ref ? ref[i] : 0); total++;
        if (x !== null) {
          rawMic[kept % KEEP] = x; rawRef[kept++ % KEEP] = r;
          const [e, y] = cancel ? cancel(x, r) : [x, 0];
          clean[hc] = e; hc = (hc + 1) % N2; drums[hd] = y; hd = (hd + 1) % N1;
        }
        if (++count === hop) { count = 0; onFrame(frame()); }
      }
    },
  };
}

// ---------- Порог: где тишина, где игра, где первый удар ----------
export function createGate({ min = .0015, ratio = 4 } = {}) {
  let floor = 0, heard = 0, warm = 0;
  return ({ rms, onset }) => {
    if (warm < 40) {                                      // первые 0,4 с слушаем только фон
      floor = Math.max(floor, Math.min(rms, .02)); warm++;
      return { sounding: false, start: false, threshold: floor * ratio };
    }
    floor = rms < floor ? floor + (rms - floor) * .1 : Math.min(floor * 1.0006, .02);
    const threshold = Math.max(min, floor * ratio), loud = rms > threshold;
    heard = loud ? 1 : Math.max(0, heard - .01);          // секунда на затухание
    return { sounding: heard > 0, start: loud && onset > .5, threshold };
  };
}

// ---------- Трекер: байесовский фильтр «указатель такта» ----------
// Состояние — пара (темп, место в цикле). Наблюдения — атаки и сходство с аккордами.
// Каждый кадр масса сдвигается на шаг вперёд; темп может меняться только на границе доли.
const profileAt = x => {                        // где внутри доли ждём удар по струнам
  const g = (c, w, s) => w * Math.exp(-.5 * ((x - c) / s) ** 2);
  return g(0, 1, .035) + g(1, 1, .035) + g(.5, .75, .035) + g(.25, .34, .03) + g(.75, .4, .03);
};

export function createTracker(fps, { minBpm = 52, maxBpm = 150, onsetGain = 1.1, chordGain = .16, chordLag = .1, tempoLambda = 90 } = {}) {
  const tempos = [];
  for (let L = Math.ceil(60 * fps / maxBpm); L <= Math.floor(60 * fps / minBpm); L += L < 80 ? 1 : 2) {
    tempos.push({ L, n: L * BEATS, p: new Float64Array(L * BEATS), head: 0,
      w: Float32Array.from({ length: L }, (_, q) => profileAt(q / L) - .3) });
  }
  const T = tempos.length;
  const trans = tempos.map(a => {
    const r = tempos.map(b => Math.exp(-tempoLambda * Math.abs(b.L / a.L - 1)));
    const s = r.reduce((x, y) => x + y); return r.map(x => x / s);
  });
  const bins = new Float64Array(BEATS * 16), lagFrames = Math.round(chordLag * fps);

  // Начальная гипотеза: позиция beat почти точно известна, темп — примерно
  function reset(beat, bpm, spread = .13) {
    let s = 0;
    for (const t of tempos) {
      t.head = 0;
      const prior = Math.exp(-.5 * (Math.log(60 * fps / t.L / bpm) / spread) ** 2) + 2e-3;
      for (let j = 0; j < t.n; j++) {
        const d = Math.abs(wrapBeats(j / t.L - beat));
        const v = prior / t.L * (Math.exp(-.5 * (d / .06) ** 2) + (d < 6 ? 2e-5 : 1e-5));
        t.p[j] = v; s += v;
      }
    }
    for (const t of tempos) for (let j = 0; j < t.n; j++) t.p[j] /= s;
  }

  const mix = new Float64Array(T), of = new Float32Array(128);
  // chordOfBar: индексы аккордов четырёх тактов текущего цикла
  function step({ onset, scores }, chordOfBar, active = true) {
    // 1. Сдвиг на кадр: двигаем не массу, а начало отсчёта
    for (const t of tempos) t.head = (t.head + t.n - 1) % t.n;
    // 2. Смена темпа на границах долей
    for (let b = 0; b < BEATS; b++) {
      for (let i = 0; i < T; i++) { const t = tempos[i]; mix[i] = t.p[(t.head + b * t.L) % t.n]; }
      for (let i = 0; i < T; i++) {
        let v = 0; for (let k = 0; k < T; k++) v += mix[k] * trans[k][i];
        const t = tempos[i]; t.p[(t.head + b * t.L) % t.n] = v;
      }
    }
    // 3. Правдоподобие
    let max = -9; for (const c of chordOfBar) max = Math.max(max, scores[c]);
    const cl = chordOfBar.map(c => active ? Math.exp(chordGain * (scores[c] - max)) : 1);
    let s = 0;
    for (const t of tempos) {
      const { L, n, p, w } = t, hit = active && onset > .05;
      if (hit) for (let q = 0; q < L; q++) of[q] = Math.exp(onsetGain * onset * w[q]);
      let j = t.head;
      for (let b = 0; b < BEATS; b++) for (let q = 0; q < L; q++) {
        const pos = b * L + q - lagFrames, bar = ((pos + n) % n) / (4 * L) | 0;
        let v = p[j] * cl[bar]; if (hit) v *= of[q];
        p[j] = v; s += v; if (++j === n) j = 0;
      }
    }
    for (const t of tempos) for (let j = 0; j < t.n; j++) t.p[j] = t.p[j] / s + 1e-12;
  }

  // Самая вероятная позиция, темп вокруг неё и доля массы рядом
  function estimate() {
    bins.fill(0);
    for (const t of tempos) for (let k = 0, j = t.head; k < t.n; k++) { bins[(k / t.L * 16 + .5 | 0) % bins.length] += t.p[j]; if (++j === t.n) j = 0; }
    let best = 0, bv = -1; const B = bins.length;
    for (let i = 0; i < B; i++) { const v = bins[(i + B - 1) % B] + bins[i] + bins[(i + 1) % B]; if (v > bv) { bv = v; best = i; } }
    const c = best / 16; let m = 0, dx = 0, rate = 0;
    for (const t of tempos) for (let k = 0, j = t.head; k < t.n; k++) {
      const d = wrapBeats(k / t.L - c);
      if (d > -.22 && d < .22) { const v = t.p[j]; m += v; dx += v * d; rate += v / t.L; }
      if (++j === t.n) j = 0;
    }
    return { beat: (c + dx / m + BEATS) % BEATS, bpm: 60 * fps * rate / m, confidence: m };
  }
  return { reset, step, estimate };
}

// ---------- Часы: плавно следуют за трекером, а при потере места перескакивают ----------
// Чистые функции над { beat, time, bpm }: beat — сквозная доля песни, time — время микрофона.
export const beatAt = (clock, t) => clock.beat + (t - clock.time) * clock.bpm / 60;
export const timeOf = (clock, beat) => clock.time + (beat - clock.beat) * 60 / clock.bpm;

export function followClock(clock, est, t, { phaseGain = .09, tempoGain = .06 } = {}) {
  const now = beatAt(clock, t), err = wrapBeats(est.beat - now);
  if (est.confidence < .45) return { ...clock, beat: now, time: t, off: 0 };
  if (Math.abs(err) > .3) {                     // гитарист ушёл: ждём подтверждения и прыгаем
    const off = (clock.off || 0) + 1;
    return off > 25 ? { beat: now + err, time: t, bpm: est.bpm, off: 0, jumped: true } : { ...clock, beat: now, time: t, off };
  }
  return { beat: now + phaseGain * err, time: t, bpm: clock.bpm + tempoGain * (est.bpm - clock.bpm), off: 0 };
}
