// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Prelude of the generated programs: loads, stores and helpers.
#ifdef __i386__
#define __MM_MALLOC_H
#endif
#include <immintrin.h>
typedef unsigned char uint8_t;typedef unsigned short uint16_t;typedef unsigned uint32_t;typedef unsigned long long uint64_t;
#ifdef __cplusplus
#endif
void*memcpy(void*,const void*,__SIZE_TYPE__);
#define CA2(a,b) a##b
#define CA(a,b) CA2(a,b)
#define P(x) CA(PFX,x)
#define NI __attribute__((noinline)) static
#define SI static inline
SI uint16_t bits(__bf16 b){uint16_t u;memcpy(&u,&b,2);if((u&0x7fff)>0x7f80)u=0x7fc0;return u;}
SI uint16_t hbits(_Float16 b){uint16_t u;memcpy(&u,&b,2);if((u&0x7fff)>0x7c00)u=0x7e00;return u;}
SI __bf16 mk(uint16_t u){__bf16 b;memcpy(&b,&u,2);return b;}
/* scalar bf16 values are normal, zero, infinite or the default NaN: a native build converts the others */
SI uint16_t sanb(uint16_t u){if(!(u&0x7f80))u&=0x8000;if((u&0x7fff)>0x7f80)u=0x7fc0;return u;}
SI __bf16 san(int i){return mk(sanb((uint16_t)i));}
SI uint16_t rb(__bf16 b){uint16_t u;memcpy(&u,&b,2);return u;}
SI __bf16 fix(__bf16 b){return mk(sanb(rb(b)));}
#define hd(x) (x)
/* NaN results of arithmetic: which one is up to the compiler */
SI __bf16 an(__bf16 b){return mk(bits(b));}
SI __bf16 sabs(__bf16 b){return mk(hd(rb(b))&0x7fff);} SI __bf16 sneg(__bf16 b){return mk(hd(rb(b))^0x8000);} SI __bf16 scps(__bf16 a,__bf16 b){return mk((hd(rb(a))&0x7fff)|(hd(rb(b))&0x8000));}
/* which of two NaN operands an FMA returns depends on the form the compiler picks */
SI __m512 cn(__m512 r){return _mm512_mask_mov_ps(r,_mm512_cmp_ps_mask(r,r,3),_mm512_set1_ps(__builtin_nanf("")));}
SI __m128 cs(__m128 r){return _mm_mask_mov_ps(r,_mm_cmp_ps_mask(r,r,3),_mm_set1_ps(__builtin_nanf("")));}
SI __m128bh vset(__m128bh v,__bf16 s,int i){v[i&7]=s;return v;} SI __m256bh vset2(__m256bh v,__bf16 s,int i){v[i&15]=s;return v;}
SI __m128bh vsplat(__bf16 s){__m128bh v={s,s,s,s,s,s,s,s};return v;}
NI __m128bh sel3(__m128bh a,__m128bh b,__m128bh c){return (_mm_cvtsi128_si32((__m128i)c)&1)?a:b;}
NI __m256bh nw(__m256bh a,__m256bh b){return (__m256bh)_mm256_mask_blend_epi16(0xa5c3,(__m256i)a,(__m256i)b);}
NI __m512bh nz(__m512bh a,__m512bh b){return (__m512bh)_mm512_unpacklo_epi16((__m512i)a,(__m512i)b);}
NI __m128bh nv(__m128bh a,__m128bh b){a[3]=b[4];return a;}
/* more boundary shapes */
struct P2{__bf16 a,b;};NI struct P2 p2(__bf16 a,__bf16 b){struct P2 r={b,a};return r;}
NI __bf16 st7(__bf16 a,int b,__bf16 c,__bf16 d,__bf16 e,__bf16 f,__bf16 g,__bf16 h,__bf16 i,__bf16 j){return (b&1)?j:i;}
NI __m128bh thruv(__m128bh a){return a;} static __bf16 volatile gv;NI __bf16 vg(__bf16 a){gv=a;return gv;}
NI __bf16 at(__bf16 a){__bf16 x=a,o;__bf16 z=mk(0x7c01);__atomic_exchange(&x,&z,&o,5);return o;}
NI __bf16 un(__bf16 a){union{__bf16 b;uint16_t s;unsigned char c[2];}u;u.b=a;u.c[0]^=1;u.c[0]^=1;return u.b;}
NI __bf16 lo(const __bf16*restrict_p,int n){__bf16 r=restrict_p[0];for(int i=0;i<n;i++)if((rb(restrict_p[i])&0x7fff)>(rb(r)&0x7fff))r=restrict_p[i];return r;}
NI __bf16 ns(__bf16 a,__bf16 b){return a>b?a:b;}
SI __bf16 lo2(__m128bh v){__bf16 a[8];memcpy(a,&v,16);for(int i=0;i<8;i++)a[i]=fix(a[i]);return lo(a,8);}
NI __m128bh vabs(__m128bh v){uint16_t a[8];memcpy(a,&v,16);for(int i=0;i<8;i++)a[i]&=0x7fff;memcpy(&v,a,16);return v;}
struct SM{__bf16 v;__m128bh w;float f;};
NI struct SM sm(__bf16 a,__m128bh b){struct SM r={fix(b[2]),b,1.f};if(a>0)r.v=a;return r;}
#define LD(t,ty) SI ty ld_##t(const void*p){ty r;memcpy(&r,p,sizeof r);return r;}
LD(V,__m128bh) LD(W,__m256bh) LD(Z,__m512bh) LD(A,__m128) LD(B,__m256) LD(C,__m512) LD(I,__m128i) LD(J,__m256i) LD(K,__m512i) LD(f,float) LD(h,_Float16) LD(i,int)
SI __bf16 ld_s(const void*p){uint16_t u;memcpy(&u,p,2);return mk(sanb(u));}
SI void cf(void*p,int n){uint32_t u;for(int i=0;i<n;i+=4){memcpy(&u,(char*)p+i,4);if((u&0x7fffffff)>0x7f800000){u=0x7fc00000;memcpy((char*)p+i,&u,4);}}}
#define ST(t,ty) SI void st_##t(void*p,ty v){memcpy(p,&v,sizeof v);}
#define SF(t,ty) SI void st_##t(void*p,ty v){memcpy(p,&v,sizeof v);cf(p,sizeof v);}
ST(V,__m128bh) ST(W,__m256bh) ST(Z,__m512bh) SF(A,__m128) SF(B,__m256) SF(C,__m512) ST(I,__m128i) ST(J,__m256i) ST(K,__m512i) SF(f,float) ST(i,int)
SI void st_s(void*p,__bf16 v){uint16_t u=bits(v);memcpy(p,&u,2);} SI void st_h(void*p,_Float16 v){uint16_t u=hbits(v);memcpy(p,&u,2);}
