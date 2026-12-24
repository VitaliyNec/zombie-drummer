// Ударная установка из записанных сэмплов: слой по силе удара, своя обработка у каждого барабана, общая комната.
import { KITS } from './kits.js';

const load = name => fetch(`kit-${name}.mp3`).then(r => { if (!r.ok) throw new Error('не загрузились звуки барабанов'); return r.arrayBuffer(); });

// gain — громкость в миксе, hp — срез низа, eq — [частота, дБ, добротность], room — посыл в комнату
const TOM = { gain: .62, hp: 75, eq: [[380, -4, 1], [3800, 8, .8]], room: .3 };
const STRIPS = {
  K: { gain: .8, pan: 0, hp: 36, eq: [[75, 1, 1], [320, -5, 1], [3400, 15, .7]], room: .07 },
  S: { gain: .85, pan: .08, hp: 90, eq: [[210, 3, 1.2], [520, -3, 1.2], [5200, 6, .8]], room: .34 },
  T: { ...TOM, pan: .2 }, M: { ...TOM, pan: -.15 }, F: { ...TOM, pan: -.45, hp: 55 },
  H: { gain: .56, pan: .38, hp: 380, eq: [[9000, 2, .7]], room: .08 },
  O: { gain: .48, pan: .38, hp: 320, eq: [[7000, 3, .7]], room: .14 },
  C: { gain: .5, pan: .45, hp: 420, eq: [[6500, 6, .6]], room: .2 },
  D: { gain: .5, pan: -.5, hp: 420, eq: [[6500, 6, .6]], room: .2 },
  R: { gain: .4, pan: -.55, hp: 300, eq: [[6000, 3, .7]], room: .14 },
};
const SOURCE = { T: ['T', 1.2], M: ['T', 1] };    // подвесной том в наборе один: высокий получаем сдвигом тона
const HATS = 'HO';

function roomImpulse(ctx) {                       // небольшая живая комната: ранние отражения и плотный хвост
  const sr = ctx.sampleRate, n = Math.ceil(sr * .9), ir = ctx.createBuffer(2, n, sr);
  for (let c = 0; c < 2; c++) {
    const d = ir.getChannelData(c); let lp = 0;
    for (let i = 0; i < n; i++) {
      const t = i / sr, x = Math.random() * 2 - 1, k = .12 + .6 * Math.exp(-t / .16);   // верх гаснет раньше низа
      lp += k * (x - lp); d[i] = t < .011 ? 0 : lp * (.7 * Math.exp(-t / .07) + .3 * Math.exp(-t / .22));
    }
    for (const [t, g] of [[.0061, .5], [.0097, .4], [.0143, .45], [.0212, .3], [.0307, .22]]) d[Math.round(sr * (t + c * .0013))] += g;
  }
  return ir;
}

export function createKit(ctx) {
  const out = ctx.createGain(), bus = ctx.createDynamicsCompressor(), limit = ctx.createDynamicsCompressor(), room = ctx.createConvolver(), wet = ctx.createGain();
  bus.threshold.value = -16; bus.ratio.value = 3.2; bus.attack.value = .018; bus.release.value = .12; bus.knee.value = 8;
  limit.threshold.value = -3; limit.ratio.value = 20; limit.attack.value = .001; limit.release.value = .06; limit.knee.value = 0;
  room.buffer = roomImpulse(ctx); wet.gain.value = .55;
  room.connect(wet).connect(bus); bus.connect(limit).connect(out).connect(ctx.destination);

  const strips = Object.fromEntries(Object.entries(STRIPS).map(([k, s]) => {
    const input = ctx.createGain(), hp = ctx.createBiquadFilter(), pan = ctx.createStereoPanner(), send = ctx.createGain();
    hp.type = 'highpass'; hp.frequency.value = s.hp; input.gain.value = s.gain; pan.pan.value = s.pan; send.gain.value = s.room;
    const last = s.eq.reduce((from, [f, g, q]) => { const b = ctx.createBiquadFilter(); b.type = 'peaking'; b.frequency.value = f; b.gain.value = g; b.Q.value = q; from.connect(b); return b; }, input.connect(hp));
    last.connect(pan).connect(bus); pan.connect(send).connect(room);
    return [k, input];
  }));

  const cache = {}; let buffer = null, map = null, shift = 0, openHat = null, lastLayer = {}; const live = new Set();
  return {
    output: out,
    // Из колонок играем моно: тогда путь до микрофона один и барабаны вычитаются чище
    setMono(on) { out.channelCountMode = 'explicit'; out.channelCount = on ? 1 : 2; },
    async use(name) {
      const buf = await (cache[name] ??= load(name).then(a => ctx.decodeAudioData(a)).catch(e => { delete cache[name]; throw e; }));
      const d = buf.getChannelData(0), end = Math.floor(.2 * buf.sampleRate); let top = 0;
      for (let i = 1; i < end; i++) if (Math.abs(d[i]) > Math.abs(d[top])) top = i;
      buffer = buf; map = KITS[name].samples; shift = top / buf.sampleRate - KITS[name].mark;    // декодеры MP3 сдвигают звук по-разному
    },
    setVolume(v) { out.gain.setTargetAtTime(v, ctx.currentTime, .02); },
    hit(inst, vel, when) {
      if (!buffer) return;
      const [key, rate] = SOURCE[inst] ?? [inst, 1], layers = map[key];
      let l = Math.min(4, Math.max(0, Math.round(vel * 5 - 1 + (Math.random() - .5) * .9)));
      if (l === lastLayer[key] && Math.random() < .5) l = l ? l - 1 : 1;                       // не повторять один сэмпл подряд
      lastLayer[key] = l;
      const s = layers[l], src = ctx.createBufferSource(), g = ctx.createGain();
      src.buffer = buffer; src.playbackRate.value = rate * (1 + (Math.random() - .5) * .014);
      g.gain.value = vel ** 1.5 / s.peak;
      src.connect(g).connect(strips[inst]);
      if (HATS.includes(inst)) { openHat?.gain.setTargetAtTime(0, when, inst === 'H' ? .015 : .05); openHat = inst === 'O' ? g : null; }
      live.add(src); src.onended = () => { live.delete(src); g.disconnect(); };
      src.start(when, s.at + shift, s.len);
    },
    silence() { for (const s of live) { try { s.stop(ctx.currentTime + .03); } catch {} } live.clear(); openHat = null; },
  };
}
