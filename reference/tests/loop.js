// Замкнутый контур: гитара + барабаны, вернувшиеся в микрофон через «колонки и комнату»
import { createAnalyzer, createDecimator, wrapBeats } from '../site/tracker.js';
import { createSession } from '../site/session.js';
import { measurePath, sweepBuffer, SWEEP, TAIL } from '../site/echo.js';
import { FORM, BARS, compile } from '../site/song.js';
import { loadKit } from './kit.js';
import { render, SR, rng } from './guitar.js';
const cycles=compile(FORM,BARS), kit=loadKit(SR);
export const pct=(a,p)=>{const s=[...a].sort((x,y)=>x-y);return s.length?s[Math.min(s.length-1,Math.floor(p*s.length))]:NaN};
const IR=(()=>{const r=rng(5),h=new Float32Array(SR*.09);h[0]=1;for(let i=60;i<h.length;i++)h[i]=(r()*2-1)*.05*Math.exp(-i/SR/.022);h[190]+=.35;h[410]-=.25;return h})();
const hp=(x,fc)=>{let a=0,y=0;const k=Math.exp(-6.283*fc/SR);return x.map(v=>{y=k*(y+v-a);a=v;return y})};
const speaker=d=>{const o=new Float32Array(d.length+IR.length);const nz=[];IR.forEach((v,i)=>{if(v)nz.push([i,v])});for(const [i,v] of nz)for(let k=0;k<d.length;k++)o[i+k]+=d[k]*v;return hp(o,140)};
let wet=null;
export function soundcheck(bleed,rtl,noise=.002){ const d=sweepBuffer({sampleRate:SR,createBuffer:(c,n)=>{const x=new Float32Array(n);return{getChannelData:()=>x}}}).getChannelData(0), n=Math.ceil((SWEEP+TAIL)*SR), ref=new Float32Array(n), mic=new Float32Array(n); ref.set(d); const w=speaker(d),o=Math.round(rtl*SR); for(let i=0;i<w.length&&i+o<n;i++) mic[i+o]=Math.tanh(w[i]*1.2)/1.2*bleed; for(let i=0;i<n;i++) mic[i]+=(Math.random()-.5)*noise;
  const down=x=>{const q=createDecimator(SR),y=[];for(const v of x){const z=q.push(v);if(z!==null)y.push(z)}return Float32Array.from(y)}; return measurePath(down(mic),down(ref),createDecimator(SR).rate); }
export function play(gOpts, { bleed=0, rtl=.09, start=0, estRtl, stopAt, check=true, drift=1, bpm=83 }={}) {
  const g=render(gOpts), mic=Float32Array.from(g.audio), ref=new Float32Array(mic.length), leak=new Float32Array(mic.length+SR);
  if(stopAt) for(let i=Math.floor(stopAt*SR);i<mic.length;i++) mic[i]=(Math.random()-.5)*.003;
  if(bleed) wet??=Object.fromEntries(Object.entries(kit).map(([k,[d]])=>[k,speaker(d)]));
  const path=check&&bleed?soundcheck(bleed,rtl):null, an=createAnalyzer(SR,{path}), s=createSession({fps:SR/an.hop,cycles,start,bpm,bleed:!!path,rtl:path?.delay??estRtl??rtl}), hits=[], phases=[];
  for(let p=0;p<mic.length;p+=512){
    const now=(p+512)/SR, m=mic.slice(p,p+512); if(bleed) for(let i=0;i<m.length;i++) m[i]+=Math.tanh(leak[p+i]*1.2)/1.2*bleed*drift;
    an.push(m,ref.subarray(p,p+512), f=>s.onFrame(f,f.end/SR-f.lag));
    for(const h of s.pull(now,.1)){ const w=Math.max(h.when,now); hits.push({...h,heard:w+rtl,late:now-h.when});
      if(bleed){ const d=kit[h.inst][0], o=Math.floor(w*SR), q=wet[h.inst], o2=Math.floor((w+rtl)*SR), v=h.vel**1.5; for(let i=0;i<d.length&&o+i<ref.length;i++) ref[o+i]+=d[i]*v; for(let i=0;i<q.length&&o2+i<leak.length;i++) leak[o2+i]+=q[i]*v; } }
    const ph=s.view(now).phase; if(ph!==phases.at(-1)?.[0]) phases.push([ph,+now.toFixed(1)]);
  }
  const res=hits.map(h=>{const u=g.truth(h.heard);if(!u)return null;const d=wrapBeats(h.beat-u.pos);return {d,ms:-d*u.spb*1000}}).filter(Boolean);
  const ok=res.filter(r=>Math.abs(r.d)<.25).map(r=>r.ms), abs=ok.map(Math.abs);
  return { path, n:hits.length, bias:ok.reduce((a,b)=>a+b,0)/ok.length, med:pct(abs,.5), p95:pct(abs,.95), lost:100*(res.length-ok.length)/res.length, late:hits.filter(h=>h.late>.01).length, phases, hits, g };
}
