// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The replacements (docs/assembly.md). Every sequence has the same frame:
//
//   lea   -(128 + slots)(%rsp), %rsp     over the red zone (32-bit: no red zone)
//   mov   scratch, slot                  the registers it needs for itself
//   pushf                                the flags before the instruction
//   ... read the operands, compute, patch the saved flags, write the result ...
//   popf
//   mov   slot, scratch
//   mov   $0, every word used            it may have held a key; the instruction left none
//   lea   (128 + slots)(%rsp), %rsp
//
// so nothing changes but the destination and the flags the SDM defines. Flags it calls
// undefined keep their old value. A memory operand is read or written once, with its own
// size and segment, before any register it uses changes. The only branches are the
// counted loops of pdep and pext: no path and no address depends on the data.
namespace swarog_asm {

/// The source at operand From: one register, or the five operands of an address.
inline bool Rewriter::operands(const MCInst &I, unsigned From, Source &S) const {
  if (From >= I.getNumOperands())
    return false;
  if (From + 5 <= I.getNumOperands() && I.getOperand(From + 1).isImm() && I.getOperand(From).isReg() &&
      I.getOperand(From + 2).isReg() && I.getOperand(From + 4).isReg()) {
    S.Mem = true;
    S.M.append(I.begin() + From, I.begin() + From + 5);
    return true;
  }
  S.Reg = I.getOperand(From).isReg() ? N.gpr(I.getOperand(From).getReg()) : NoGPR;
  return S.Reg != NoGPR;
}

/// The registers of the caller whose value the unwinder takes from this register: itself, when the
/// caller expects it back and the file has not said where its value is, and those the file says
/// are kept in it (.cfi_register).
inline SmallVector<int64_t, 2> Rewriter::callersValues(MCOperand Reg) {
  SmallVector<int64_t, 2> Out;
  const int R = N.gpr(Reg.getReg());
  const int64_t Own = getContext().getRegisterInfo()->getDwarfRegNum(Reg.getReg(), true);
  if ((R == BX || R == BP || (R != NoGPR && (C.Is64 ? R >= 12 : R == SI || R == DI))) && !is_contained(cfa().Ruled, Own))
    Out.push_back(Own);
  for (auto [Of, In] : cfa().Moved)
    if (In == Own)
      Out.push_back(Of);
  return Out;
}
/// They are on the stack now, Off above the stack pointer.
inline void Rewriter::describe(MCOperand Reg, int64_t Off) {
  if (Described)
    for (int64_t Of : callersValues(Reg))
      MCELFStreamer::emitCFIRelOffset(Of, Off, At);
}

inline void Rewriter::begin(ArrayRef<int> Scratch, ArrayRef<int> Dst, bool ExtraSlot) {
  unsigned W = ptr() / 8;
  Saved.clear();
  int Slot = ExtraSlot ? 1 : 0;
  for (int R : Scratch)
    if (!is_contained(Dst, R))
      Saved.push_back({R, Slot++});
  Depth = 0;
  Captured = false;
  Frame = (C.Is64 ? 128 : 0) + int64_t(W) * Slot;
  put(sized("LEA", ptr(), "r"), cat({{r(SP, ptr())}, stack(-Frame)}));
  moved(Frame);
  Described = hasUnfinishedDwarfFrameInfo() && any_of(Saved, [&](auto &X) { return !callersValues(r(X.first, ptr())).empty(); });
  if (Described)
    MCELFStreamer::emitCFIRememberState(At);
  for (auto [R, K] : Saved) {
    put(sized("MOV", ptr(), "mr"), cat({stack(K * W), {r(R, ptr())}}));
    describe(r(R, ptr()), K * W);
  }
  put(C.Is64 ? "PUSHF64" : "PUSHF32", {});
  moved(W);
}

inline void Rewriter::leave() {
  unsigned W = ptr() / 8;
  if (Captured)
    wipe(-int64_t(W));
  put(C.Is64 ? "POPF64" : "POPF32", {});
  moved(-int64_t(W));
  for (auto [R, K] : Saved)
    put(sized("MOV", ptr(), "rm"), cat({{r(R, ptr())}, stack(K * W)}));
  if (Described) // at the depth where it was remembered
    MCELFStreamer::emitCFIRestoreState(At);
  wipe(-int64_t(W)); // the flags; a signal handler may have been there, that does no harm
  for (auto [R, K] : Saved)
    wipe(K * W);
  put(sized("LEA", ptr(), "r"), cat({{r(SP, ptr())}, stack(Frame)}));
  moved(-Frame);
}

/// To = the operand, zero-extended from Bits (8 only for registers).
inline void Rewriter::read(unsigned Bits, int To, const Source &S) {
  if (S.Mem) {
    Ops M = S.M;
    if (N.gpr(M[0].getReg()) == SP) { // the stack pointer has moved
      if (M[3].isImm())
        M[3] = imm(M[3].getImm() + Depth);
      else
        M[3] = MCOperand::createExpr(MCBinaryExpr::createAdd(
            M[3].getExpr(), MCConstantExpr::create(Depth, getContext()), getContext()));
    }
    put(Bits == 16 ? "MOVZX32rm16" : sized("MOV", Bits, "rm"), cat({{r(To, Bits == 16 ? 32 : Bits)}, M}));
    return;
  }
  if (S.Reg == SP) {
    put(sized("LEA", ptr(), "r"), cat({{r(To, ptr())}, stack(Depth)}));
    if (Bits == 16)
      put("MOVZX32rr16", {r(To, 32), r(To, 16)});
    else if (Bits != ptr())
      rr("MOV", 32, To, To); // clears the upper half
    return;
  }
  if (Bits == 16)
    put("MOVZX32rr16", {r(To, 32), r(S.Reg, 16)});
  else
    rr("MOV", Bits, To, S.Reg);
}

/// Replaces I (Dry: only says whether it can, and why not).
inline bool Rewriter::expand(const MCInst &I, const Site &S, bool Dry, std::string &Why) {
  const StringRef F = S.R->Function;
  unsigned W = 0;
  StringRef Form = S.Form;
  if (Form.consumeInteger(10, W) || (W != 16 && W != 32 && W != 64) ||
      !(Form == "rr" || Form == "rm" || Form == "mr" || Form == "ri" || Form == "mi")) {
    Why = "this form (" + S.Form + ") has no replacement";
    return false;
  }
  if (I.getNumOperands() < 2) {
    Why = "unexpected operands";
    return false;
  }
  const bool Store = Form == "mr";
  const bool Mulx = F == "mulx", Adx = F == "adcx" || F == "adox";

  // ---- operands ----
  int Dst = NoGPR, Dst2 = NoGPR;
  Source A, B;
  bool Ok;
  if (Store) { // movbe to memory
    Ok = operands(I, 0, A) && A.Mem && operands(I, 5, B) && !B.Mem;
  } else {
    Dst = I.getOperand(0).isReg() ? N.gpr(I.getOperand(0).getReg()) : NoGPR;
    Ok = Dst != NoGPR;
    if (Mulx) {
      Dst2 = I.getOperand(1).isReg() ? N.gpr(I.getOperand(1).getReg()) : NoGPR;
      Ok &= Dst2 != NoGPR && operands(I, 2, A);
    } else {
      Ok &= operands(I, 1, A);
      if (F == "rorx")
        Ok &= I.getOperand(I.getNumOperands() - 1).isImm();
      else if (F == "shift" || F == "bextr" || F == "bzhi" || F == "andn" || F == "pdep" || F == "pext" || Adx)
        Ok &= operands(I, A.Mem ? 6 : 2, B);
    }
  }
  if (!Ok) {
    Why = "a register it uses has no replacement here";
    return false;
  }
  if (Dst == SP || Dst2 == SP) {
    Why = "it writes the stack pointer";
    return false;
  }
  if (!C.Is64 && W == 64) {
    Why = "a 64-bit form in 32-bit code";
    return false;
  }

  // ---- registers for the sequence ----
  // Early ones hold operands while others are still to be read, so they must not
  // be a register of the instruction. Late ones may be (32-bit code has few): by
  // then the operands are read, and every one but the destination is restored.
  SmallVector<int, 8> Busy, Taken;
  for (int R : {Dst, Dst2, A.Reg, B.Reg})
    if (R != NoGPR)
      Busy.push_back(R);
  for (const Source *X : {&A, &B})
    if (X->Mem) {
      if (!X->M[3].isImm() && !X->M[3].isExpr()) {
        Why = "unexpected operands";
        return false;
      }
      if (X->M[3].isImm() && !isInt<31>(X->M[3].getImm())) {
        Why = "the displacement of its address is too large";
        return false;
      }
      for (unsigned K : {0u, 2u})
        if (int R = N.gpr(X->M[K].getReg()); R != NoGPR)
          Busy.push_back(R);
    }
  const bool CountInCX = F == "shift" || F == "bextr" || F == "bzhi";
  if (CountInCX)
    Taken.push_back(CX);
  if (Mulx)
    Taken.append({AX, DX});
  static const int Pool64[] = {AX, CX, DX, SI, DI, 8, 9, 10, 11, BX, 12, 13, 14, 15};
  static const int Pool32[] = {AX, CX, DX, SI, DI, BX, BP};
  ArrayRef<int> Pool = C.Is64 ? ArrayRef<int>(Pool64) : ArrayRef<int>(Pool32);
  // The register the unwinder computes the frame from is not used, only the stack pointer moves.
  int FrameReg = NoGPR;
  if (hasUnfinishedDwarfFrameInfo() && cfa().Reg != spDwarf())
    if (auto R = getContext().getRegisterInfo()->getLLVMRegNum(cfa().Reg, true))
      FrameReg = N.gpr(*R);
  bool Short = false;
  auto take = [&](bool Early) {
    for (int Pass = 0; Pass < (Early ? 1 : 2); ++Pass)
      for (int R : Pool)
        if (!is_contained(Taken, R) && (Pass == 1 || !is_contained(Busy, R)) && R != FrameReg &&
            !(W == 16 && (R == Dst))) {
          Taken.push_back(R);
          return R;
        }
    Short = true;
    return int(AX);
  };
  const bool TwoEarly = F == "andn" || F == "pdep" || F == "pext" || Adx;
  const int T = take(true), U = TwoEarly ? take(true) : NoGPR;
  // How many more each sequence uses.
  const unsigned Extra = StringSwitch<unsigned>(F)
                             .Case("bextr", 3).Case("bzhi", 4)
                             .Case("blsr", 3).Case("blsi", 3).Case("blsmsk", 3)
                             .Case("lzcnt", 4).Case("tzcnt", 4).Case("popcnt", 3)
                             .Case("pdep", 3).Case("pext", 3).Case("andn", 1).Case("adcx", 1).Case("adox", 1)
                             .Default(0);
  int L[4] = {};
  for (unsigned K = 0; K < Extra; ++K)
    L[K] = take(false);
  if (is_contained(Taken, FrameReg) && FrameReg != NoGPR) {
    Why = "the unwinder finds the frame by a register the replacement needs";
    return false;
  }
  if (FrameReg != NoGPR || (hasUnfinishedDwarfFrameInfo() && cfa().Reg != spDwarf()))
    for (int R : Taken)
      if (!callersValues(r(R, ptr())).empty()) {
        Why = "too few registers that the unwinder does not need";
        return false;
      }
  if (Short) {
    Why = "too few free registers";
    return false;
  }
  if (Dry)
    return true;

  const unsigned V = W == 16 ? 32 : W; // the width it is computed in
  SmallVector<int, 2> Dsts;
  if (Dst != NoGPR && W != 16)
    Dsts.push_back(Dst);
  if (Dst2 != NoGPR)
    Dsts.push_back(Dst2);
  begin(Taken, Dsts, F == "pdep" || F == "pext");
  auto result = [&](int R) { rr("MOV", W, Dst, R); };
  const unsigned Logic = CF | ZF | SF | OF;

  if (F == "shift") { // shlx, shrx, sarx: the count is taken modulo the width, as by shl
    read(W, T, A);
    read(32, CX, B);
    put((S.Mnemonic == "shlx" ? "SHL" : S.Mnemonic == "shrx" ? "SHR" : "SAR") + std::to_string(W) + "rCL", {r(T, W)});
    result(T);
  } else if (F == "rorx") {
    read(W, T, A);
    ri("ROR", W, T, I.getOperand(I.getNumOperands() - 1).getImm() & (W - 1), "ri");
    result(T);
  } else if (F == "andn") { // ~A & B
    read(W, T, A);
    read(W, U, B);
    put(sized("NOT", W, "r"), {r(T, W)});
    rr("AND", W, T, U);
    captureFlags(L[0]);
    put("AND32ri", {r(L[0], 32), imm(Logic)});
    patchFlags(L[0], Logic);
    result(T);
  } else if (F == "blsr" || F == "blsi" || F == "blsmsk") {
    const int X = L[0], Z = L[1], Q = L[2];
    read(W, T, A);
    isZero(W, Z, T);
    rr("MOV", W, X, T);
    if (F == "blsi") {
      put(sized("NEG", W, "r"), {r(X, W)});
      put("XOR32ri8", {r(Z, 32), imm(1)}); // carry: the source is not zero
    } else {
      ri("ADD", W, X, -1, "ri8");
    }
    rr(F == "blsmsk" ? "XOR" : "AND", W, X, T);
    captureFlags(Q);
    put("AND32ri", {r(Q, 32), imm(ZF | SF)});
    rr("OR", 32, Q, Z);
    patchFlags(Q, Logic);
    result(X);
  } else if (F == "bextr") { // B: start in bits 0-7, length in bits 8-15
    const int Zero = L[0], M = L[1], Q = L[2];
    read(W, T, A);
    read(32, CX, B);
    zero(Zero);
    put(sized("SHR", W, "rCL"), {r(T, W)});
    put("CMP8ri", {MCOperand::createReg(N.CLReg), imm(W - 1)});
    cmov(W, T, Zero, CondA);
    put("MOVZX32rr8", {r(CX, 32), MCOperand::createReg(N.CHReg)});
    ones(W, M);
    put(sized("SHL", W, "rCL"), {r(M, W)});
    put("CMP32ri8", {r(CX, 32), imm(W - 1)});
    cmov(W, M, Zero, CondA);
    put(sized("NOT", W, "r"), {r(M, W)});
    rr("AND", W, T, M);
    captureFlags(Q);
    put("AND32ri", {r(Q, 32), imm(CF | ZF | OF)});
    patchFlags(Q, CF | ZF | OF);
    result(T);
  } else if (F == "bzhi") { // B: index in bits 0-7
    const int K = L[0], M = L[1], Over = L[2], Q = L[3];
    read(W, T, A);
    read(32, CX, B);
    put("MOVZX32rr8", {r(CX, 32), MCOperand::createReg(N.CLReg)});
    ones(W, M);
    put(sized("SHL", W, "rCL"), {r(M, W)});
    zero(Over);
    zero(K);
    put("CMP32ri8", {r(CX, 32), imm(W - 1)});
    cmov(W, M, K, CondA);
    put("MOV32ri", {r(K, 32), imm(W - 1)});
    rr("CMP", 32, K, CX); // borrow: the index is above the last bit
    put("ADC32ri8", {r(Over, 32), imm(0)});
    put(sized("NOT", W, "r"), {r(M, W)});
    rr("AND", W, T, M);
    captureFlags(Q);
    put("AND32ri", {r(Q, 32), imm(ZF | SF)});
    rr("OR", 32, Q, Over);
    patchFlags(Q, Logic);
    result(T);
  } else if (F == "lzcnt" || F == "tzcnt") {
    const int X = L[0], Z = L[1], K = L[2], Q = L[3];
    const bool Lead = F == "lzcnt";
    read(W, T, A);
    isZero(V, Z, T);
    // bsr and bsf leave the destination undefined for 0: the cmov replaces it.
    put("MOV32ri", {r(K, 32), imm(Lead ? (W == 64 ? 127 : W == 32 ? 63 : 31) : W)});
    rr(Lead ? "BSR" : "BSF", V, X, T);
    cmov(V, X, K, CondE);
    if (Lead)
      put("XOR32ri8", {r(X, 32), imm(W - 1)});
    else
      rr("TEST", 32, X, X);
    captureFlags(Q);
    put("AND32ri", {r(Q, 32), imm(ZF)});
    rr("OR", 32, Q, Z);
    patchFlags(Q, CF | ZF);
    result(X);
  } else if (F == "popcnt") {
    const int X = L[0], K = L[1], Q = L[2];
    auto constant = [&](uint64_t P) { put(V == 64 ? "MOV64ri" : "MOV32ri", {r(K, V), imm(V == 64 ? P : P & 0xffffffff)}); };
    read(W, T, A);
    rr("MOV", V, X, T);
    ri("SHR", V, X, 1, "ri");
    constant(0x5555555555555555);
    rr("AND", V, X, K);
    rr("SUB", V, T, X);
    constant(0x3333333333333333);
    rr("MOV", V, X, T);
    rr("AND", V, T, K);
    ri("SHR", V, X, 2, "ri");
    rr("AND", V, X, K);
    rr("ADD", V, T, X);
    rr("MOV", V, X, T);
    ri("SHR", V, X, 4, "ri");
    rr("ADD", V, T, X);
    constant(0x0f0f0f0f0f0f0f0f);
    rr("AND", V, T, K);
    constant(0x0101010101010101);
    rr("IMUL", V, T, K);
    ri("SHR", V, T, V - 8, "ri");
    rr("TEST", 32, T, T);
    captureFlags(Q);
    put("AND32ri", {r(Q, 32), imm(ZF)});
    patchFlags(Q, CF | PF | AF | ZF | SF | OF);
    result(T);
  } else if (F == "movbe") {
    read(W, T, Store ? B : A);
    put(sized("BSWAP", V, "r"), {r(T, V)});
    if (W == 16)
      ri("SHR", 32, T, 16, "ri");
    if (Store) {
      Ops M = A.M;
      if (N.gpr(M[0].getReg()) == SP) {
        if (M[3].isImm())
          M[3] = imm(M[3].getImm() + Depth);
        else
          M[3] = MCOperand::createExpr(MCBinaryExpr::createAdd(
              M[3].getExpr(), MCConstantExpr::create(Depth, getContext()), getContext()));
      }
      put(sized("MOV", W, "mr"), cat({M, {r(T, W)}}));
    } else {
      result(T);
    }
  } else if (Mulx) { // Dst: high half, Dst2: low half; the high half wins when they are equal
    read(W, T, A);
    rr("MOV", W, AX, DX);
    put(sized("MUL", W, "r"), {r(T, W)});
    rr("MOV", W, T, DX);
    rr("MOV", W, Dst2, AX);
    result(T);
  } else if (Adx) { // like adc, with one flag as carry in and out
    const int Q = L[0];
    const bool O = F == "adox";
    read(W, T, A);
    read(W, U, B);
    put("MOV32rm", cat({{r(Q, 32)}, stack(0)}));
    put("BT32ri8", {r(Q, 32), imm(O ? 11 : 0)});
    rr("ADC", W, T, U);
    zero(Q);
    put("ADC32ri8", {r(Q, 32), imm(0)});
    if (O)
      ri("SHL", 32, Q, 11, "ri");
    patchFlags(Q, O ? OF : CF);
    result(T);
  } else { // pdep, pext: A the value, B the mask; always W turns
    const int R = L[0], M = L[1], X = L[2];
    const unsigned P = ptr() / 8;
    read(W, T, A);
    read(W, U, B);
    zero(R);
    put("MOV32mi", cat({stack(P), {imm(W)}})); // above the saved flags
    MCSymbol *Top = getContext().createTempSymbol("swarog_loop");
    MCELFStreamer::emitLabel(Top);
    if (F == "pext") { // from the highest bit: append the bits the mask names
      rr("ADD", W, U, U);
      rr("SBB", W, M, M); // all ones when the mask has the bit
      rr("ADD", W, T, T);
      rr("MOV", W, X, R);
      rr("ADC", W, X, X);
      rr("XOR", W, X, R);
      rr("AND", W, X, M);
      rr("XOR", W, R, X);
    } else { // from the lowest bit: hand out the bits of the value
      ri("SHR", W, U, 1, "ri");
      rr("SBB", W, M, M);
      rr("MOV", W, X, T);
      rr("AND", W, X, M);
      ri("SHR", W, X, 1, "ri");
      ri("RCR", W, R, 1, "ri");
      rr("MOV", W, X, T);
      ri("SHR", W, X, 1, "ri");
      rr("XOR", W, X, T);
      rr("AND", W, X, M);
      rr("XOR", W, T, X);
    }
    put("SUB32mi8", cat({stack(P), {imm(1)}}));
    put("JCC_1", {MCOperand::createExpr(MCSymbolRefExpr::create(Top, getContext())), imm(CondNE)});
    result(R);
  }
  leave();
  return true;
}
} // namespace swarog_asm
