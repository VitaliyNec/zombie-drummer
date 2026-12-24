# SF2 (AVL Drumkits, CC BY-SA 3.0) -> один MP3 на установку + карта сэмплов
import sys, json, subprocess, numpy as np; sys.path.insert(0,'.'); from sf2 import load
SR=44100; D='apt/avl/usr/share/sounds/sf2/'
KEYS={'K':36,'S':38,'T':45,'F':41,'H':42,'O':48,'P':46,'C':49,'D':57,'R':51}
LEN={'K':.8,'S':.8,'T':1.3,'F':1.5,'H':.35,'O':.7,'P':.6,'C':3.0,'D':3.0,'R':2.2}
for name,f in [('pearl','Black_Pearl_4_LV2.sf2'),('zeppelin','Red_Zeppelin_4_LV2.sf2')]:
    s=load(D+f); pcm=np.frombuffer(s['b'],dtype='<i2',offset=s['smpl'],count=s['shdr'][-2][2]); layers={k:[] for k in KEYS}
    for h in s['shdr'][:-1]:
        n=s['nm'](h[0])
        for k,key in KEYS.items():
            if n.startswith(f'{key}-') : layers[k].append((n,pcm[h[1]:h[2]].astype(np.float32)/32768))
    out=[np.zeros(int(.05*SR)),np.r_[0.9,-0.9,np.zeros(int(.15*SR))]]; pos=sum(map(len,out)); idx={}   # щелчок на 50 мс: по нему ловим сдвиг декодера
    print(name)
    for k,ls in layers.items():
        idx[k]=[]; ls.sort(key=lambda x:x[0]); assert len(ls)==5,(k,len(ls))
        for n,x in ls:
            pk=np.abs(x).max(); on=int(np.argmax(np.abs(x)>pk*.06)); on0=on; on=max(0,on-int(.0008*SR)); y=x[on:on+int(LEN[k]*SR)].copy()
            fade=min(len(y)//3,int(.12*SR)); y[-fade:]*=np.linspace(1,0,fade)**2
            env=np.sqrt(np.convolve(y**2,np.ones(441)/441,'same')); t20=(len(env)-np.argmax(env[::-1]>env.max()*.1))/SR
            spec=np.abs(np.fft.rfft(y[:8192]*np.hanning(min(len(y),8192)) if len(y)>=8192 else np.pad(y,(0,8192-len(y)))))**2; fr=np.fft.rfftfreq(8192,1/SR)
            idx[k].append({'at':round(pos/SR,5),'len':round(len(y)/SR,4),'peak':round(float(np.abs(y).max()),3)})
            print(f"  {k} {n:18s} пик {np.abs(y).max():.2f} атака+{on0/SR*1000:.1f}мс -20дБ за {t20*1000:.0f}мс центр {(spec*fr).sum()/spec.sum():.0f}Гц")
            pad=np.zeros(int(.06*SR)); out+= [y,pad]; pos+=len(y)+len(pad)
    a=np.concatenate(out); (a*.89*32767).astype('<i2').tofile(f'/tmp/{name}.raw')
    subprocess.run(['ffmpeg','-v','error','-y','-f','s16le','-ar',str(SR),'-ac','1','-i',f'/tmp/{name}.raw','-c:a','libmp3lame','-b:a','144k',f'../site/kit-{name}.mp3'],check=True)
    json.dump({'mark':.05,'gain':.89,'samples':idx},open(f'/tmp/{name}.json','w')); print('  всего с',round(len(a)/SR,1))
m={n:json.load(open(f'/tmp/{n}.json')) for n in('pearl','zeppelin')}
open('../site/kits.js','w').write('// Карта сэмплов в kit-*.mp3, создаёт kits/build_kits.py: начало и длина в секундах, пик; слои от тихого к громкому.\n// AVL Drumkits, Glen MacArthur, CC BY-SA 3.0. Сэмплы подрезаны и сжаты в MP3.\nexport const KITS = '+json.dumps(m,separators=(',',':')).replace('},"','},\n"')+';\n')
