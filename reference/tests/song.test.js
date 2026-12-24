import assert from 'node:assert/strict';
import { FORM, BARS, compile, withMidi, parseMidi, toggleStep } from '../site/song.js';
import { hands } from '../site/drummer.js';
for (const [n,b] of Object.entries(BARS)) for (const [l,s] of Object.entries(b)) assert.equal(s.length,16,n+' '+l);
const c=compile(FORM,BARS); assert.equal(c.length,27); 
console.log('циклов',c.length,'длительность при 84 BPM', (c.length*16*60/84/60).toFixed(2),'мин; событий',c.reduce((a,x)=>a+x.events.length,0));
for(const x of c) for(const b of x.bars) assert(BARS[b],b);
const t=toggleStep(BARS,'rest','K',0); assert.equal(t.rest.K,'x...............'); assert.deepEqual(BARS.rest,{});
let h=BARS; for(let i=0;i<3;i++) h=toggleStep(h,'rest','H',3); assert.equal(h.rest.H,'................');
// MIDI: формат 1, 480 ppq, running status, двойной темп
const mk=(bpm,div,notes)=>{ const v=n=>{const o=[n&127];while(n>>=7)o.unshift(n&127|128);return o}; const u=6e7/bpm|0; let tr=[0,255,81,3,u>>16,u>>8&255,u&255], last=0, first=true; for(const [b,n,vel] of notes){ const k=Math.round(b*div); tr.push(...v(k-last),...(first?[0x99]:[]),n,vel); last=k; first=false;} tr.push(0,255,47,0); return new Uint8Array([77,84,104,100,0,0,0,6,0,1,0,1,div>>8,div&255,77,84,114,107,0,0,tr.length>>8,tr.length&255,...tr]).buffer; };
let m=parseMidi(mk(82,480,[[0,36,127],[0.5,42,64],[1,38,100],[17,49,127]])); assert.equal(m.events.length,4); assert.equal(m.events[3].beat,17); assert.equal(m.events[2].inst,'S');
let w=withMidi(c,m.events); assert.equal(w.length,27); assert.equal(w[1].events[0].beat,1); assert.equal(w[1].events[0].inst,'C'); assert.equal(withMidi(c,m.events,1)[1].events[0].beat,5);
m=parseMidi(mk(167,960,[[0,36,127],[8,38,100],[1000,36,1]])); assert(m.half); assert.equal(m.events[1].beat,4); assert.equal(withMidi(c,m.events).length,32);
assert(parseMidi(new ArrayBuffer(3)).error); assert(parseMidi(mk(82,480,[])).error);
for(const cyc of c){ const h=hands(cyc.events); for(const s of ['R','L']) for(let i=1;i<h[s].length;i++) assert(h[s][i].beat-h[s][i-1].beat>.24,`рука ${s} не успевает: ${cyc.bars} ${h[s][i].beat}`); assert.equal(h.R.length+h.L.length+h.K.length,cyc.events.length,'удар без руки '+cyc.bars); }
console.log('OK');
