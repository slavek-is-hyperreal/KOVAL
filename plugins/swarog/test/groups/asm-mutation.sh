# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations 220-326 of group asm: swarog-as built from a changed copy of asm/. Those of the
# sequences must change the checksum of the results (which the control shows to be the known one,
# compared with the real instructions by the test group); the others must fail test_asm.py, the
# check of the machine code or the unwinder. Sourced by run-mutation.sh.
echo "== mutations 220-326: assembly"
asm_as=$(realpath "$(dirname "$PLUGIN")/swarog-as")
eval "$(sed -n '/^asm_build()/,/^}/p' "$HERE/groups/asm.sh")"
asm_sums() { # <swarog-as> <directory> [xmm]: both checksums, or why there are none
  local b
  for b in 64 32; do
    asm_build "$1" "$2-$b" $b ${3:-} > "$2.log" 2>&1 || { echo "build failed"; continue; }
    timeout 300 "$2-$b/run" x > "$2-$b/out" || echo "exit status $?"   # something left on the stack
    sed 's/.*checksum //' "$2-$b/out"
  done
}
asm_want=$(sed -n 's/^gpr .* //p' "$HERE/asm/checksum.txt")
asm_xwant=$(sed -n 's/^xmm .* //p' "$HERE/asm/checksum.txt")
if [ "$(asm_sums "$asm_as" "$WORK/asmctl")" = "$asm_want" ] && [ "$(asm_sums "$asm_as" "$WORK/asmxctl" xmm)" = "$asm_xwant" ]; then echo "control: the replacements give the known results (ok)"; else echo "control FAILED"; fail=1; fi
asm_behaves() { SWAROG_AS_BIN=$1 SWAROG_CC_FILE=${2:-} TMPDIR=$WORK python3 -I "$HERE/asm/test_asm.py" > "$WORK/asm-py.log" 2>&1; }
asm_code() { objdump -d --no-show-raw-insn "$1/r.o" > "$1/r.dis" && python3 -I "$HERE/asm/check_code.py" "$1/r.dis" "$1/cases.s" > "$WORK/asm-code.log" 2>&1; }
asm_unwinds() { SWAROG_LOWER_ALL=1 SWAROG_AS=/bin/false "$1" -o "$WORK/uw.o" "$HERE/asm/unwind.S" && $CLANG -O1 -o "$WORK/uw" "$HERE/asm/unwind.c" "$WORK/uw.o" && "$WORK/uw" > "$WORK/uw.log"; }
if asm_behaves "$asm_as" && asm_code "$WORK/asmctl-64" && asm_unwinds "$asm_as"; then echo "control: behaviour, machine code, unwinding (ok)"; else echo "control FAILED (behaviour)"; fail=1; fi

# asm_mutant <number> <sums|xsums|behaves|code|unwinds> <file> <python: old> <new>
asm_mutant() {
  local d=$WORK/asm$1 as
  mkdir -p "$d/src"; cp "$ROOT"/asm/* "$d/src/"
  if ! python3 -I -c 'import sys
p, a, b = sys.argv[1:]
s = open(p).read()
if s.count(a) != 1: sys.exit("found %d times: %s" % (s.count(a), a))
open(p, "w").write(s.replace(a, b))' "$d/src/$3" "$4" "$5"; then echo "MUTATION $1 does not apply"; fail=1; return; fi
  if ! cmake -S "$ROOT" -B "$d/build" -DLLVM_DIR="$("$LLVM_CONFIG" --cmakedir)" -DCMAKE_CXX_FLAGS=-O1 ${RUSTC:+-DSWAROG_HELPER_RUSTC="$RUSTC"} "-DSWAROG_ASM_DIR=$d/src" > "$d/build.log" 2>&1 ||
     ! cmake --build "$d/build" --target swarog-as >> "$d/build.log" 2>&1; then echo "mutant $1 build FAILED"; tail -5 "$d/build.log"; fail=1; return; fi
  as=$d/build/swarog-as
  case $2 in
    sums) [ "$(asm_sums "$as" "$d/run")" != "$asm_want" ] ;;
    xsums) [ "$(asm_sums "$as" "$d/run" xmm)" != "$asm_xwant" ] ;;
    behaves) ! asm_behaves "$as" "$d/src/swarog-cc" ;;
    code) asm_build "$as" "$d/run-64" 64 > /dev/null 2>&1; ! asm_code "$d/run-64" ;;
    unwinds) ! asm_unwinds "$as" ;;
  esac && echo "detected ($1)" || { echo "MUTATION NOT DETECTED ($1): $5"; fail=1; }
  rm -f "$as"
}
Q=Sequences.inc
# one or more per rule
asm_mutant 220 sums $Q 'S.Mnemonic == "shrx" ? "SHR" : "SAR"' 'S.Mnemonic == "shrx" ? "SAR" : "SHR"'
asm_mutant 221 sums $Q 'ri("ROR", W, T,' 'ri("ROL", W, T,'
asm_mutant 222 sums $Q 'put(sized("NOT", W, "r"), {r(T, W)});
    rr("AND", W, T, U);' 'put(sized("NOT", W, "r"), {r(U, W)});
    rr("AND", W, T, U);'
asm_mutant 223 sums $Q 'put("XOR32ri8", {r(Z, 32), imm(1)}); // carry' '// carry'
asm_mutant 224 sums $Q 'F == "blsmsk" ? "XOR" : "AND"' 'F == "blsmsk" ? "OR" : "AND"'
asm_mutant 225 sums $Q 'isZero(W, Z, T);
    rr("MOV", W, X, T);' 'zero(Z);
    rr("MOV", W, X, T);'
asm_mutant 226 sums $Q 'MCOperand::createReg(N.CLReg), imm(W - 1)}' 'MCOperand::createReg(N.CLReg), imm(W)}'
asm_mutant 227 sums $Q 'put("CMP32ri8", {r(CX, 32), imm(W - 1)});
    cmov(W, M, Zero, CondA);' ''
asm_mutant 228 sums $Q 'patchFlags(Q, CF | ZF | OF);' 'patchFlags(Q, CF | ZF);'
asm_mutant 229 sums $Q 'rr("CMP", 32, K, CX); // borrow' 'rr("CMP", 32, CX, K); // borrow'
asm_mutant 230 sums $Q 'cmov(W, M, K, CondA);' ''
asm_mutant 231 sums $Q 'W == 64 ? 127 : W == 32 ? 63 : 31' 'W == 64 ? 127 : 63'
asm_mutant 232 sums $Q 'isZero(V, Z, T);' 'zero(Z);'
asm_mutant 233 sums $Q 'cmov(V, X, K, CondE);' ''
asm_mutant 234 sums $Q 'constant(0x0f0f0f0f0f0f0f0f);' 'constant(0x0f0f0f0f0f0f0f07);'
asm_mutant 235 sums $Q 'patchFlags(Q, CF | PF | AF | ZF | SF | OF);' 'patchFlags(Q, ZF);'
asm_mutant 236 sums $Q 'ri("SHR", 32, T, 16, "ri");' ''
asm_mutant 237 sums $Q 'rr("MOV", W, Dst2, AX);
    result(T);' 'result(T);
    rr("MOV", W, Dst2, AX);'
asm_mutant 238 sums $Q 'imm(O ? 11 : 0)}' 'imm(0)}'
asm_mutant 239 sums $Q 'patchFlags(Q, O ? OF : CF);' 'patchFlags(Q, OF | CF);'
asm_mutant 240 sums $Q 'rr("SBB", W, M, M); // all ones' 'rr("ADC", W, M, M); // all ones'
asm_mutant 241 sums $Q 'ri("RCR", W, R, 1, "ri");' 'ri("SHR", W, R, 1, "ri");'
asm_mutant 242 sums $Q '{imm(W)}})); // above' '{imm(W - 1)}})); // above'
# the frame: red zone, stack pointer, saved registers, flags, addresses
asm_mutant 243 sums $Q '(C.Is64 ? 128 : 0)' '(C.Is64 ? 64 : 0)'
asm_mutant 244 sums $Q 'M[3] = imm(M[3].getImm() + Depth);
      else
        M[3] = MCOperand::createExpr(MCBinaryExpr::createAdd(
            M[3]' 'M[3] = imm(M[3].getImm());
      else
        M[3] = MCOperand::createExpr(MCBinaryExpr::createAdd(
            M[3]'
asm_mutant 245 sums $Q 'cat({{r(To, ptr())}, stack(Depth)})' 'cat({{r(To, ptr())}, stack(0)})'
asm_mutant 246 sums $Q 'put(sized("MOV", ptr(), "rm"), cat({{r(R, ptr())}, stack(K * W)}));' 'if (K != 1) put(sized("MOV", ptr(), "rm"), cat({{r(R, ptr())}, stack(K * W)}));'
asm_mutant 247 sums $Q 'Pass < (Early ? 1 : 2)' 'Pass < 2 && (Pass == 1 || !Early)'
asm_mutant 248 code $Q 'read(W, T, A);
    ri("ROR"' 'read(W, T, A);
    read(W, T, A);
    ri("ROR"'
asm_mutant 249 unwinds Rewrite.h 'MCELFStreamer::emitCFIAdjustCfaOffset(Bytes, At);' ';'
asm_mutant 256 sums $Q 'wipe(K * W);' ';'
asm_mutant 260 sums $Q 'wipe(-int64_t(W)); // the flags' '// the flags'
asm_mutant 261 sums $Q 'if (Captured)
    wipe(-int64_t(W));' ''
# the decisions
asm_mutant 250 behaves $Q 'Dst == SP || Dst2 == SP' 'Dst2 == SP'
asm_mutant 251 behaves Rewrite.h 'if (H.Pred == Data)' 'if (false)'
asm_mutant 252 behaves Rewrite.h 'Leaves |= To < 0 || To > int64_t(B.size());' '(void)To;'
asm_mutant 253 behaves Rewrite.h '(T.K != 0 && (code(S)' '(false && (code(S)'
asm_mutant 254 behaves Rewrite.h 'if (((ComputedJump || ComputedCall) && Known) || (Unproven && Named))' 'if (false)'
asm_mutant 255 behaves Rewrite.h 'else if (Sec->getFlags() & ELF::SHF_WRITE)' 'else if (false)'
asm_mutant 257 behaves swarog-as.cpp 'if (!Again.Mismatch.empty())' 'if (false)'
asm_mutant 258 behaves Rewrite.h 'hasUnfinishedDwarfFrameInfo() && cfa().Raw)' 'false)'
asm_mutant 259 behaves swarog-as.cpp 'A.insert(A.end(), argv + 1, argv + argc);' 'A.insert(A.end(), argv + 2, argv + argc);'
asm_mutant 262 behaves Rewrite.h 'Hash = (Hash ^ V) * 0x9e3779b97f4a7c15ull, Hash ^= Hash >> 29;' '(void)V;'
asm_mutant 263 behaves Rewrite.h 'if (T.Odd || T.Syms.size() != 1 || T.Syms[0].second != 1)' 'if (false)'
asm_mutant 264 behaves Rewrite.h '(type(S) != ELF::STT_OBJECT && isGlobal(S))' 'false'
asm_mutant 265 behaves Rewrite.h '(H.Pending.empty() || !H.Aligned)' 'H.Pending.empty()'
asm_mutant 266 behaves Returns.inc 'const bool Own = P.Off == 0 &&' 'const bool Own = true ||'
asm_mutant 267 behaves Returns.inc 'if (Report)
        refuseFile(Why, X.Loc);' ''
asm_mutant 268 behaves Rewrite.h 'mix(Tag), mix(V);
    use(V, SMLoc(), Use::Data);' 'mix(Tag), mix(V);'
asm_mutant 269 behaves Rewrite.h 'if (Subsections())' 'if (false)'
asm_mutant 270 behaves Rewrite.h 'M != MemorySites.end() &&' 'false && M != MemorySites.end() &&'
asm_mutant 271 behaves $Q 'if (is_contained(Taken, FrameReg) && FrameReg != NoGPR)' 'if (false)'
asm_mutant 272 behaves $Q 'if (Described)
    for (int64_t Of' 'if (false)
    for (int64_t Of'
asm_mutant 273 behaves $Q ' && !is_contained(cfa().Ruled, Own))' ')'
asm_mutant 274 behaves Rewrite.h 'getFlags() & ELF::SHF_WRITE)) {
        ComputedJump = true;' 'getFlags() & ELF::SHF_WRITE)) {'
asm_mutant 275 behaves Rewrite.h 'W.mix(uint64_t(W.Sections.try_emplace(S, W.Sections.size()).first->second)), W.mix(S->getName());' ';'
asm_mutant 276 behaves swarog-cc '"$clang" "-B$dir/../as/"' '"$clang"'
asm_mutant 277 behaves swarog-cc 'fail "a report was lost"' ':'
asm_mutant 278 behaves swarog-cc 'stdin=1 ;; *)' ';; *)'
asm_mutant 279 behaves swarog-as.cpp 'install_bad_alloc_error_handler([](void *, const char *, bool) { _exit(NoMemory); });' ''
X=Xmm.inc # at least one per sequence
asm_mutant 280 xsums $X 'Mn == "movshdup" ? 0xf5 : 0xa0' 'Mn == "movshdup" ? 0xa0 : 0xf5'
asm_mutant 281 xsums $X 'vi(Z == 16 ? "PSRLW" : Z == 32 ? "PSRLD" : "PSRLQ", D, Z - A);' ';'
asm_mutant 282 xsums $X 'v("PUNPCKLDQ", D, T(0));' 'v("PUNPCKLDQ", D, D);'
asm_mutant 283 xsums $X 'low(A1); // 0 - 0 is -0 when rounding down' '// 0 - 0'
asm_mutant 284 xsums $X 'put("SHUFPSrri", {x(H), x(B), imm(0xdd)});' 'put("SHUFPSrri", {x(H), x(B), imm(0x88)});'
asm_mutant 285 xsums $X 'vi("PSLLD", R, 16), vi("PSRAD", R, 16);' 'vi("PSLLD", R, 16), vi("PSRLD", R, 16);'
asm_mutant 286 xsums $X 'put("MOV32ri", {r(CX, 32), imm(16)});' 'put("MOV32ri", {r(CX, 32), imm(15)});'
asm_mutant 287 xsums $X 'vi("PSLLW", B, 8), vi("PSRAW", B, 8);' 'vi("PSLLW", B, 8), vi("PSRLW", B, 8);'
asm_mutant 288 xsums $X 'v("PSUBW", Lo, One);' ''
asm_mutant 289 xsums $X 'v("PANDN", M, D);
    copy(D, M);
  } else if (F == "pabs")' 'copy(M, D);
    copy(D, M);
  } else if (F == "pabs")'
asm_mutant 290 xsums $X 'Mn == "pabsb" ? "PMINUB" : "PMAXSW"' 'Mn == "pabsb" ? "PMAXUB" : "PMAXSW"'
asm_mutant 291 xsums $X 'std::min(Imm - 16, 16u)' '(Imm - 16) & 15'
asm_mutant 292 xsums $X '(3u << 2 * J)' '(1u << 2 * J)'
asm_mutant 293 xsums $X 'if (Mn == "blendvpd")' 'if (Mn == "")'
asm_mutant 294 xsums $X 'v("POR", A, Over); // above' '// above'
asm_mutant 295 xsums $X 'shuf(T(0), D, 0xb1);' 'shuf(T(0), D, 0xe4);'
asm_mutant 296 xsums $X 'v("PSUBQ", L, D); // its' 'v("PSUBD", L, D); // its'
asm_mutant 297 xsums $X 'v("PXOR", X, M), v("PXOR", Y, M);' ';'
asm_mutant 298 xsums $X 'v("PSUBQ", D, A1);' ''
asm_mutant 299 xsums $X 'shuf(A1, A1, 8);' 'shuf(A1, A1, 13);'
asm_mutant 300 xsums $X 'ri("SHL", 32, Z, 6, "ri");' 'ri("SHL", 32, Z, 7, "ri");'
asm_mutant 301 xsums $X 'slot(16 + 4 * (Imm >> 6))' 'slot(16)'
asm_mutant 302 xsums $X 'slot(4 * (Imm & 3)), {r(G, 32)}' 'slot(4 * (Imm & 1)), {r(G, 32)}'
asm_mutant 303 xsums $X 'slot(2 * (Imm & 7))' 'slot(2 * (Imm & 3))'
asm_mutant 304 xsums $X '(Imm & 3) << 13' '(Imm & 1) << 13'
asm_mutant 305 xsums $X 'imm(Imm & 8 ? 0x01 : 0x21)' 'imm(0x21)'
asm_mutant 306 xsums $X 'v("POR", Y, S1);
    v("PAND", Y, M);' 'v("PAND", Y, M);'
asm_mutant 307 xsums $X 'v(("MUL" + Sfx).str(), M, Big);' ''
asm_mutant 308 xsums $X '(2 * J + 1) << 16 | 2 * J' '(7 - 2 * J) << 16 | (6 - 2 * J)'
asm_mutant 309 xsums $X 'vi("PSRLDQ", B, 4 * (Imm & 3));' 'vi("PSRLDQ", B, 4 * (Imm & 1));'
asm_mutant 310 xsums $X '0x82f63b78' '0xedb88320'
asm_mutant 311 xsums $X 'for (int64_t O = 0; O < Frame - (C.Is64 ? 128 : 0); O += W)' 'for (int64_t O = W; O < Frame - (C.Is64 ? 128 : 0); O += W)'
asm_mutant 312 xsums $X 'vi("PSLLDQ", B, Pd ? 8 : 12);
      vi("PSRLDQ", B, Pd ? 8 : 12);' ';'
asm_mutant 313 behaves $X 'Aligned ? "MOVDQArm" : "MOVDQUrm"' '"MOVDQUrm"'
asm_mutant 314 behaves $X 'if (!C.All && !C.Target.checkFeatures("+sse2"))' 'if (false)'
# return addresses (Returns.inc), .cfi_register, other encodings, ways to name a file
R=Returns.inc
asm_mutant 315 behaves $R 'S.Overwritten = From != Val::Entry; // put back where it was' '// put back'
asm_mutant 316 behaves $R 'if (G == NoGPR && (Use.Read || Use.Adjusted))
      Out.push_back(Use);' ''
asm_mutant 317 behaves $R 'return FromBack;
  // The linker' 'return true;
  // The linker'
asm_mutant 318 behaves $R 'S.Slots.push_back({S.R[SP].Base, S.R[SP].Off, int(Here)});' ''
asm_mutant 319 behaves $R 'Mask |= 1u << G, Changed = true;' 'Mask |= 0;'
asm_mutant 320 behaves $R '!(X.consume_front("__x86.get_pc_thunk.") || X.consume_front("__i686.get_pc_thunk."))' 'true'
asm_mutant 321 behaves $R 'S.R[SP].Off -= X.Off;' 'S.R[SP].Off += X.Off;'
asm_mutant 322 unwinds Rewrite.h 'rule(R), cfa().Moved.push_back({R, O});' 'rule(R);'
asm_mutant 323 behaves $X 'describe(x(P.X[K]), 16 * (P.Data + K));' ''
asm_mutant 324 behaves Rewrite.h ' || Low == "crc")' ')'
asm_mutant 325 behaves swarog-cc '|assembler|@"' '|assembler"'
asm_mutant 326 behaves Rewrite.h ' || (Unproven && Named))' ')'
