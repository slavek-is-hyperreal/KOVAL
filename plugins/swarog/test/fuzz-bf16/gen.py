#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""gen.py <seed> <kernels> <output.c>: random C programs that mix the intrinsics of mem512 and bf16 with
ordinary __bf16 and _Float16 code. Deterministic for a seed. Even seeds use many constant operands.
Reads pre.h from its own directory."""
import os,random,sys
seed=int(sys.argv[1]);NK=int(sys.argv[2]);R=random.Random(seed)
T={'V':'__m128bh','W':'__m256bh','Z':'__m512bh','A':'__m128','B':'__m256','C':'__m512','I':'__m128i','J':'__m256i','K':'__m512i','s':'__bf16','f':'float','h':'_Float16','i':'int','D':'__m512d'}
# (result, args, template)
ops=[
('V','VVV','sel3(%s,%s,%s)'),
('V','A','_mm_cvtneps_pbh(%s)'),('V','B','_mm256_cvtneps_pbh(%s)'),('W','C','_mm512_cvtneps_pbh(%s)'),
('V','AA','_mm_cvtne2ps_pbh(%s,%s)'),('W','BB','_mm256_cvtne2ps_pbh(%s,%s)'),('Z','CC','_mm512_cvtne2ps_pbh(%s,%s)'),
('V','ViAA','_mm_mask_cvtne2ps_pbh(%s,%s,%s,%s)'),('W','iBB','_mm256_maskz_cvtne2ps_pbh(%s,%s,%s)'),('Z','ZiCC','_mm512_mask_cvtne2ps_pbh(%s,%s,%s,%s)'),
('V','ViA','_mm_mask_cvtneps_pbh(%s,%s,%s)'),('V','iB','_mm256_maskz_cvtneps_pbh(%s,%s)'),('W','WiC','_mm512_mask_cvtneps_pbh(%s,%s,%s)'),
('A','AVV','_mm_dpbf16_ps(%s,%s,%s)'),('B','BWW','_mm256_dpbf16_ps(%s,%s,%s)'),('C','CZZ','_mm512_dpbf16_ps(%s,%s,%s)'),
('A','AiVV','_mm_mask_dpbf16_ps(%s,%s,%s,%s)'),('C','iCZZ','_mm512_maskz_dpbf16_ps(%s,%s,%s,%s)'),
('A','V','_mm_cvtpbh_ps(%s)'),('B','V','_mm256_cvtpbh_ps(%s)'),('C','W','_mm512_cvtpbh_ps(%s)'),('C','iW','_mm512_maskz_cvtpbh_ps(%s,%s)'),
('I','V','(__m128i)(%s)'),('V','I','(__m128bh)(%s)'),('J','W','(__m256i)(%s)'),('W','J','(__m256bh)(%s)'),('K','Z','(__m512i)(%s)'),('Z','K','(__m512bh)(%s)'),
('I','II','_mm_xor_si128(%s,%s)'),('I','I','_mm_abs_epi16(%s)'),('I','iII','_mm_mask_blend_epi16(%s,%s,%s)'),('J','iJJ','_mm256_mask_blend_epi16(%s,%s,%s)'),('K','iKK','_mm512_mask_blend_epi16(%s,%s,%s)'),
('I','I','_mm_and_si128(%s,_mm_set1_epi16(0x7fff))'),('J','J','_mm256_xor_si256(%s,_mm256_set1_epi16(-32768))'),('K','K','_mm512_or_si512(%s,_mm512_set1_epi16(-32768))'),
('V','V','(__m128bh)((__v8hu)(%s)&0x7fff)'),('W','W','(__m256bh)((__v16hu)(%s)^0x8000)'),('Z','Z','(__m512bh)((__v32hu)(%s)|0x8000)'),
('V','Vsi','vset(%s,%s,%s)'),('s','Vi','fix((%s)[(%s)&7])'),('s','W','fix((%s)[11])'),('W','Wsi','vset2(%s,%s,%s)'),('s','Zi','fix((%s)[(%s)&31])'),
('V','VV','__builtin_shufflevector(%s,%s,0,9,2,11,15,4,1,8)'),('W','VV','__builtin_shufflevector(%s,%s,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15)'),('Z','WW','__builtin_shufflevector(%s,%s,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31)'),
('V','W','__builtin_shufflevector(%s,%s,8,9,10,11,12,13,14,15)'),('W','Z','__builtin_shufflevector(%s,%s,1,3,5,7,9,11,13,15,17,19,21,23,25,27,29,31)'),('V','s','vsplat(%s)'),
('W','iWW','(%s&1)?(%s):(%s)'),('Z','iZZ','(%s&1)?(%s):(%s)'),('V','iVV','(%s&1)?(%s):(%s)'),('s','iss','(%s&1)?(%s):(%s)'),
('W','WW','nw(%s,%s)'),('Z','ZZ','nz(%s,%s)'),('V','VV','nv(%s,%s)'),('s','ss','ns(%s,%s)'),('s','ss','p2(%s,%s).a'),('s','siss','st7(%s,%s,%s,sneg(%s),mk(0x3f81),mk(0x3f82),mk(0x3f83),mk(0x3f84),mk(0x7c06),mk(0x7c05))'),('V','V','thruv(%s)'),('s','s','vg(%s)'),('s','s','at(%s)'),('s','s','un(%s)'),('s','V','lo2(%s)'),('V','V','vabs(%s)'),('s','ss','an((__bf16)__arithmetic_fence(san(bits(%s))+san(bits(%s))))'),('V','VV','(__m128bh)(((__v8hu)(%s)&0x7fff)|((__v8hu)(%s)&0x8000))'),('s','sV','sm(%s,%s).v'),
('s','s','sabs(%s)'),('s','s','sneg(%s)'),('s','ss','scps(%s,%s)'),('s','s','-(%s)'),('s','ss','an((__bf16)(%s+%s))'),('s','ss','an((__bf16)(%s*%s))'),('s','f','(__bf16)(%s)'),('f','s','(float)(%s)'),('i','ss','(%s<%s)'),('i','s','bits(%s)'),('s','i','san(%s)'),('i','s','__builtin_isnan(%s)+2*__builtin_signbit(%s)'),
('s','f','_mm_cvtness_sbh(%s)'),('f','s','_mm_cvtsbh_ss(%s)'),
('h','f','(_Float16)(%s)'),('f','h','(float)(%s)'),('h','hh','(_Float16)(%s*%s)'),('h','ihh','(%s&2)?(%s):(%s)'),('i','h','hbits(%s)'),
('i','ii','(%s^%s)'),('i','ii','(int)((unsigned)%s*2654435761u+(unsigned)%s)'),
('C','CCC','cn(_mm512_fmadd_round_ps(%s,%s,%s,11))'),('C','CiCC','cn(_mm512_mask_fnmsub_round_ps(%s,%s,%s,%s,9))'),('C','CCC','cn(_mm512_fmaddsub_round_ps(%s,%s,%s,10))'),
('A','AAA','cs(_mm_fmadd_round_ss(%s,%s,%s,10))'),('A','AiAA','cs(_mm_mask_fnmadd_round_ss(%s,%s,%s,%s,11))'),
('J','C','_mm512_cvtps_ph(%s,3)'),('J','C','_mm512_cvtps_ph(%s,4)'),('C','J','_mm512_cvtph_ps(%s)'),('C','CiJ','_mm512_mask_cvtph_ps(%s,%s,%s)'),('I','IiB','_mm256_mask_cvtps_ph(%s,%s,%s,1)'),
('K','K','_mm512_i32gather_epi32(_mm512_and_si512(%s,_mm512_set1_epi32(15)),mem,4)'),('C','CiK','_mm512_mask_i32gather_ps(%s,%s,_mm512_and_si512(%s,_mm512_set1_epi32(63)),mem,1)'),
('A','V','(__m128)(%s)'),('C','Z','(__m512)(%s)'),('Z','C','(__m512bh)(%s)'),('B','BB','_mm512_castps512_ps256(cn(_mm512_castps256_ps512(_mm256_add_ps(%s,%s))))'),('A','AA','cs(_mm_mul_ps(%s,%s))'),('I','A','_mm_cvtps_epi32(%s)'),
('A','C','_mm512_castps512_ps128(%s)'),('B','C','_mm512_castps512_ps256(%s)'),('C','A','_mm512_broadcast_f32x4(%s)'),('A','f','_mm_set1_ps(%s)'),('f','A','_mm_cvtss_f32(%s)'),
]
pre=open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'pre.h')).read()
out=[pre]
stmts_mem="_mm512_mask_i32scatter_ps(mem,(__mmask16)%s,_mm512_and_si512(%s,_mm512_set1_epi32(15)),%s,4);"
for k in range(NK):
    L=[f'void P(k{k})(const unsigned char*in,unsigned char*out,int*mem){{']
    vs={t:[] for t in T};n=0;off=0
    for t in 'VVWWZZABCCIJKssssffhhiiiii':
        if seed%2==0 and R.random()<.6:
            sz={'V':8,'W':16,'Z':32,'A':8,'B':16,'C':32,'I':8,'J':16,'K':32}.get(t)
            pat=lambda:R.choice([R.getrandbits(16),0x7c00|R.getrandbits(8),0,0x8000,0x3f80,0x3c00,R.getrandbits(7),0xffff,0x7f80,0xff80])
            if sz: L.append(f' {T[t]} v{n}=({T[t]})(__v{sz}hu){{'+','.join(str(pat()) for _ in range(sz))+'};')
            elif t=='s': L.append(f' __bf16 v{n}=san({pat()});')
            elif t=='h': L.append(f' _Float16 v{n}={R.choice(["1.5","-0.0","3e-6","65504.0","0.1"])};')
            elif t=='f': L.append(f' float v{n}={R.choice(["1.5f","-0.0f","3e-3f","1e38f","0.1f","1e-35f"])};')
            else: L.append(f' int v{n}={R.getrandbits(16)};')
        else: L.append(f' {T[t]} v{n}=ld_{t}(in+{off});')
        vs[t].append(f'v{n}');n+=1;off+=64
    depth=R.randint(6,40)
    for _ in range(depth):
        r,a,e=R.choice(ops);ar=[R.choice(vs[c][-6:]) for c in a];nn=e.count('%s')
        while len(ar)<nn: ar.append(ar[-1])
        x=e%tuple(ar)
        if R.random()<.08:
            c=R.choice(vs['i'][-5:]);o=R.choice(vs[r][-5:]);L.append(f' {T[r]} v{n}={o};for(int q=0;q<({c}&3);q++){{v{n}={x};mem[q]^=q+3;}}')
        elif R.random()<.1:
            o=R.choice(vs[r][-5:]);c=R.choice(vs['i'][-5:]);L.append(f' {T[r]} v{n}={o};if({c}&4)v{n}={x};')
        else: L.append(f' {T[r]} v{n}={x};')
        vs[r].append(f'v{n}');n+=1
        if R.random()<.06: L.append(' '+stmts_mem%(R.choice(vs['i']),R.choice(vs['K']),R.choice(vs['C'])))
    off=0
    for t in T:
        if t=='D':continue
        for v in vs[t][-4:]: L.append(f' st_{t}(out+{off},{v});');off+=64
    L.append('}');out.append("\n".join(L))
out.append('typedef void(*kf)(const unsigned char*,unsigned char*,int*);const kf P(tab)[]={'+",".join(f'P(k{k})' for k in range(NK))+'};')
open(sys.argv[3],'w').write("\n".join(out)+"\n")
