// Одно исполнение: слышит кадры анализатора, ведёт часы и форму песни, выдаёт удары заранее.
// Время везде — «время микрофона». Гитарная доля приходит с задержкой записи, барабан звучит с задержкой
// вывода, поэтому удар назначается на rtl (полный круг) раньше: нужна только их сумма.
import { CHORDS, createGate, createTracker, followClock, beatAt, timeOf, wrapBeats } from './tracker.js';

const NAMES = Object.keys(CHORDS);
const SILENCE_BEATS = 5;
const OWN = .6;                               // насколько верить атаке, совпавшей с нашим же ударом из колонок

export function createSession({ fps, cycles, start = 0, bpm = 82, follow = true, bleed = false, rtl = .04, loop = false }) {
  const opts = { cycles, bleed, rtl, loop };
  const tracker = follow ? createTracker(fps) : null, gate = createGate();
  let phase = 'waiting', clock = null, plan = [], queued = null, cursor = null, enterBeat = Infinity;
  let k = 0, settled = 0, quiet = 0, confidence = 0, heard = null, clarity = .7, mine = [];

  const chordsOf = cycle => opts.cycles[cycle].chords.map(c => NAMES.indexOf(c));
  const nextCycle = c => {
    if (queued !== null) { const q = queued; queued = null; return q; }
    if (opts.loop && opts.cycles[c].last) return c - opts.cycles[c].index;
    return c + 1 < opts.cycles.length ? c + 1 : null;
  };
  // Какой цикл песни звучит в n-м цикле часов; решение принимается в момент входа
  const songCycle = n => { while (plan.length <= n && plan.at(-1) !== null) plan.push(nextCycle(plan.at(-1))); return plan[n] ?? null; };
  const begin = (t, tempo) => { clock = { beat: 0, time: t, bpm: tempo, off: 0 }; plan = [start]; cursor = null; quiet = 0; settled = 0; };
  const masked = (t, tail) => mine.some(m => t > m - .03 && t < m + tail);   // сейчас звучит наш удар

  return {
    opts,
    startFree(t) { begin(t, bpm); phase = 'playing'; enterBeat = 0; },

    onFrame(f, t) {
      const own = opts.bleed && masked(t, .05), g = gate(f), best = Math.max(...f.scores);
      clarity += (best - clarity) * .012;
      if (phase === 'waiting') {
        if (g.start && !(opts.bleed && masked(t, 1.4))) {   // не принять хвост своей тарелки за гитару
          clarity = .7;
          begin(t, bpm); tracker.reset(0, bpm); phase = 'locking'; enterBeat = Infinity;
        }
        return;
      }
      if (phase === 'done') return;
      const n = Math.max(0, Math.floor(beatAt(clock, t) / 16)), cyc = songCycle(n);
      // Из колонок барабаны слышны всегда, поэтому там тишину определяем по отсутствию аккордов, а не по громкости
      const sounding = opts.bleed ? clarity > .38 : g.sounding;
      quiet = sounding ? 0 : quiet + 1 / fps;
      tracker.step(own ? { ...f, onset: f.onset * OWN } : f, chordsOf(cyc ?? opts.cycles.length - 1), quiet === 0);
      heard = quiet > 0 ? null : NAMES[f.scores.indexOf(best)];
      if (++k % 4) return;
      const est = tracker.estimate(); confidence = est.confidence;
      clock = followClock(clock, est, t);
      if (clock.jumped) { cursor = null; clock.jumped = false; }
      const b = beatAt(clock, t);
      // вступаем, когда темп устоялся, а не просто угадан
      settled = confidence > .6 && Math.abs(est.bpm / clock.bpm - 1) < .02 && Math.abs(wrapBeats(est.beat - b)) < .07 ? settled + 1 : 0;
      if (phase === 'locking' && b > 3 && settled > 12) { phase = 'playing'; enterBeat = Math.ceil((b + opts.rtl * clock.bpm / 60) / 4 - .05) * 4; }
      if (quiet * clock.bpm / 60 > (phase === 'locking' ? 1 : SILENCE_BEATS)) { phase = 'waiting'; clock = null; plan = []; queued = null; }
    },

    // Удары, которые пора отдать звуковой карте: от прошлого вызова до now + look
    pull(now, look) {
      if (!clock || phase === 'waiting' || phase === 'done') return [];
      const at = now + opts.rtl, from = cursor ?? beatAt(clock, at), to = beatAt(clock, at + look), out = [];
      if (to <= from) return out;
      for (let n = Math.max(0, Math.floor(from / 16)); n <= Math.floor(to / 16); n++) {
        const c = songCycle(n);
        if (c === null) { if (beatAt(clock, now) > n * 16) phase = 'done'; break; }
        for (const e of opts.cycles[c].events) {
          const b = n * 16 + e.beat;
          if (b >= from && b < to && b >= enterBeat - .01) out.push({ inst: e.inst, vel: e.vel, when: timeOf(clock, b) - opts.rtl, beat: b });
        }
      }
      cursor = to;
      if (opts.bleed) mine = mine.filter(m => m > now - 1.6).concat(out.map(h => h.when + opts.rtl));
      return out;
    },

    // Задержка уточнилась на ходу: большой скачок — пропускаем опоздавшее, а не играем пачкой
    setDelay(rtl) { if (Math.abs(rtl - opts.rtl) > .015) cursor = null; opts.rtl = rtl; },
    queue(cycle) { queued = cycle; },
    // Игрок сказал: «вот сейчас первая доля Em»
    downbeat(t) {
      if (!clock) return;
      const b = beatAt(clock, t); clock = { ...clock, beat: Math.max(0, Math.round(b / 16) * 16), time: t, off: 0 };
      tracker?.reset(0, clock.bpm, .05); cursor = null;
    },

    view(t) {
      if (!clock) return { phase, cycle: start, beat: null, bpm: null, confidence: 0, heard: null, queued };
      const b = Math.max(0, beatAt(clock, t)), n = Math.floor(b / 16);
      return { phase, cycle: plan[n] ?? plan.findLast(c => c !== null) ?? start, beat: b % 16, bpm: clock.bpm, confidence, heard, queued };
    },
  };
}
