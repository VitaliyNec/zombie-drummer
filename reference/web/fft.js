// FFT по основанию 2
export function makeFFT(n) {
  const cos = new Float32Array(n / 2), sin = new Float32Array(n / 2), rev = new Uint32Array(n), win = new Float32Array(n), bits = Math.log2(n);
  for (let i = 0; i < n / 2; i++) { cos[i] = Math.cos(2 * Math.PI * i / n); sin[i] = -Math.sin(2 * Math.PI * i / n); }
  for (let i = 0; i < n; i++) { win[i] = .5 - .5 * Math.cos(2 * Math.PI * i / n); let r = 0; for (let b = 0; b < bits; b++) r |= ((i >> b) & 1) << (bits - 1 - b); rev[i] = r; }
  function run(re, im) {
    for (let size = 2; size <= n; size *= 2) {
      const half = size / 2, step = n / size;
      for (let s = 0; s < n; s += size) for (let k = 0; k < half; k++) {
        const a = s + k, b = a + half, c = cos[k * step], d = sin[k * step], tr = re[b] * c - im[b] * d, ti = re[b] * d + im[b] * c;
        re[b] = re[a] - tr; im[b] = im[a] - ti; re[a] += tr; im[a] += ti;
      }
    }
  }
  const re = new Float32Array(n), im = new Float32Array(n), mag = new Float32Array(n / 2);
  return {
    // спектр последних n отсчётов кольцевого буфера с окном Ханна; head — самый старый отсчёт
    magnitude(ring, head) {
      const m = ring.length, from = head + m - n;
      for (let i = 0; i < n; i++) { re[rev[i]] = ring[(from + i) % m] * win[i]; im[i] = 0; }
      run(re, im); for (let i = 0; i < n / 2; i++) mag[i] = Math.hypot(re[i], im[i]) * 4 / n;
      return mag;
    },
    forward(x) { const a = new Float32Array(n), b = new Float32Array(n); for (let i = 0; i < x.length; i++) a[rev[i]] = x[i]; run(a, b); return { re: a, im: b }; },
    inverse(xr, xi) { const a = new Float32Array(n), b = new Float32Array(n); for (let i = 0; i < n; i++) { a[rev[i]] = xr[i]; b[rev[i]] = -xi[i]; } run(a, b); return a.map(v => v / n); },
  };
}
