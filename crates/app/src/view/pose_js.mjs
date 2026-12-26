// Позы барабанщика из JS-версии, с ними сверяется pose.rs:
//   node crates/app/src/view/pose_js.mjs > testdata/golden/drummer.csv
import { createDrummer } from '../../../../reference/web/drummer.js';
import { BARS, FORM, compile } from '../../../../reference/web/song.js';

// Вместо страницы: запоминает, что барабанщик ей записал
const page = new Map();
const element = key => page.get(key) ?? page.set(key, { style: {}, setAttribute(name, value) { this[name] = value; } }).get(key);
globalThis.matchMedia = () => ({ matches: false });
const pose = createDrummer({ set innerHTML(_) {}, querySelector: element });

const cycles = compile(FORM, BARS), numbers = text => text.match(/-?[\d.]+/g).map(Number);
console.log('круг,доля,плечо R x,y,локоть x,y,запястье x,y,кончик x,y,то же для L (8),тело,голова y,поворот,вспышки M T F S,бочка,пластик,наклон D R C,хэт y,наклон');
for (const c of [0, 3, 5, 9, 14, 18, 24]) {
  const events = [-1, 0, 1].flatMap(d => (cycles[c + d]?.events ?? []).map(e => ({ ...e, beat: e.beat + d * 16 })));
  for (let i = 0; i < 52; i++) {
    const beat = i * .31; pose(c, events, beat, 83);
    const arms = ['R', 'L'].flatMap(h => {
      const [sx, sy, ex, ey] = numbers(element('#up' + h).d), [, , wx, wy] = numbers(element('#fo' + h).d), [, , tx, ty] = numbers(element('#st' + h).d);
      return [sx, sy, ex, ey, wx, wy, tx, ty];
    });
    const [, body] = numbers(element('#body').transform), [, head, turn] = numbers(element('#head').transform), [, lift, tilt] = numbers(element('#hat').transform);
    console.log([c, beat.toFixed(2), ...arms, body, head, turn, ...[...'MTFS'].map(d => element(`#d-${d} .fl`).style.opacity), element('#kf').style.opacity, element('#d-K').r,
      ...[...'DRC'].map(d => numbers(element('#d-' + d).transform)[0]), lift, tilt].join());
  }
}
