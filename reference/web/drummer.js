// Барабанщик на экране. Поза целиком вычисляется из партии и текущей доли, своего состояния у него нет.
// Он сидит лицом к нам, поэтому его правая рука слева.
const T = {                                        // куда приходит кончик палочки
  S: [446, 262], H: [540, 214], O: [540, 214], C: [500, 112], D: [146, 104], R: [104, 178], T: [368, 196], M: [262, 196], F: [166, 260],
};
const REST = { R: [262, 194], L: [446, 260] }, SHOULDER = { R: [276, 138], L: [364, 138] };
const DRUMS = 'STMF';

// Кто какой рукой бьёт: тарелки ведёт правая, малый — левая, дробь и шестнадцатые — по очереди
export function hands(events) {
  const out = { R: [], L: [], K: [] }; let last = null, lastBeat = -9;
  for (let i = 0; i < events.length;) {
    const b = events[i].beat, now = []; while (i < events.length && events[i].beat - b < .02) now.push(events[i++]);
    for (const e of now) if (e.inst === 'K') out.K.push(e);
    const drum = now.find(e => DRUMS.includes(e.inst)), metal = now.find(e => !DRUMS.includes(e.inst) && e.inst !== 'K');
    if (drum && metal) { out.L.push(drum); out.R.push(metal); last = 'R'; }
    else if (drum || metal) { const h = b - lastBeat < .3 && last ? (last === 'R' ? 'L' : 'R') : drum?.inst === 'S' ? 'L' : 'R'; out[h].push(drum ?? metal); last = h; }
    if (drum || metal) lastBeat = b;
  }
  return out;
}

const ease = u => u * u * (3 - 2 * u);
function tip(list, beat, rest) {                   // путь палочки: перелёт, замах, удар ровно в долю
  let n = 0; while (n < list.length && list[n].beat <= beat) n++;
  const p = list[n - 1], q = list[n]; if (!p && !q) return { x: rest[0], y: rest[1], lift: 0 };
  const A = p ? T[p.inst] : rest, B = q ? T[q.inst] : rest;
  const gap = q ? Math.min(q.beat - (p?.beat ?? -9), 1.5) : 1.2, end = q ? q.beat : p.beat + gap;
  const k = Math.min(1, Math.max(0, (beat - end + gap) / gap)), m = ease(Math.min(1, k * 1.15));
  const lift = Math.sin(Math.PI * k ** 1.5) * Math.min(1, gap / .8) * 62 * (.6 + .5 * (q?.vel ?? .2));
  return { x: A[0] + (B[0] - A[0]) * m, y: A[1] + (B[1] - A[1]) * m, lift };
}
function arm(side, { x, y, lift }, bob) {          // вид спереди: рука и палочка укорачиваются перспективой, поэтому длины не фиксированы
  const out = side === 'R' ? -1 : 1, s = [SHOULDER[side][0], SHOULDER[side][1] + bob], far = Math.max(-84, Math.min(84, (s[0] - x) * .62));
  const w = [x + (Math.abs(far) < 20 ? -out * 20 : far), y - 30 - lift * .5], dx = w[0] - s[0], dy = w[1] - s[1];
  return { s, w, t: [x, y - lift], e: [s[0] + out * 17 + dx * .5, s[1] + 58 + Math.min(0, dy) * .45] };
}
const since = (events, insts, beat) => { let r = 99, v = 0; for (const e of events) { if (e.beat > beat) break; if (insts.includes(e.inst)) { r = beat - e.beat; v = e.vel; } } return [r, v]; };

const cym = (id, x, y, rx, tilt, base) => `<path d="M${x} ${y}L${base} 372" class="rod"/><g id="d-${id}" transform="rotate(${tilt} ${x} ${y})"><ellipse cx="${x}" cy="${y + 3}" rx="${rx}" ry="${rx * .15}" class="cy2"/><ellipse cx="${x}" cy="${y}" rx="${rx}" ry="${rx * .15}" class="cy"/><ellipse cx="${x}" cy="${y - 3}" rx="${rx * .2}" ry="${rx * .07}" class="cy2"/></g>`;
const drum = (id, x, y, rx, h) => { const ry = rx * .24; return `<g id="d-${id}"><path d="M${x - rx} ${y}V${y + h}A${rx} ${ry} 0 0 0 ${x + rx} ${y + h}V${y}Z" class="sh"/><path d="M${x + rx * .3} ${y + ry * .9}V${y + h + ry * .95}A${rx} ${ry} 0 0 0 ${x + rx} ${y + h}V${y}Z" class="shd"/><path d="M${x - rx} ${y + h}A${rx} ${ry} 0 0 0 ${x + rx} ${y + h}" class="hoop"/><ellipse cx="${x}" cy="${y}" rx="${rx}" ry="${ry}" class="hd"/><ellipse cx="${x}" cy="${y}" rx="${rx}" ry="${ry}" class="fl"/><ellipse cx="${x}" cy="${y}" rx="${rx}" ry="${ry}" class="hoop"/></g>`; };

export const SCENE = `<svg viewBox="28 14 584 366" role="img" aria-label="Барабанщик за установкой, играет вместе с тобой"><style>
.rod{fill:none;stroke:var(--rod);stroke-width:4;stroke-linecap:round}.cy{fill:#f3c552}.cy2{fill:#c88f22}.sh{fill:#fff}.shd{fill:#e3cdd0}.hd{fill:#fff7ee}.hoop{fill:none;stroke:#1b0f11;stroke-width:5}.fl{fill:#ffb020;opacity:0}
.sk{fill:#e6a882}.skl{stroke:#e6a882;stroke-width:17;stroke-linecap:round;fill:none}.sl{stroke:#1b0f11;stroke-width:27;stroke-linecap:round;fill:none}.st{stroke:#ffe0a6;stroke-width:5.5;stroke-linecap:round}.ha{fill:#2a1512}.tee{fill:#1b0f11}</style>
<ellipse cx="320" cy="372" rx="286" ry="9" fill="var(--floor)"/>
${cym('D', 146, 104, 74, 12, 120)}${cym('R', 104, 178, 62, 8, 84)}${cym('C', 500, 112, 70, -12, 548)}
<g id="body"><path d="M276 126Q320 106 364 126Q384 134 380 160L370 300H270L260 160Q256 134 276 126Z" class="tee"/><path d="M306 96H334V122Q320 134 306 122Z" class="sk"/><path d="M322 116V122Q320 134 334 122V104Z" fill="#c98a66"/>
<g id="head"><path d="M288 60Q284 22 321 22Q358 22 353 62Q358 88 350 104L342 74H298L291 104Q284 86 288 60Z" class="ha"/><path d="M296 58Q296 40 320 40Q344 40 344 58V76Q342 100 320 104Q298 100 296 76Z" class="sk"/><path d="M294 62Q300 40 326 46Q340 48 347 64Q352 34 320 30Q288 32 294 62Z" class="ha"/><circle cx="310" cy="70" r="3.2" class="ha"/><circle cx="331" cy="70" r="3.2" class="ha"/><path d="M304 61H315M326 61H337" stroke="#2a1512" stroke-width="3" stroke-linecap="round"/><path id="mouth" d="M312 88Q320 93 328 88" stroke="#8d4a35" stroke-width="3" fill="none" stroke-linecap="round"/></g></g>
${['L', 'R'].map(h => `<path id="up${h}" class="sl"/><path id="fo${h}" class="skl"/>`).join('')}
<g id="kick"><circle cx="315" cy="298" r="76" class="sh"/><circle id="d-K" cx="315" cy="298" r="64" fill="#fff7ee"/><path d="M315 234A64 64 0 0 1 315 362A84 84 0 0 0 315 234Z" fill="#ecd9d5"/><circle id="kf" cx="315" cy="298" r="64" fill="#ffb020" opacity="0"/><circle cx="315" cy="298" r="76" class="hoop"/><circle cx="315" cy="298" r="64" class="hoop" style="stroke-width:3"/><path d="M252 346L238 372M378 346L392 372" class="rod"/></g>
<path d="M262 222V240M368 222V240" class="rod"/>${drum('M', 262, 196, 50, 40)}${drum('T', 368, 196, 45, 34)}
<path d="M118 330V372M214 330V372" class="rod"/>${drum('F', 166, 260, 56, 84)}
<path d="M446 290V340L420 372M446 340L472 372" class="rod"/>${drum('S', 446, 262, 47, 24)}
<path d="M540 214V372" class="rod"/><g id="d-H"><ellipse cx="540" cy="224" rx="46" ry="7" class="cy2"/><g id="hat"><ellipse cx="540" cy="217" rx="46" ry="7" class="cy2"/><ellipse cx="540" cy="214" rx="46" ry="7" class="cy"/><ellipse cx="540" cy="211" rx="9" ry="3.4" class="cy2"/></g></g>
${['L', 'R'].map(h => `<path id="st${h}" class="st"/><circle id="ha${h}" r="11.5" class="sk"/>`).join('')}</svg>`;

export function createDrummer(root) {
  root.innerHTML = SCENE; const $ = id => root.querySelector('#' + id), still = matchMedia('(prefers-reduced-motion:reduce)');
  const flash = Object.fromEntries('STMF'.split('').map(k => [k, root.querySelector(`#d-${k} .fl`)]));
  let key = null, plan = null;
  const f = n => n.toFixed(1);
  // events — удары предыдущего, текущего и следующего кругов в долях текущего; id меняется вместе с ними
  return function pose(id, events, beat, bpm) {
    if (id !== key) { key = id; plan = events && hands(events); }
    const on = plan && beat !== null && !still.matches, spb = 60 / (bpm || 82);
    const nod = on && events.some(e => Math.abs(e.beat - beat) < 1.5) ? Math.exp(-(beat % 1) * 4) * 5 : 0;
    for (const h of ['R', 'L']) {
      const a = arm(h, on ? tip(plan[h], beat, REST[h]) : { x: REST[h][0], y: REST[h][1], lift: 0 }, nod * .4);
      $('up' + h).setAttribute('d', `M${f(a.s[0])} ${f(a.s[1])}L${f(a.e[0])} ${f(a.e[1])}`);
      $('fo' + h).setAttribute('d', `M${f(a.e[0])} ${f(a.e[1])}L${f(a.w[0])} ${f(a.w[1])}`);
      const k = 1.12; $('st' + h).setAttribute('d', `M${f(a.t[0] + (a.w[0] - a.t[0]) * k)} ${f(a.t[1] + (a.w[1] - a.t[1]) * k)}L${f(a.t[0])} ${f(a.t[1])}`);
      $('ha' + h).setAttribute('cx', f(a.w[0])); $('ha' + h).setAttribute('cy', f(a.w[1]));
    }
    $('body').setAttribute('transform', `translate(0 ${f(nod * .4)})`);
    $('head').setAttribute('transform', `translate(0 ${f(nod)}) rotate(${f(on ? Math.sin(beat * Math.PI / 2) * 3 : 0)} 320 104)`);
    const age = i => { const [r, v] = on ? since(events, i, beat) : [99, 0]; return [r * spb, v]; };
    for (const d of 'STMF') { const [t, v] = age(d); flash[d].style.opacity = f(v * Math.exp(-t * 9)); }
    const [kt, kv] = age('K'); $('kf').style.opacity = f(kv * .8 * Math.exp(-kt * 9)); $('d-K').setAttribute('r', f(64 - 3 * kv * Math.exp(-kt * 14)));
    for (const [d, x, y, tilt, i] of [['C', 500, 112, -12, 'C'], ['D', 146, 104, 12, 'D'], ['R', 104, 178, 8, 'R']]) { const [t, v] = age(i); $('d-' + d).setAttribute('transform', `rotate(${f(tilt + v * 15 * Math.exp(-t * 2) * Math.sin(t * 13 + 1) * Math.sign(-tilt))} ${x} ${y})`); }
    const [ht, hv] = age('HO'), open = on && since(events, 'O', beat)[0] <= since(events, 'H', beat)[0] && ht < 1;
    $('hat').setAttribute('transform', `translate(0 ${open ? -5 : 0}) rotate(${f(open ? hv * 7 * Math.exp(-ht * 6) * Math.sin(ht * 26) : 0)} 540 214)`);
  };
}
