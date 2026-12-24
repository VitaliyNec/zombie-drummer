# Настоящая страница в Chrome; «колонки» возвращают барабаны в «микрофон» с задержкой 120 мс
import asyncio, json, base64, sys, statistics as st, subprocess
from playwright.async_api import async_playwright
def hook(bpm,leak,wake=0): return """
(()=>{const WAV='%s',LEAK=%s,WAKE=%d;let ctx=null,msd,leakIn,out;window.__hits=[];window.__g=0;
const AC=window.AudioContext;window.AudioContext=class extends AC{constructor(o){super(o);if(ctx)return;ctx=this;msd=new MediaStreamAudioDestinationNode(ctx);leakIn=ctx.createGain();const d=ctx.createDelay(1);d.delayTime.value=.12;const h=ctx.createBiquadFilter();h.type='highpass';h.frequency.value=150;const g=ctx.createGain();g.gain.value=WAKE?0:LEAK;window.__wake=()=>{g.gain.value=LEAK};leakIn.connect(d).connect(h).connect(g);out=g}};
const c=AudioNode.prototype.connect;AudioNode.prototype.connect=function(d,...a){if(ctx&&d===ctx.destination&&leakIn)c.call(this,leakIn);return c.call(this,d,...a)};
const s=AudioBufferSourceNode.prototype.start;AudioBufferSourceNode.prototype.start=function(w,...a){if(a.length)__hits.push([w,this.context.currentTime]);return s.call(this,w,...a)};
navigator.mediaDevices.getUserMedia=async()=>{msd=new MediaStreamAudioDestinationNode(ctx);out.disconnect();c.call(out,msd);const u=Uint8Array.from(atob(WAV),x=>x.charCodeAt(0));const b=await ctx.decodeAudioData(u.buffer);const n=ctx.createBufferSource();n.buffer=b;c.call(n,msd);window.__g=ctx.currentTime+3.2;s.call(n,window.__g);return msd.stream}})()"""%(base64.b64encode(open(f'/tmp/g{bpm}.wav','rb').read()).decode(),leak,wake)
async def main():
    async with async_playwright() as p:
        b=await p.chromium.launch(executable_path='/usr/bin/google-chrome',args=['--no-sandbox','--autoplay-policy=no-user-gesture-required'])
        for name,bpm,leak,wake,before in (('повторный запуск x3',100,1.0,0,['listen','listen','listen']),('сначала «Измерить»',83 if 0 else 100,.8,0,['measure']),('Bluetooth проглотил свист',100,.8,1,['listen'])):
            pg=await b.new_page(viewport={'width':720,'height':1000},accept_downloads=True); pg.on('pageerror',lambda e:print('ERR',e))
            await pg.add_init_script(hook(bpm,leak,wake)); await pg.goto('file:///home/claude/zombie/dist/Zombie-drums.html'); await pg.wait_for_timeout(500); T=lambda i:pg.evaluate(f"document.getElementById('{i}').textContent")
            await pg.click('[data-c="1"]')
            for x in before:
                await pg.click('#'+x); await pg.wait_for_timeout(4500 if x=='listen' else 3000)
                if x=='listen': await pg.click('#listen'); await pg.wait_for_timeout(300)
            await pg.click('[data-c="1"]'); await pg.evaluate('__hits.length=0'); await pg.click('#listen'); await pg.wait_for_timeout(2600); await pg.evaluate('window.__wake()'); await pg.wait_for_timeout(25500)
            print('---',name,'|',await T('status'),'| темп',await T('bpm'),'|',await T('delay-v'))
            hits=await pg.evaluate('__hits'); g0=await pg.evaluate('__g'); t=json.load(open(f'/tmp/g{bpm}.json'))
            ev=json.loads(subprocess.run(['node','--input-type=module','-e',"import {compile,FORM,BARS} from '/home/claude/zombie/site/song.js';console.log(JSON.stringify(compile(FORM,BARS).slice(1,5).flatMap((c,i)=>c.events.map(e=>e.beat+16*i))))"],capture_output=True,text=True).stdout)
            at=lambda q:g0+t[int(q)]+(t[int(q)+1]-t[int(q)])*(q-int(q)); grid=sorted({round(at(q),4) for q in ev if q<62})
            for nm,lo,hi in (('начало',3,12),('дальше',16,26)):
                err=[min((w+.12-x for x in grid),key=abs)*1000 for w,_ in hits if g0+lo<w+.12<g0+hi]
                if err: print('  ',nm,len(err),'ударов, медиана',round(st.median(err),1),'мс, p95',round(sorted(map(abs,err))[int(len(err)*.95)],1))
            async with pg.expect_download() as d: await pg.click('#tape')
            await (await d.value).save_as('/tmp/tape.wav'); raw=open('/tmp/tape.wav','rb').read(); import numpy as np; z=np.frombuffer(raw[44:],dtype='<i2').reshape(-1,2)[:,0]; k=len(z)//512*512; c=z[:k].reshape(-1,512); loud=np.abs(c).max(1)>200; hole=((c==0).all(1)[1:-1]&loud[:-2]&loud[2:]).sum(); print('   запись',round(len(z)/int.from_bytes(raw[24:28],'little'),1),'с, дыр в звуке:',hole)
            await pg.close()
        await b.close()
asyncio.run(main())
