// Саундчек и вычитание собственных барабанов из микрофона.
// Мы точно знаем, что отдали звуковой карте, поэтому можем измерить путь «динамик -> комната -> микрофон»
// и вычесть барабаны из записи. Из того же замера получается полная задержка звука.
import { makeFFT } from './fft.js';

export const SWEEP = .9;                          // секунды: свист
export const TAIL = .75;                          // и ожидание эха

export function sweepBuffer(ctx) {                 // скользящий тон 90 Гц -> 5 кГц
  const sr = ctx.sampleRate, n = Math.ceil(sr * SWEEP), b = ctx.createBuffer(1, n, sr), d = b.getChannelData(0), k = Math.log(5000 / 90);
  for (let i = 0; i < n; i++) { const t = i / sr, edge = Math.min(1, t / .03, (SWEEP - t) / .03); d[i] = .22 * edge * Math.sin(2 * Math.PI * 90 * SWEEP / k * (Math.exp(t / SWEEP * k) - 1)); }
  return b;
}

const ffts = {};
const fftOf = n => ffts[n] ??= makeFFT(n);

// mic и ref — одновременная запись микрофона и того, что ушло на выход, с частотой sr (после прореживания).
// Годится и для свиста, и для обычной игры: гитара в микрофоне с нашими барабанами не связана и в среднем гасится.
export function measurePath(mic, ref, sr, need = 9) {
  const N = 2 ** Math.ceil(Math.log2(mic.length * 1.3)), fft = fftOf(N), X = fft.forward(mic), R = fft.forward(ref), pw = new Float32Array(N);
  for (let i = 0; i < N; i++) pw[i] = R.re[i] ** 2 + R.im[i] ** 2;
  // Сглаженный спектр барабанов: по нему отличаем частоты, где есть что измерять
  const half = Math.round(40 * N / sr), sm = new Float32Array(N); let acc = 0, top = 0;
  for (let i = -half; i < N; i++) { acc += pw[(i + half) % N] - (i - half - 1 >= -half ? pw[(i - half - 1 + N) % N] : 0); if (i >= 0) { sm[i] = Math.max(0, acc) / (2 * half + 1); top = Math.max(top, sm[i]); } }
  if (top < 1e-9) return null;
  const dr = new Float32Array(N), di = new Float32Array(N), hr = new Float32Array(N), hi = new Float32Array(N);
  for (let i = 0; i < N; i++) {
    const f = Math.min(i, N - i) * sr / N; if (f < 100 || f > 4200) continue;
    const re = X.re[i] * R.re[i] + X.im[i] * R.im[i], im = X.im[i] * R.re[i] - X.re[i] * R.im[i], g = 1 / (Math.hypot(re, im) ** .7 + 1e-9), p = pw[i] + sm[i] + top * 1e-4;
    dr[i] = re * g; di[i] = im * g; hr[i] = re / p; hi[i] = im / p;
  }
  const d = fft.inverse(dr, di), end = Math.round(sr * .7); let at = 0, e = 0;      // отбелённая корреляция даёт острый пик
  for (let i = 0; i < end; i++) { if (Math.abs(d[i]) > Math.abs(d[at])) at = i; e += d[i] ** 2; }
  const clarity = Math.abs(d[at]) / (Math.sqrt(e / end) + 1e-12);
  if (clarity < need) return null;                 // барабанов в микрофоне не слышно
  return { delay: at / sr, clarity, response: fft.inverse(hr, hi).slice(0, end) };
}

// Адаптивный фильтр (NLMS): стартует с измеренного пути и подстраивается, если что-то сдвинулось
export function createCanceller(path, sr) {
  const start = Math.max(0, Math.round((path.delay - .02) * sr)), L = Math.round(sr * .13), w = new Float32Array(L), N = L + start + 1;
  for (let i = 0; i < L; i++) w[i] = (path.response[start + i] || 0) * Math.min(1, (L - i) / (L * .15));
  const ring = new Float32Array(2 * N); let head = 0, energy = 0, echo = 0, rest = 1e-6, quiet = N;
  return (x, r) => {
    head = head ? head - 1 : N - 1; ring[head] = ring[head + N] = r; quiet = Math.abs(r) > 1e-5 ? 0 : quiet + 1;
    const o = head + start, a = ring[o], b = ring[o + L] ?? 0; energy = Math.max(0, energy + a * a - b * b);
    if (quiet > N) { energy = 0; return [x, 0]; }
    let y = 0; for (let i = 0; i < L; i++) y += w[i] * ring[o + i];
    const e = x - y; echo += (y * y - echo) * .004; rest += (e * e - rest) * .004;
    const mu = .25 * Math.min(1, echo / (rest * 4 + 1e-9)) * e / (energy + L * 2e-6);     // громче гитара — осторожнее шаг
    if (energy > L * 1e-6) for (let i = 0; i < L; i++) w[i] += mu * ring[o + i];
    return [e, y];
  };
}
