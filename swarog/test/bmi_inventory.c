// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog stage 3 inventory: one use of every intrinsic of bmiintrin.h, bmi2intrin.h,
// lzcntintrin.h, popcntintrin.h, tbmintrin.h, adxintrin.h and the BSWAP/MOVBE/bsf/bsr/rotate
// ones of immintrin.h/ia32intrin.h. Build with all the features on; run-tests.sh lists which
// of them remain llvm.x86.* calls and lowers the file for every rung.
#include <x86intrin.h>
#include <immintrin.h>
typedef unsigned int u32;
typedef unsigned long long u64;
/* BMI1 */
unsigned short i_tzcnt16(unsigned short a){return __tzcnt_u16(a);}
u32 i_tzcnt32(u32 a){return _tzcnt_u32(a);}
u32 i_mm_tzcnt32(u32 a){return _mm_tzcnt_32(a);}
u32 i_andn32(u32 a,u32 b){return _andn_u32(a,b);}
u32 i_bextr32(u32 a,u32 s,u32 l){return _bextr_u32(a,s,l);}
u32 i_bextr2_32(u32 a,u32 c){return _bextr2_u32(a,c);}
u32 i_blsi32(u32 a){return _blsi_u32(a);}
u32 i_blsmsk32(u32 a){return _blsmsk_u32(a);}
u32 i_blsr32(u32 a){return _blsr_u32(a);}
/* BMI2 */
u32 i_bzhi32(u32 a,u32 i){return _bzhi_u32(a,i);}
u32 i_pdep32(u32 a,u32 m){return _pdep_u32(a,m);}
u32 i_pext32(u32 a,u32 m){return _pext_u32(a,m);}
u32 i_mulx32(u32 a,u32 b,u32*h){return _mulx_u32(a,b,h);}
/* LZCNT / POPCNT */
unsigned short i_lzcnt16(unsigned short a){return __lzcnt16(a);}
u32 i_lzcnt32(u32 a){return __lzcnt32(a);}
u32 i_lzcnt_u32(u32 a){return _lzcnt_u32(a);}
int i_popcnt32(u32 a){return _mm_popcnt_u32(a);}
int i_popcnt32b(int a){return _popcnt32(a);}
/* TBM */
u32 i_bextri32(u32 a){return __bextri_u32(a,0x0804);}
u32 i_blcfill32(u32 a){return __blcfill_u32(a);}
u32 i_blci32(u32 a){return __blci_u32(a);}
u32 i_blcic32(u32 a){return __blcic_u32(a);}
u32 i_blcmsk32(u32 a){return __blcmsk_u32(a);}
u32 i_blcs32(u32 a){return __blcs_u32(a);}
u32 i_blsfill32(u32 a){return __blsfill_u32(a);}
u32 i_blsic32(u32 a){return __blsic_u32(a);}
u32 i_t1mskc32(u32 a){return __t1mskc_u32(a);}
u32 i_tzmsk32(u32 a){return __tzmsk_u32(a);}
/* ADX */
unsigned char i_addcarry32(unsigned char c,u32 a,u32 b,u32*o){return _addcarry_u32(c,a,b,o);}
unsigned char i_addcarryx32(unsigned char c,u32 a,u32 b,u32*o){return _addcarryx_u32(c,a,b,o);}
unsigned char i_subborrow32(unsigned char c,u32 a,u32 b,u32*o){return _subborrow_u32(c,a,b,o);}
/* bswap, movbe, bsf/bsr, rotates */
int i_bswap(int a){return _bswap(a);}
short i_loadbe16(void*p){return _loadbe_i16(p);}
int i_loadbe32(void*p){return _loadbe_i32(p);}
void i_storebe16(void*p,short v){_storebe_i16(p,v);}
void i_storebe32(void*p,int v){_storebe_i32(p,v);}
int i_bsf(int a){return __bsfd(a);}
int i_bsr(int a){return __bsrd(a);}
u32 i_rold(u32 a,int c){return __rold(a,c);}
#ifdef __x86_64__
u64 i_tzcnt64(u64 a){return _tzcnt_u64(a);}
u64 i_andn64(u64 a,u64 b){return _andn_u64(a,b);}
u64 i_bextr64(u64 a,u32 s,u32 l){return _bextr_u64(a,s,l);}
u64 i_bextr2_64(u64 a,u64 c){return _bextr2_u64(a,c);}
u64 i_blsi64(u64 a){return _blsi_u64(a);}
u64 i_blsmsk64(u64 a){return _blsmsk_u64(a);}
u64 i_blsr64(u64 a){return _blsr_u64(a);}
u64 i_bzhi64(u64 a,u32 i){return _bzhi_u64(a,i);}
u64 i_pdep64(u64 a,u64 m){return _pdep_u64(a,m);}
u64 i_pext64(u64 a,u64 m){return _pext_u64(a,m);}
u64 i_mulx64(u64 a,u64 b,u64*h){return _mulx_u64(a,b,h);}
u64 i_lzcnt64(u64 a){return __lzcnt64(a);}
u64 i_lzcnt_u64(u64 a){return _lzcnt_u64(a);}
long long i_popcnt64(u64 a){return _mm_popcnt_u64(a);}
long long i_popcnt64b(long long a){return _popcnt64(a);}
u64 i_bextri64(u64 a){return __bextri_u64(a,0x0804);}
u64 i_blcfill64(u64 a){return __blcfill_u64(a);}
u64 i_blci64(u64 a){return __blci_u64(a);}
u64 i_blcic64(u64 a){return __blcic_u64(a);}
u64 i_blcmsk64(u64 a){return __blcmsk_u64(a);}
u64 i_blcs64(u64 a){return __blcs_u64(a);}
u64 i_blsfill64(u64 a){return __blsfill_u64(a);}
u64 i_blsic64(u64 a){return __blsic_u64(a);}
u64 i_t1mskc64(u64 a){return __t1mskc_u64(a);}
u64 i_tzmsk64(u64 a){return __tzmsk_u64(a);}
unsigned char i_addcarry64(unsigned char c,u64 a,u64 b,u64*o){return _addcarry_u64(c,a,b,o);}
unsigned char i_addcarryx64(unsigned char c,u64 a,u64 b,u64*o){return _addcarryx_u64(c,a,b,o);}
unsigned char i_subborrow64(unsigned char c,u64 a,u64 b,u64*o){return _subborrow_u64(c,a,b,o);}
long long i_bswap64(long long a){return _bswap64(a);}
long long i_loadbe64(void*p){return _loadbe_i64(p);}
void i_storebe64(void*p,long long v){_storebe_i64(p,v);}
int i_bsfq(long long a){return __bsfq(a);}
int i_bsrq(long long a){return __bsrq(a);}
u64 i_rorq(u64 a,int c){return __rorq(a,c);}
#endif
