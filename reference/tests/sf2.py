import struct, sys
G={43:'key',44:'vel',48:'att',17:'pan',53:'sampleID',54:'mode',58:'root',51:'coarse',52:'fine',57:'excl',41:'inst',38:'rel',36:'dec',37:'sus',34:'atk',8:'fc'}
def load(p):
    b=open(p,'rb').read(); ch={}
    def walk(o,e):
        while o<e:
            i=b[o:o+4]; n=struct.unpack('<I',b[o+4:o+8])[0]
            if i in(b'RIFF',b'LIST'): walk(o+12,o+8+n)
            else: ch[i.decode()]=(o+8,n)
            o+=8+n+(n&1)
    walk(0,len(b)); 
    def rec(k,f): o,n=ch[k]; s=struct.calcsize(f); return [struct.unpack(f,b[o+i:o+i+s]) for i in range(0,n,s)]
    sh=rec('shdr','<20sIIIIIBbHH'); nm=lambda x:x.split(b'\0')[0].decode('latin1')
    def zones(hdr,bag,gen):
        out=[]
        for a,c in zip(hdr,hdr[1:]):
            zs=[]
            for z in range(a[-1],c[-1]):
                d={}
                for g in range(bag[z][0],bag[z+1][0]):
                    op,v=gen[g]; k=G.get(op,op); d[k]=(v&255,v>>8) if k in('key','vel') else v if k in('sampleID','inst') else struct.unpack('<h',struct.pack('<H',v))[0]
                zs.append(d)
            out.append(zs)
        return out
    ih=rec('inst','<20sH'); iz=zones(ih,rec('ibag','<HH'),rec('igen','<HH'))
    info={k:b[ch[k][0]:sum(ch[k])].split(b'\0')[0].decode('latin1') for k in('INAM','ICOP','ICMT','IENG') if k in ch}
    ph=[(x[0],x[1],x[2],x[3]) for x in rec('phdr','<20sHHHIII')]
    pz=zones([(p[0],p[3]) for p in ph],rec('pbag','<HH'),rec('pgen','<HH'))
    return dict(b=b,smpl=ch['smpl'][0],shdr=sh,inst=[nm(i[0]) for i in ih],iz=iz,info=info,pz=pz,ph=[nm(p[0]) for p in ph],nm=nm)
if __name__=='__main__':
    for p in sys.argv[1:]:
        s=load(p); print('=====',p.split('/')[-1],s['info']); print('presets',s['ph'])
        for i,zs in enumerate(s['iz']):
            rows=[]
            for z in zs:
                if 'sampleID' not in z: rows.append(f'  [glob {z}]'); continue
                h=s['shdr'][z['sampleID']]; rows.append(f"  key{z.get('key')} vel{z.get('vel')} {s['nm'](h[0])} {(h[2]-h[1])/h[5]:.2f}s sr{h[5]} pan{z.get('pan')} att{z.get('att')} type{h[9]}")
            print(s['inst'][i],len(zs)); print('\n'.join(rows[:200]))
