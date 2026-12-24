// Партия как данные: такты -> циклы -> форма песни. Всё сводится к одному типу события:
// { beat: 0..16 внутри цикла, inst, vel }. Встроенная партия и MIDI дают одинаковый результат.

export const STEPS = 16;
export const LANES = [
  { id: 'C', name: 'Крэш', insts: ['C', 'D'] },
  { id: 'H', name: 'Хэт', insts: ['H', 'O', 'R'] },
  { id: 'T', name: 'Том 1', insts: ['T'] },
  { id: 'M', name: 'Том 2', insts: ['M', 'F'] },
  { id: 'S', name: 'Малый', insts: ['S'] },
  { id: 'K', name: 'Бочка', insts: ['K'] },
];
// . пусто, g тихо, x обычный, X акцент; у хэта o/O — открытый
const VEL = { g: .36, x: .7, X: .95, o: .68, O: .92 };

// Рисунок сведён из любительских расшифровок (Cifra Club, Guitaretab) и описания урока Melodics.
// Главное, в чём обе подробные расшифровки сходятся, — двухтактовая фигура бочки под большей частью песни:
// 1, 1и, 2и, 3, 3и, 4и | 1, 2и, 3, 3и.
export const BARS = {
  rest:   {},
  pickup: { C: '........X.......', S: '..........x.xxXX', K: '........X.......' },
  g1:     { C: 'X...............', H: '..o.O.o.O.o.O.o.', S: '....X.......X...', K: 'X.x...x.X.x...x.' },
  g2:     { C: '..............X.', H: 'O.o.O.o.O.o.O...', S: '....X.......X.x.', K: 'X.....x.X.x.....' },
  g3:     { H: 'O.o.O.o.O.o.O.o.', S: '....X.......X...', K: 'X.x...x.X.x...x.' },
  g4:     { H: 'O.o.O.o.O.......', S: '....X.....x.XXXX', K: 'X.....x.X.......' },
  gTom:   { C: '......X.........', H: 'O.o.O...O.......', T: '..............XX', M: '............XX..', S: '....X.x...xx....', K: 'X.x.....X.......' },
  v1:     { H: 'xgxg.gxgxgxg.gxg', M: '....X.......X...', K: 'X.x...x.X.x...x.' },
  v2:     { H: 'xgxg.gxgxgxg.Xxo', M: '....X.......X...', K: 'X.....x.X.x.....' },
  v4:     { H: 'xgxg.gxgxgxg.o.g', M: '....X.......X.X.', K: 'X.....x.X.x.....' },
  vOut:   { H: 'xgxg..O.O.......', M: '....X...........', S: '..........x.XXXX', K: 'X.....x.X.......' },
  c1:     { C: 'X...........X...', H: '..o.O.o.O.o...o.', S: '....X.......X...', K: 'X.x...x.X.x...x.' },
  c3:     { C: '............X...', H: 'O.o.O.o.O.o...o.', S: '....X.......X...', K: 'X.x...x.X.x...x.' },
  c4:     { H: 'O.o.O.o.O.......', S: '....X.....xx.XXX', K: 'X.....x.X.......' },
  c5:     { C: '......X.......X.', H: 'O.o.O...O.o.O...', S: '....X.x.....X.x.', K: 'X.x.....X.x.....' },
  c6:     { C: '......X.........', H: 'O.o.O...O.......', S: '....X.x...x.XXXX', K: 'X.x.....X.......' },
  c7:     { C: '..............X.', H: 'O.o.O.o.O.o.O...', S: '....X.......X.x.', K: 'X.x...x.X.x.....' },
  cRoll:  { C: '........X..X....', H: 'O.O.............', S: '....Xxxx.xx.XXXX', K: 'X.x.....X..x....' },
  y1:     { C: 'X...........X...', H: '..o.O.O.O.O...o.', S: '....X..x.x..X...', K: 'X.x.....X.x...x.' },
  y2:     { C: '............X...', H: 'o.o.O.O.O.O...o.', S: '....X..x.x..X...', K: 'X.x.....X.x...x.' },
  y3:     { C: '............X...', H: 'o.o.O.O.O.O...o.', S: '....X..x.x..X..x', K: 'X.x.....X.x.....' },
  yRoll:  { H: 'O.O.O...........', S: '.x..X.xxxxxxXXXX', K: 'X.x.............' },
  yTom:   { H: 'O.O.O...........', T: '..............XX', M: '..........xxXX..', S: '.x..X.xxxx......', K: 'X.x.............' },
  b1:     { H: 'xgxgXgxgxgxgXgxg', K: 'X.x...x.X.x...x.' },
  b2:     { H: 'xgxgXgxgxgxgOOOO', K: 'X.....x.X.x.....' },
  b4:     { C: '........X.......', H: 'O.O.O.O.........', S: '..........xxXXXX', K: 'X.x.x.x.X.......' },
  s2:     { C: '............X.X.', H: 'O.o.O.o.O.o.....', S: '....X.......X.x.', K: 'X.x...x.X.x.....' },
  z1:     { C: 'X...........X...', H: '..o.O.o.O.o...o.', S: '....X..x.x..X...', K: 'X.x.....X.x...x.' },
  z2:     { C: '............X.X.', H: 'O.o.O.o.O.o.....', S: '....X..x.x..X.x.', K: 'X.x.....X.x.....' },
  z3:     { C: '............X...', H: 'O.o.O.o.O.o...o.', S: '....X..x.x..X...', K: 'X.x.....X.x...x.' },
  z4:     { C: '............X...', H: 'O.o.O.o.O.o...o.', S: '....X..x.x..X.xx', K: 'X.x.....X.x.....' },
  q:      { C: 'X...X...X...X...', H: '..o...o...o...o.', S: 'X...X...X...X...', K: 'X.x.X.x.X.x.X.x.' },
  qFill:  { C: '........X.......', T: '..............XX', M: '............XX..', S: 'X.x.X.x...xx....', K: 'X.x.x.x.X.......' },
  oFill:  { H: 'xgxgX.X.X.......', S: '..........x.XXXX', K: 'X...x.x.X.......' },
  end:    { C: 'X...............', K: 'X...............' },
};

const MAIN = ['Em', 'C', 'G', 'D/F#'], TWO = ['Em', 'C', 'Em', 'C'];
const GROOVE = ['g1', 'g2', 'g3', 'g4'], QUIET = ['v1', 'v2', 'v1', 'v4'], CHORUS = ['c1', 'g2', 'c3', 'c4'], BRIDGE = ['b1', 'b2', 'b1', 'b4'];
const VERSE = [QUIET, QUIET, QUIET, ['v1', 'v2', 'v1', 'vOut']];

// 27 кругов по 4 такта: при 83–84 BPM это 5:06, как на записи
export const FORM = [
  { name: 'Вступление', chords: MAIN, cycles: [['rest', 'rest', 'rest', 'pickup'], GROOVE, ['g1', 'g2', 'g2', 'gTom'], QUIET] },
  { name: 'Куплет 1', chords: MAIN, cycles: VERSE },
  { name: 'Припев 1', chords: MAIN, cycles: [CHORUS, ['c1', 'g2', 'c5', 'c6']] },
  { name: 'Проигрыш', chords: MAIN, cycles: [['c1', 'g2', 'c7', 'gTom'], QUIET] },
  { name: 'Куплет 2', chords: MAIN, cycles: VERSE },
  { name: 'Припев 2', chords: MAIN, cycles: [CHORUS, ['c1', 'g2', 'c7', 'cRoll']] },
  { name: 'Проигрыш 2', chords: MAIN, cycles: [['y1', 'y2', 'y3', 'yRoll'], ['y1', 'y2', 'y3', 'yTom']] },
  { name: 'Брейк', chords: TWO, cycles: [BRIDGE, BRIDGE] },
  { name: 'Соло', chords: MAIN, cycles: [['c1', 's2', 'c3', 's2'], ['z1', 'z2', 'z3', 'z4'], ['q', 'q', 'q', 'qFill']] },
  { name: 'Кода', chords: TWO, cycles: [['b1', 'b2', 'b1', 'b2'], ['b1', 'oFill', 'end', 'rest']] },
];

const barEvents = (bar, offset) => Object.entries(bar).flatMap(([lane, s]) => [...s].flatMap((ch, i) =>
  ch === '.' ? [] : [{ beat: offset + i / 4, inst: lane === 'H' && 'oO'.includes(ch) ? 'O' : lane === 'C' && i ? 'D' : lane, vel: VEL[ch] }]));

const byBeat = (a, b) => a.beat - b.beat;

// Форма + рисунки тактов -> плоский список циклов
export const compile = (form, bars) => form.flatMap((sec, section) => sec.cycles.map((names, i) => ({
  section, index: i, last: i === sec.cycles.length - 1, chords: sec.chords, bars: names,
  events: names.flatMap((n, b) => barEvents(bars[n], b * 4)).sort(byBeat),
})));

// Подставляем события из MIDI вместо встроенных, форма и аккорды остаются
export function withMidi(cycles, events, shiftBars = 0) {
  const moved = events.map(e => ({ ...e, beat: e.beat + shiftBars * 4 })).filter(e => e.beat > -.1);
  const n = Math.max(cycles.length, Math.ceil((moved.at(-1)?.beat ?? 0) / 16));
  const tail = cycles.at(-1);
  return Array.from({ length: n }, (_, c) => ({
    ...(cycles[c] ?? { ...tail, index: tail.index + c - cycles.length + 1, chords: MAIN }), bars: null,
    events: moved.filter(e => e.beat >= c * 16 - .1 && e.beat < (c + 1) * 16 - .1).map(e => ({ ...e, beat: Math.max(0, e.beat - c * 16) })),
  })).map((c, i, all) => ({ ...c, last: !all[i + 1] || all[i + 1].section !== c.section }));
}

const NEXT = { H: { '.': 'x', g: 'o', x: 'o', X: 'o', o: '.', O: '.' }, other: { '.': 'x', g: '.', x: 'X', X: '.' } };
export function toggleStep(bars, name, lane, step) {
  const row = bars[name][lane] ?? '.'.repeat(STEPS), ch = (NEXT[lane] ?? NEXT.other)[row[step]];
  return { ...bars, [name]: { ...bars[name], [lane]: row.slice(0, step) + ch + row.slice(step + 1) } };
}

// ---------- MIDI ----------
const GM = { 35: 'K', 36: 'K', 37: 'S', 38: 'S', 39: 'S', 40: 'S', 41: 'F', 43: 'F', 45: 'M', 47: 'M', 48: 'T', 50: 'T', 42: 'H', 44: 'H', 46: 'O', 49: 'C', 52: 'D', 55: 'D', 57: 'D', 51: 'R', 53: 'R', 59: 'R' };

export function parseMidi(buffer) {
  const d = new DataView(buffer); let p = 0;
  const tag = () => { const s = String.fromCharCode(d.getUint8(p), d.getUint8(p + 1), d.getUint8(p + 2), d.getUint8(p + 3)); p += 4; return s; };
  const vlq = () => { let v = 0, b; do { b = d.getUint8(p++); v = v << 7 | b & 127; } while (b & 128); return v; };
  if (buffer.byteLength < 14 || tag() !== 'MThd') return { error: 'Это не MIDI-файл.' };
  const hlen = d.getUint32(p), tracks = d.getUint16(p + 6), div = d.getUint16(p + 8); p += 4 + hlen;
  if (div & 0x8000) return { error: 'Файл размечен в секундах (SMPTE), а не в долях. Такой не подойдёт.' };
  const events = []; let bpm = 120, seenTempo = false;
  for (let t = 0; t < tracks && p + 8 <= buffer.byteLength; t++) {
    const id = tag(), len = d.getUint32(p); p += 4; const end = Math.min(p + len, buffer.byteLength);
    if (id !== 'MTrk') { p = end; continue; }
    let tick = 0, status = 0;
    while (p < end) {
      tick += vlq();
      if (d.getUint8(p) & 128) status = d.getUint8(p++);
      if (status === 0xff) {
        const type = d.getUint8(p++), n = vlq();
        if (type === 0x51 && !seenTempo) { bpm = 6e7 / (d.getUint8(p) << 16 | d.getUint8(p + 1) << 8 | d.getUint8(p + 2)); seenTempo = true; }
        p += n;
      } else if (status === 0xf0 || status === 0xf7) { const n = vlq(); p += n; }
      else {
        const kind = status >> 4, a = d.getUint8(p++), b = kind === 12 || kind === 13 ? 0 : d.getUint8(p++);
        if (kind === 9 && b > 0 && (status & 15) === 9 && GM[a]) events.push({ beat: tick / div, inst: GM[a], vel: a === 37 ? b / 254 : b / 127 });
      }
    }
    p = end;
  }
  if (!events.length) return { error: 'В файле нет ударных на 10-м канале.' };
  const half = bpm > 125;                       // запись в двойном темпе (~167): доли вдвое короче
  return { events: events.map(e => half ? { ...e, beat: e.beat / 2 } : e).sort(byBeat), bpm: half ? bpm / 2 : bpm, half };
}
