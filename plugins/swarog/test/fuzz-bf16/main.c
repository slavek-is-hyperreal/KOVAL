// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// main.c <kernels> <iterations> <0|1: other MXCSR modes too>: compares three builds of a generated program.
// DIFF: the tested build differs from both the native and the reference build. NATREF: it differs from the
// native build but not from the reference (a NaN or, llvm-project#221052, a denormal that the native build changes; not an error).
// CSR: MXCSR changed. Exit: bit 0 DIFF, bit 1 CSR.
#define __MM_MALLOC_H
#include <xmmintrin.h>
typedef unsigned char uint8_t;typedef unsigned short uint16_t;typedef unsigned uint32_t;typedef unsigned long long uint64_t;
int printf(const char*,...);void*memcpy(void*,const void*,__SIZE_TYPE__);void*memset(void*,int,__SIZE_TYPE__);int memcmp(const void*,const void*,__SIZE_TYPE__);int atoi(const char*);
typedef void(*kf)(const unsigned char*,unsigned char*,int*);extern const kf nat_tab[],ref_tab[],low_tab[];
static uint64_t s=88172645463325252ull;static uint64_t rnd(void){s^=s<<13;s^=s>>7;s^=s<<17;return s;}
int main(int c,char**v){int nk=atoi(v[1]),it=atoi(v[2]),md=c>3?atoi(v[3]):0;static _Alignas(64) unsigned char in[4096],o[3][8192];static int m0[64],m[3][64];const kf*t[3]={nat_tab,ref_tab,low_tab};int bad=0;
for(int k=0;k<nk;k++){int dn=0,dl=0;for(int i=0;i<it&&!dl;i++){int cls=rnd()%4;for(int j=0;j<4096;j+=2){uint16_t u=rnd();int z=cls==0?0:rnd()%6;if(z==1)u=0x7c00|(u&0x83ff);if(z==2)u=0x3f00|(u&0x80ff);if(z==3)u=(u&1)?0x3f80:u&0x8000;if(z==4)u&=0x807f;memcpy(in+j,&u,2);}
for(int j=0;j<64;j++)m0[j]=rnd();unsigned csr=0x1f80;if(md)csr|=(i&3)<<13|(i&4?0x40:0)|(i&8?0x8000:0);
for(int q=0;q<3;q++){memcpy(m[q],m0,sizeof m0);memset(o[q],0,8192);_mm_setcsr(csr);t[q][k](in,o[q],m[q]);unsigned now=_mm_getcsr();_mm_setcsr(0x1f80);if((now^csr)&~63u){printf(" CSR k%d build %d %x %x\n",k,q,csr,now);bad|=2;}}
int a=memcmp(o[2],o[0],8192)||memcmp(m[2],m[0],sizeof m0),b=memcmp(o[2],o[1],8192)||memcmp(m[2],m[1],sizeof m0);
if(a&&(b||!dn)){int j=0;while(j<8192&&o[0][j]==o[2][j])j++;j&=~1;printf(" %s k%d iter %d csr %x slot %d byte %d nat %02x%02x ref %02x%02x low %02x%02x\n",b?"DIFF":"NATREF",k,i,csr,j/64,j%64,o[0][j+1],o[0][j],o[1][j+1],o[1][j],o[2][j+1],o[2][j]);dn=1;if(b){dl=1;bad|=1;}}}}
return bad;}
