// Тестовая гитара: записанные ноты (акустика/электро) или Карплус–Стронг, живой бой, плавающий темп, ошибки исполнения
import { readdirSync, readFileSync } from 'node:fs';
export const SR = +(process.env.SR ?? 48000);   // частота звуковой карты
const V = { Em:[40,47,52,55,59,64], C:[48,52,55,60,64], G:[43,47,50,55,59,67], 'D/F#':[42,50,57,62,66] };
const POWER = { Em:[40,47,52], C:[48,55,60], G:[43,50,55], 'D/F#':[42,50,57] };
export const rng = seed => () => { seed = (seed*1664525 + 1013904223) >>> 0; return seed/2**32; };
const gauss = r => Math.sqrt(-2*Math.log(Math.min(1,r()+1e-9)))*Math.cos(6.283*r());
export const STRUM = {
  eighths: [[0,1],[.5,.55],[1,.8],[1.5,.55],[2,.9],[2.5,.55],[3,.8],[3.5,.6]],
  zombie:  [[0,1],[1,.8],[1.5,.6],[2,.85],[2.25,.35],[2.5,.6],[3,.8],[3.5,.6],[3.75,.45]],
  ug:      [[0,1],[.5,.6],[1,.85],[1.5,.6],[1.75,.45],[2,.9],[2.5,.6],[3,.85],[3.5,.6],[3.75,.45]],
  sixteen: Array.from({length:16},(_,i)=>[i/4,i%4===0?.95:i%2===0?.65:.45]),
  quarters:[[0,1],[1,.8],[2,.85],[3,.8]],
  sparse:  [[0,1],[2,.7],[3,.6]],
  sync:    [[0,1],[.75,.5],[1.5,.8],[2.5,.7],[3,.6],[3.5,.7]],
  arp:     [[0,1],[.5,.6],[1,.6],[1.5,.6],[2,.7],[2.5,.6],[3,.6],[3.5,.6]],
};
const PC = { C:0,Cs:1,D:2,Ds:3,E:4,F:5,Fs:6,G:7,Gs:8,A:9,As:10,B:11 };
const bank = {};
function load(kind){
  return bank[kind] ??= readdirSync(new URL(`./samples/${kind}/`,import.meta.url)).map(f=>{
    const [,n,o]=f.match(/^([A-G]s?)(\d)/), b=readFileSync(new URL(`./samples/${kind}/${f}`,import.meta.url));
    let d=new Float32Array(b.buffer.slice(b.byteOffset,b.byteOffset+b.length));
    let pk=0; for(const x of d) pk=Math.max(pk,Math.abs(x)); let s=0; while(Math.abs(d[s])<pk*.08) s++;
    d=d.subarray(Math.max(0,s-60)); return { m:12*(+o+1)+PC[n], d:d.map(x=>x/pk) };
  });
}
function note(kind, midi, len, r){
  if(kind==='ks'){
    const P=SR/(440*2**((midi-69)/12)), n=Math.floor(P), fr=P-n, out=new Float32Array(len); let lp=0;
    for(let i=0;i<len;i++) if(i<=n){ lp+=.55*((r()*2-1)-lp); out[i]=lp; } else { const a=out[i-n], b=out[i-n-1]; const c=i-n-2>=0?out[i-n-2]:0; out[i]=.997*.5*((1-fr)*(a+b)+fr*(b+c)); }
    return out;
  }
  const best=load(kind).reduce((a,b)=>Math.abs(b.m-midi)<Math.abs(a.m-midi)?b:a), k=2**((midi-best.m)/12)*48000/SR, out=new Float32Array(len);
  for(let i=0;i<len;i++){ const x=i*k, j=x|0; if(j+1>=best.d.length) break; out[i]=best.d[j]*(1-x+j)+best.d[j+1]*(x-j); }
  return out;
}
// bars — порядок тактов цикла, который реально сыграл человек; hold: [номер такта, лишних долей]
export function render({ cycles=6, bars, hold, tempo=()=>82, strum='zombie', voice='acoustic', jitter=.008, drop=.05, drive=0, noise=.002, lead=1, seed=1, gain=.3, cents=0, mute=-1, pickup=false, chordSeq, room=0, laptop=false }) {
  const r=rng(seed), seq=bars??Array.from({length:cycles*4},(_,i)=>i%4), names=Object.keys(V);
  const beats=[]; seq.forEach((b,i)=>{ for(let q=0;q<4;q++) beats.push(b*4+q); if(hold&&hold[0]===i) for(let q=0;q<hold[1];q++) beats.push(null); });
  const times=[lead]; for(let i=0;i<=beats.length+2;i++){ let t=times[i]; for(let k=0;k<8;k++) t+=60/tempo(i+k/8)/8; times.push(t); }
  const out=new Float32Array(Math.ceil((times[beats.length]+1)*SR)), ev=[];
  if(pickup) ev.push({t:lead-.5*60/tempo(0),v:.5,chord:'Em',down:false,q:0});
  beats.forEach((p,i)=>{ if(p==null) return; const bar=p>>2,q0=p&3; if(mute===i>>2) return;
    for(const [q,v] of STRUM[strum]) if((q|0)===q0){ if(q>0&&r()<drop) continue; const f=q-q0; ev.push({t:times[i]+(times[i+1]-times[i])*f+(i||f?gauss(r)*jitter:0),v:v*(.85+.3*r()),chord:chordSeq?chordSeq[i>>2]:names[bar],down:f===0,q}); } });
  ev.forEach((e,i)=>{ const all=(drive?POWER:V)[e.chord], nx=(ev[i+1]?.t??e.t+3)+.04;
    const ns=strum==='arp'?[all[[0,2,3,4,3,2,3,4][Math.round(e.q*2)]%all.length]]:e.down?all:[...all].reverse().slice(0,4);
    ns.forEach((m,s)=>{ const st=Math.floor((e.t+s*.004)*SR), len=Math.min(out.length-st,Math.floor((nx-e.t)*SR)); if(len<=0||st<0) return; const w=note(voice,m+cents/100,len,r);
      for(let k=0;k<len;k++) out[st+k]+=w[k]*e.v*.3*Math.min(1,(len-k)/900); }); });
  for(let i=0;i<out.length;i++){ let x=out[i]*gain*2; if(drive) x=Math.tanh(x*drive)*.35; out[i]=x+gauss(r)*noise; }
  if(room||laptop){ // комната и дешёвый микрофон: реверберация, срез низа, шумоподавитель
    const D=[1499,1777,2203,2659].map(n=>({b:new Float32Array(n),i:0})); let a=0,y=0,env=0; const k=Math.exp(-6.283*(laptop?170:30)/SR);
    for(let i=0;i<out.length;i++){ let w=0; for(const d of D){const v=d.b[d.i]; d.b[d.i]=out[i]+v*.82; d.i=(d.i+1)%d.b.length; w+=v;} let x=out[i]+w*.25*room; y=k*(y+x-a); a=x; if(laptop){ env+=(Math.abs(y)-env)*(Math.abs(y)>env?.01:.00006); const g=Math.min(1,(Math.abs(y)*6/(env+.002))**.5); x=Math.tanh(y*g*3)/3; } else x=y; out[i]=x; } }
  // истинная позиция в цикле в момент t
  const truth=t=>{ let i=0; while(times[i+1]<t) i++; const p=beats[i]; return p==null||p===undefined?null:{pos:p+(t-times[i])/(times[i+1]-times[i]),spb:times[i+1]-times[i],i}; };
  return { audio:out, times, truth, end:times[beats.length], beats };
}
