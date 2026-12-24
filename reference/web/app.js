// Оболочка: микрофон, звуковая карта, экран. Вся логика игры — в session.js и tracker.js.
import { createAnalyzer, createDecimator } from './tracker.js';
import { createSession } from './session.js';
import { FORM, BARS, LANES, compile, withMidi, parseMidi, toggleStep } from './song.js';
import { createKit } from './drums.js';
import { createDrummer } from './drummer.js';
import { SWEEP, TAIL, sweepBuffer, measurePath } from './echo.js';
import { createRecorder } from './recorder.js';

const $ = id => document.getElementById(id);
const LOOK = .16;                               // на сколько секунд вперёд отдаём удары карте
const KEY = 'zombie-drummer-2', OLD = 'zombie-drummer-1';   // во второй версии партия новая, из старой берём только настройки

// ---------- Состояние ----------
const read = k => { try { return JSON.parse(localStorage.getItem(k)); } catch { return null; } };
const saved = read(KEY) ?? { cfg: read(OLD)?.cfg };
// head — задержка, измеренная в наушниках; nudge — ручной сдвиг барабанов, мс
const cfg = { mic: '', tune: 0, head: null, nudge: 0, vol: 80, tempo: 83, kit: 'zeppelin', loop: false, ...saved.cfg };
cfg.head ??= saved.cfg?.delay ?? null;
let bars = { ...BARS, ...saved.bars }, history = [], midi = null, midiShift = 0;
let cycles = [], cell = 0, session = null, mode = 'idle', busy = false;    // mode: idle | check | listen | demo
let path = null;                                // путь барабанов в микрофон из последнего саундчека, null — не слышно
const save = () => { try { localStorage.setItem(KEY, JSON.stringify({ cfg, bars: edited() ? bars : undefined })); } catch {} };
const edited = () => JSON.stringify(bars) !== JSON.stringify(BARS);

function rebuild() {
  cycles = compile(FORM, bars);
  if (midi) cycles = withMidi(cycles, midi.events, midiShift);
  cell = Math.min(cell, cycles.length - 1);
  if (session) session.opts.cycles = cycles;
  $('undo').disabled = !history.length; $('reset').disabled = !edited() || !!midi;
}

// ---------- Звук ----------
let ctx, kit, mic = null, tap = null, demoTimer = 0, lastHeard = null, rms = 0, wake = null;
async function audio() {
  if (!ctx) { ctx = new AudioContext({ latencyHint: 'interactive' }); kit = createKit(ctx); kit.setVolume(volume()); }
  await kit.use(cfg.kit);
  if (ctx.state !== 'running') await ctx.resume();
}
const volume = () => (cfg.vol / 100) ** 1.6 * 1.2;
const autoDelay = () => (ctx?.outputLatency || ctx?.baseLatency || .02) + (ctx?.baseLatency || 0) + (mic?.getAudioTracks()[0].getSettings().latency ?? .01);
const delay = () => Math.max(0, (path?.delay ?? cfg.head ?? autoDelay()) - cfg.nudge / 1000);

async function openMic() {
  closeMic();
  const raw = { echoCancellation: false, noiseSuppression: false, autoGainControl: false };
  const ask = extra => navigator.mediaDevices.getUserMedia({ audio: { ...raw, ...extra } });
  mic = cfg.mic ? await ask({ deviceId: { exact: cfg.mic } }).catch(e => e.name === 'NotAllowedError' ? Promise.reject(e) : ask()) : await ask();
  const src = ctx.createMediaStreamSource(mic), mute = ctx.createGain(); mute.gain.value = 0;
  let node;
  try {
    await ctx.audioWorklet.addModule('capture.js');
    node = new AudioWorkletNode(ctx, 'capture', { numberOfInputs: 2 }); node.port.onmessage = e => onBlock(e.data.mic, e.data.ref, e.data.end);
    src.connect(node, 0, 0); kit.output.connect(node, 0, 1);
  } catch {                                     // запасной путь для старых браузеров
    node = ctx.createScriptProcessor(512, 2, 1); const merge = ctx.createChannelMerger(2);
    node.onaudioprocess = e => onBlock(e.inputBuffer.getChannelData(0).slice(), e.inputBuffer.getChannelData(1).slice(), e.playbackTime);
    src.connect(merge, 0, 0); kit.output.connect(merge, 0, 1); merge.connect(node);
  }
  node.connect(mute).connect(ctx.destination);
  tap = { src, node, mute, close: () => { if (node.port) { node.port.onmessage = null; node.port.postMessage('stop'); } else node.onaudioprocess = null; } };
  mic.getAudioTracks()[0].onended = () => { stop(); say('Вход отключился. Проверь кабель или выбери другой вход.'); };
  const inputs = (await navigator.mediaDevices.enumerateDevices()).filter(d => d.kind === 'audioinput' && d.deviceId);
  $('mic').replaceChildren(new Option('По умолчанию', ''), ...inputs.filter(d => d.deviceId !== 'default').map(d => new Option(d.label || 'Вход', d.deviceId)));
  $('mic').value = inputs.some(d => d.deviceId === cfg.mic) ? cfg.mic : '';
}
function closeMic() {
  mic?.getTracks().forEach(t => { t.onended = null; t.stop(); });
  if (tap) { tap.close(); tap.src.disconnect(); tap.node.disconnect(); tap.mute.disconnect(); kit.output.disconnect(); kit.output.connect(ctx.destination); }
  mic = tap = null; rms = 0;
}

let analyzer = null, tape = null, onBlock = () => {};
const strike = hits => { for (const h of hits) kit.hit(h.inst, h.vel * (.95 + Math.random() * .1), Math.max(ctx.currentTime, h.when)); };

function newSession(follow) {
  session = createSession({ fps: analyzer ? ctx.sampleRate / analyzer.hop : 100, cycles, start: cell, bpm: cfg.tempo, follow, bleed: follow && !!path, rtl: follow ? delay() : 0, loop: cfg.loop });
}
const WHY = {
  NotAllowedError: 'Браузер не дал доступ к микрофону. Если ты только что его разрешил, нажми «Слушать гитару» ещё раз. Если нет, включи микрофон для claude.ai в настройках сайта.',
  NotFoundError: 'Не нашёл ни одного микрофона или аудиоинтерфейса.',
  NotReadableError: 'Вход занят другой программой. Закрой её и попробуй снова.',
};
async function guarded(run) {                   // одно действие со звуком за раз, понятная ошибка
  if (busy) return; busy = true;
  try { await run(); } catch (e) { stop(); say(WHY[e.name] ?? `Не получилось включить звук: ${e.message}`); }
  busy = false;
}
// Короткий свист: слышен ли он в микрофоне, с какой задержкой и как его меняет комната
async function soundcheck() {
  const m = createDecimator(ctx.sampleRate), r = createDecimator(ctx.sampleRate), xs = [], rs = [];
  mode = 'check'; kit.setMono(true);
  onBlock = (mb, rb) => { for (let i = 0; i < mb.length; i++) { const a = m.push(mb[i]), b = r.push(rb[i]); if (a !== null) { xs.push(a); rs.push(b); } } };
  const s = ctx.createBufferSource(); s.buffer = sweepBuffer(ctx); s.connect(kit.output); s.start(ctx.currentTime + .15);
  await new Promise(done => setTimeout(done, (SWEEP + TAIL + .25) * 1000));
  onBlock = () => {};
  return measurePath(Float32Array.from(xs), Float32Array.from(rs), m.rate);
}
const listen = () => guarded(async () => {
  stop(); say('Готовлю барабаны и микрофон.'); await audio(); await openMic();
  say('Саундчек: две секунды не играй, проверяю, слышны ли барабаны в микрофоне.');
  path = await soundcheck(); kit.setMono(!!path); if (!mic) return;
  analyzer = createAnalyzer(ctx.sampleRate, { shift: cfg.tune, path }); newSession(true); mode = 'listen';
  tape = createRecorder(ctx.sampleRate); let pushed = 0, check = ctx.currentTime + 6, guess = null; fields();
  // Bluetooth часто глотает первый звук, и саундчек его не слышит. Поэтому ищем барабаны в микрофоне и во время игры.
  const listenForLeak = () => {
    const q = analyzer.recent(), p = q && measurePath(q.mic, q.ref, q.rate, 7.5); if (!p) return;
    const off = path ? p.delay - path.delay : Infinity;
    if (Math.abs(off) < .012) { path.delay += off * .5; session.setDelay(delay()); return; }
    if (guess === null || Math.abs(guess - p.delay) > .008) { guess = p.delay; return; }      // нужно два одинаковых замера подряд
    guess = null; path = p; analyzer.setPath(p); kit.setMono(true); session.opts.bleed = true; session.setDelay(delay()); cfg.head = p.delay; save(); fields(); drawn = '';
  };
  onBlock = (mb, rb, end) => {
    pushed += mb.length; tape.push(mb, rb);
    analyzer.push(mb, rb, f => { rms = f.rms; session.onFrame(f, end - (pushed - f.end) / ctx.sampleRate - f.lag); });
    strike(session.pull(ctx.currentTime, LOOK));
    if (ctx.currentTime > check) { check = ctx.currentTime + 4; if (session.view(ctx.currentTime).phase === 'playing') listenForLeak(); }
  };
  navigator.wakeLock?.request('screen').then(w => wake = w, () => {});
});
const demo = () => guarded(async () => {
  stop(); say('Готовлю барабаны.'); await audio(); kit.setMono(false); analyzer = null; newSession(false); mode = 'demo';
  session.startFree(ctx.currentTime + .15);
  demoTimer = setInterval(() => strike(session.pull(ctx.currentTime, .25)), 40);
});
function stop() {
  if (session) cell = session.view(ctx.currentTime).cycle;
  clearInterval(demoTimer); onBlock = () => {}; closeMic(); kit?.silence(); wake?.release(); wake = null;
  session = null; mode = 'idle'; lastHeard = null;
}

const measure = () => guarded(async () => {
  stop(); await audio(); await openMic(); $('delay-note').textContent = 'Слушаю свист, две секунды.';
  const p = await soundcheck(); stop();
  if (!p) { $('delay-note').textContent = 'Свист не расслышал. Прижми наушник к микрофону, сделай громче и повтори.'; return; }
  cfg.head = p.delay; path = null; save(); fields();
  $('delay-note').textContent = `Готово: ${Math.round(p.delay * 1000)} мс. Измерь заново, если сменишь наушники или вход.`;
});

// Запись для разбора: в claude.ai файл отдаёт сама площадка, с диска — обычная ссылка
async function saveTape() {
  if (!tape || tape.seconds < 3) { $('tape-note').textContent = 'Сначала поиграй с программой, хотя бы полминуты.'; return; }
  const name = `zombie-${Math.round(delay() * 1000)}ms-${path ? 'speakers' : 'headphones'}.wav`, data = tape.wav();
  try {
    const store = window.claude?.use ? await window.claude.use('downloads') : null;
    if (store) await store.save({ filename: name, data });
    else { const a = document.createElement('a'); a.href = URL.createObjectURL(data); a.download = name; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 9000); }
    $('tape-note').textContent = `Файл ${name}: последние ${Math.round(tape.seconds)} с. Прикрепи его в чат с Claude.`;
  } catch { $('tape-note').textContent = 'Сохранить не получилось. Попробуй ещё раз или открой скачанную версию программы.'; }
}

// ---------- Экран ----------
const esc = s => String(s).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
const say = t => { if ($('status').textContent !== t) $('status').textContent = t; };
const text = (id, t) => { const e = $(id); if (e.textContent !== t) e.textContent = t; };
const W = 192, H = 114, CW = W / 16, RH = H / 6;
const mark = e => {
  const lane = LANES.findIndex(l => l.insts.includes(e.inst)), x = (Math.min(3.99, e.beat % 4) * 4 + .5) * CW, y = (lane + .5) * RH, r = 2.3 + 3.2 * e.vel;
  if (e.inst === 'O') return `<circle cx="${x}" cy="${y}" r="${r}" fill="none" stroke="var(--ink)" stroke-width="1.8"/>`;
  if ('HCDR'.includes(e.inst)) return `<path d="M${x - r} ${y - r}L${x + r} ${y + r}M${x + r} ${y - r}L${x - r} ${y + r}${lane ? '' : `M${x} ${y - r * 1.4}V${y + r * 1.4}`}" stroke="var(--${lane ? 'ink' : 'hit'})" stroke-width="1.8" fill="none"/>`;
  return `<circle cx="${x}" cy="${y}" r="${r + .5}" fill="var(--hit)"/>`;
};
const board = [0, 1, 2, 3, 4, 5].map(l => `<rect y="${l * RH}" width="${W}" height="${RH}" fill="var(--${l % 2 ? 'bg' : 'soft'})"/>`).join('')
  + Array.from({ length: 17 }, (_, i) => `<path d="M${i * CW} 0V${H}" stroke="var(--line)" stroke-width="${i % 4 ? .35 : 1.3}"/>`).join('');

let drawn = '', cur = null;                     // cur — клетка под клавиатурным курсором
function drawScore(c) {
  const cyc = cycles[c];
  $('score').innerHTML = cyc.chords.map((ch, b) => `<div class="bar" data-b="${b}"><h3>${esc(ch)}</h3><div class="staff"><div class="names">${LANES.map(l => `<span>${l.name}</span>`).join('')}</div>
    <div class="grid"><svg viewBox="0 0 ${W} ${H}" tabindex="0" role="application" aria-label="Такт ${b + 1}, ${esc(ch)}: стрелки двигают курсор, Enter меняет удар">${board}${cyc.events.filter(e => e.beat >= b * 4 && e.beat < b * 4 + 4).map(mark).join('')}${cur?.b === b ? `<rect x="${cur.s * CW}" y="${cur.l * RH}" width="${CW}" height="${RH}" fill="none" stroke="var(--ink)" stroke-width="2"/>` : ''}</svg><div class="head" hidden></div></div></div></div>`).join('');
  $('where').textContent = `${FORM[cyc.section].name}, круг ${cyc.index + 1} из ${cycles.filter(x => x.section === cyc.section).length}`;
}
function drawForm() {
  $('parts').innerHTML = FORM.map((s, i) => { const own = cycles.map((c, k) => [c, k]).filter(([c]) => c.section === i);
    return `<div class="part" style="--n:${own.length}"><span>${esc(s.name)}</span><div>${own.map(([c, k]) => `<button data-c="${k}" aria-label="${esc(s.name)}, круг ${c.index + 1}">${c.index + 1}</button>`).join('')}</div></div>`; }).join('');
}
function fields() {
  $('kit-' + cfg.kit).checked = true; $('tune').value = cfg.tune; $('loop').checked = cfg.loop;
  $('nudge').value = cfg.nudge; $('nudge-v').textContent = cfg.nudge ? `${Math.abs(cfg.nudge)} мс ${cfg.nudge < 0 ? 'раньше' : 'позже'}` : 'без сдвига';
  $('delay-v').textContent = path ? `${Math.round(path.delay * 1000)} мс, измерена саундчеком` : cfg.head !== null ? `${Math.round(cfg.head * 1000)} мс, измерена в наушниках` : 'не измерена';
  $('vol').value = cfg.vol; $('vol-v').textContent = `${cfg.vol}%`; $('tempo').value = cfg.tempo; $('tempo-v').textContent = cfg.tempo;
  $('unmidi').hidden = $('shiftrow').hidden = !midi; $('shift').textContent = `сдвиг ${midiShift > 0 ? '+' : ''}${midiShift}`;
}

function status(v) {
  if (mode === 'demo') return 'Играет партия без гитары. Сравни с записью и поправь удары в сетке.';
  if (v.phase === 'waiting') return 'Готов. Начинай с Em на первую долю.';
  if (v.phase === 'locking') return 'Слышу тебя, ловлю темп.';
  if (v.confidence < .5) return 'Теряю место. Сыграй Em и на первую долю нажми «Сейчас раз» или Enter.';
  if (v.cycle === 0 && v.beat < 12 && !midi) return 'Темп поймал. Первые три такта гитара одна, барабаны войдут в четвёртом.';
  return 'Держу твой темп.';
}
// Удары соседних кругов нужны, чтобы рука успела замахнуться через границу такта
let around = null, aroundOf = null;
const timeline = c => {
  if (aroundOf !== cycles[c]) { aroundOf = cycles[c]; around = [-1, 0, 1].flatMap(d => (cycles[c + d]?.events ?? []).map(e => ({ ...e, beat: e.beat + d * 16 }))); }
  return around;
};
const pose = createDrummer($('stage'));
let doneAt = 0;
function frame() {
  requestAnimationFrame(frame);
  const live = session && mode !== 'check', v = live ? session.view(ctx.currentTime) : { cycle: cell, beat: null, queued: null };
  if (live && v.phase === 'done') { if (!doneAt) doneAt = ctx.currentTime; if (ctx.currentTime - doneAt > 1.5) { doneAt = 0; if (mode === 'demo') { stop(); cell = 0; } else { cell = 0; newSession(true); } } return; }
  doneAt = 0;
  const key = `${v.cycle}|${v.queued}|${mode}`;
  if (key !== drawn || dirty) {
    if (!drawn.startsWith(v.cycle + '|') || dirty) drawScore(v.cycle);
    drawn = key; dirty = false;
    document.querySelectorAll('.part button').forEach(b => { b.classList.toggle('on', +b.dataset.c === v.cycle); b.classList.toggle('next', +b.dataset.c === v.queued); });
    $('listen').disabled = $('demo').disabled = mode === 'check';
    $('listen').textContent = mode === 'listen' ? 'Остановить' : 'Слушать гитару';
    $('demo').textContent = mode === 'demo' ? 'Остановить' : 'Послушать партию без гитары';
    $('one').hidden = mode !== 'listen'; $('demo').hidden = mode === 'listen'; $('measure').disabled = mode === 'check'; $('tip').hidden = !(mode === 'listen' && !path && cfg.head === null);
  }
  const bar = v.beat === null ? -1 : Math.min(3, v.beat / 4 | 0);
  document.querySelectorAll('.bar').forEach((el, i) => { el.classList.toggle('on', i === bar); const h = el.querySelector('.head'); h.hidden = i !== bar; if (i === bar) h.style.left = `${(v.beat % 4) * 25}%`; });
  const plays = live && v.beat !== null && (mode === 'demo' || v.phase === 'playing');
  pose(cycles[v.cycle], timeline(v.cycle), plays ? v.beat : null, v.bpm);
  text('chord', cycles[v.cycle].chords[Math.max(0, bar)]);
  text('bpm', String(Math.round(v.bpm ?? cfg.tempo))); text('beat', v.beat === null ? '1' : String((v.beat % 4 | 0) + 1));
  if (live) { say(status(v)); if (v.heard) lastHeard = v.heard; }
  text('heard', mode === 'listen' ? (v.heard ? `Слышу ${v.heard}` : 'Микрофон включён') : mode === 'check' ? 'Саундчек' : 'Микрофон выключен');
  $('level').style.transform = `scaleX(${rms > 0 ? Math.min(1, Math.max(0, 1 + Math.log10(rms * 2) / 3)).toFixed(3) : 0})`;
}

// ---------- Управление ----------
let dirty = true;
const jump = c => { if (session && mode !== 'check') session.queue(c); else cell = c; };
const part = dir => { const c = session ? session.view(ctx.currentTime).cycle : cell, s = cycles[c].section + dir; const t = cycles.findIndex(x => x.section === Math.min(FORM.length - 1, Math.max(0, s))); jump(t); };
const now = () => session?.downbeat(ctx.currentTime);
const toggle = () => mode === 'idle' ? listen() : stop();
$('listen').onclick = () => mode === 'listen' ? (stop(), say('Остановлено.')) : listen();
$('demo').onclick = () => mode === 'demo' ? (stop(), say('Остановлено. Следующий запуск начнётся с этого круга.')) : demo();
$('one').onpointerdown = now; $('one').onclick = e => { if (e.detail === 0) now(); };
$('prev').onclick = () => part(-1); $('next').onclick = () => part(1);
$('parts').onclick = e => { const b = e.target.closest('button'); if (b) jump(+b.dataset.c); };
$('loop').onchange = e => { cfg.loop = e.target.checked; if (session) session.opts.loop = cfg.loop; save(); };

const shown = () => session && mode !== 'check' ? session.view(ctx.currentTime).cycle : cell;
function edit(b, lane, step) {
  if (midi) { $('hint').textContent = 'Сейчас играет MIDI. Убери его, чтобы править встроенную партию.'; return; }
  history = [...history.slice(-49), bars]; bars = toggleStep(bars, cycles[shown()].bars[b], LANES[lane].id, step); save(); rebuild(); dirty = true;
}
$('score').onclick = e => {
  const svg = e.target.closest('svg'); if (!svg) return; const r = svg.getBoundingClientRect();
  edit(+svg.closest('.bar').dataset.b, Math.min(5, (e.clientY - r.top) / r.height * 6 | 0), Math.min(15, (e.clientX - r.left) / r.width * 16 | 0));
};
$('score').onkeydown = e => {
  const svg = e.target.closest('svg'), d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]; if (!svg || !(d || e.key === 'Enter')) return;
  e.preventDefault(); e.stopPropagation(); const b = +svg.closest('.bar').dataset.b;
  if (cur?.b !== b) cur = { b, s: 0, l: 0 }; else if (d) cur = { b, s: Math.min(15, Math.max(0, cur.s + d[0])), l: Math.min(5, Math.max(0, cur.l + d[1])) }; else edit(b, cur.l, cur.s);
  drawScore(shown()); $('score').querySelectorAll('svg')[b].focus();
};
$('undo').onclick = () => { bars = history.at(-1) ?? bars; history = history.slice(0, -1); save(); rebuild(); dirty = true; };
$('reset').onclick = () => { history = [...history, bars]; bars = BARS; save(); rebuild(); dirty = true; };

document.querySelectorAll('[name=kit]').forEach(r => r.onchange = () => { cfg.kit = r.value; save(); kit?.use(cfg.kit).catch(e => say(e.message)); });
$('mic').onchange = e => { cfg.mic = e.target.value; save(); if (mode === 'listen') listen(); };
$('tune').replaceChildren(...[[-2, 'На тон ниже'], [-1, 'На полтона ниже'], [0, 'Стандартный строй'], [1, 'Капо на 1-м ладу'], [2, 'Капо на 2-м ладу'], [3, 'Капо на 3-м ладу'], [4, 'Капо на 4-м ладу'], [5, 'Капо на 5-м ладу']].map(([v, n]) => new Option(n, v)));
$('tune').onchange = e => { cfg.tune = +e.target.value; save(); if (mode === 'listen') listen(); };
$('nudge').oninput = e => { cfg.nudge = +e.target.value; if (session && mode === 'listen') session.setDelay(delay()); save(); fields(); };
$('tape').onclick = saveTape;
$('vol').oninput = e => { cfg.vol = +e.target.value; kit?.setVolume(volume()); save(); fields(); };
$('tempo').oninput = e => { cfg.tempo = +e.target.value; save(); fields(); };
$('measure').onclick = measure;

const useMidi = (m, shift) => { midi = m; midiShift = shift; rebuild(); drawForm(); fields(); dirty = true; drawn = ''; };
$('midi').onchange = async e => {
  const f = e.target.files[0]; e.target.value = ''; if (!f) return;
  let r; try { r = parseMidi(await f.arrayBuffer()); } catch { r = { error: 'Файл повреждён или обрывается на середине.' }; }
  if (r.error) { $('midi-note').textContent = r.error; return; }
  useMidi(r, 0); $('midi-note').textContent = `${f.name}: ${r.events.length} ударов.${r.half ? ' Файл записан в двойном темпе, пересчитал вдвое.' : ''} Если части не совпали, сдвинь на такт.`;
};
$('unmidi').onclick = () => { useMidi(null, 0); $('midi-note').textContent = ''; };
$('sh-').onclick = () => useMidi(midi, midiShift - 1); $('sh+').onclick = () => useMidi(midi, midiShift + 1);

// После клика мышью снимаем фокус с кнопки: иначе Enter и пробел нажмут её снова вместо своих действий
document.addEventListener('click', e => { if (e.detail) e.target.closest('button')?.blur(); });
document.addEventListener('keydown', e => {
  if (e.repeat || e.ctrlKey || e.metaKey || e.altKey || e.target.closest('input,select,button,a,label')) return;
  if (e.key === ' ') { e.preventDefault(); toggle(); }
  else if (e.key === 'Enter' && mode === 'listen') now();
  else if (e.key === 'ArrowRight') part(1); else if (e.key === 'ArrowLeft') part(-1);
});
addEventListener('pagehide', stop);

rebuild(); drawForm(); fields(); frame();
