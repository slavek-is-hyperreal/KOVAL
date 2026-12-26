// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SSE3, SSSE3, SSE4.1 and SSE4.2 on xmm registers, made of SSE2 (docs/assembly.md).
//
// The result is computed in the destination itself; a source that is needed after it changed
// is copied first, and memory is read before anything changes, with the size and the
// alignment check it had. What needs no register of its own has no frame. The others save
// their registers below the red zone and overwrite them there at the end, as in
// Sequences.inc; the flags are saved only where a sequence changes them.
namespace swarog_asm {

/// The operands in the order of the instruction, without the repeated destination.
inline bool Rewriter::xmmOperands(const MCInst &I, SmallVectorImpl<XOperand> &Out) const {
  const MCInstrDesc &D = N.MII.get(I.getOpcode());
  for (unsigned K = 0; K < I.getNumOperands(); ++K) {
    if (K < D.getNumOperands() && D.getOperandConstraint(K, MCOI::TIED_TO) >= 0)
      continue;
    const MCOperand &O = I.getOperand(K);
    XOperand X;
    if (K + 5 <= I.getNumOperands() && O.isReg() && I.getOperand(K + 1).isImm() && I.getOperand(K + 2).isReg() &&
        (I.getOperand(K + 3).isImm() || I.getOperand(K + 3).isExpr()) && I.getOperand(K + 4).isReg()) {
      X.Kind = XOperand::Mem;
      X.M.append(I.begin() + K, I.begin() + K + 5);
      K += 4;
    } else if (O.isImm()) {
      X.Kind = XOperand::Imm;
      X.Value = O.getImm() & 0xff;
    } else if (O.isReg() && N.xmm(O.getReg()) >= 0) {
      X.Kind = XOperand::Xmm;
      X.Reg = N.xmm(O.getReg());
    } else if (O.isReg() && N.gpr(O.getReg()) != NoGPR) {
      X.Kind = XOperand::Gpr;
      X.Reg = N.gpr(O.getReg());
    } else if (O.isReg() && N.isByte(O.getReg())) {
      X.Kind = XOperand::Byte;
      X.Reg = O.getReg();
    } else {
      return false;
    }
    Out.push_back(std::move(X));
  }
  return !Out.empty();
}

inline void Rewriter::xBegin(const XPlan &P) {
  const unsigned W = ptr() / 8;
  XP = P;
  Depth = 0;
  Captured = false;
  Frame = 16 * (P.X.size() + P.Data) + W * P.G.size();
  if (!Frame && !P.Flags)
    return;
  Frame += C.Is64 ? 128 : 0;
  put(sized("LEA", ptr(), "r"), cat({{r(SP, ptr())}, stack(-Frame)}));
  moved(Frame);
  Described = hasUnfinishedDwarfFrameInfo() && (any_of(P.G, [&](int R) { return !callersValues(r(R, ptr())).empty(); }) ||
                                                any_of(P.X, [&](int R) { return !callersValues(x(R)).empty(); }));
  if (Described)
    MCELFStreamer::emitCFIRememberState(At);
  for (unsigned K = 0; K < P.X.size(); ++K) {
    put("MOVUPSmr", cat({stack(16 * (P.Data + K)), {x(P.X[K])}}));
    describe(x(P.X[K]), 16 * (P.Data + K));
  }
  for (unsigned K = 0; K < P.G.size(); ++K) {
    const int64_t O = 16 * (P.Data + P.X.size()) + K * W;
    put(sized("MOV", ptr(), "mr"), cat({stack(O), {r(P.G[K], ptr())}}));
    describe(r(P.G[K], ptr()), O);
  }
  if (P.Flags) {
    put(C.Is64 ? "PUSHF64" : "PUSHF32", {});
    moved(W);
  }
}

inline void Rewriter::xEnd() {
  const unsigned W = ptr() / 8;
  if (!Frame && !XP.Flags)
    return;
  if (XP.Flags) {
    if (Captured)
      wipe(-int64_t(W));
    put(C.Is64 ? "POPF64" : "POPF32", {});
    moved(-int64_t(W));
    wipe(-int64_t(W));
  }
  for (unsigned K = 0; K < XP.X.size(); ++K)
    put("MOVUPSrm", cat({{x(XP.X[K])}, stack(16 * (XP.Data + K))}));
  for (unsigned K = 0; K < XP.G.size(); ++K)
    put(sized("MOV", ptr(), "rm"), cat({{r(XP.G[K], ptr())}, stack(16 * (XP.Data + XP.X.size()) + K * W)}));
  if (Described)
    MCELFStreamer::emitCFIRestoreState(At);
  for (int64_t O = 0; O < Frame - (C.Is64 ? 128 : 0); O += W)
    wipe(O);
  put(sized("LEA", ptr(), "r"), cat({{r(SP, ptr())}, stack(Frame)}));
  moved(-Frame);
}

/// Dry: only says whether it can.
inline bool Rewriter::expandXmm(const MCInst &I, const Site &S, bool Dry, std::string &Why) {
  const StringRef F = S.R->Function, Mn = S.Mnemonic;
  SmallVector<XOperand, 4> O;
  if (N.MII.getName(I.getOpcode()).ends_with("_EVEX") || !xmmOperands(I, O)) {
    Why = "this form has no replacement";
    return false;
  }
  if (!C.All && !C.Target.checkFeatures("+sse2")) {
    Why = "the target has no SSE2 to build it from";
    return false;
  }
  using K = XOperand;
  auto kind = [&](unsigned J, std::initializer_list<int> L) { return J < O.size() && is_contained(L, int(O[J].Kind)); };
  const bool Extract = F == "pextr", Crc = F == "crc32", Pinsr = F == "pinsr";
  const bool HasImm = O.back().Kind == K::Imm;
  const unsigned Imm = HasImm ? O.back().Value : 0;
  if (HasImm)
    O.pop_back();
  bool Ok = O.size() == 2;
  if (Extract)
    Ok &= kind(0, {K::Gpr, K::Mem}) && kind(1, {K::Xmm});
  else if (Crc)
    Ok &= kind(0, {K::Gpr}) && kind(1, {K::Gpr, K::Byte, K::Mem});
  else if (Pinsr)
    Ok &= kind(0, {K::Xmm}) && kind(1, {K::Gpr, K::Mem});
  else
    Ok &= kind(0, {K::Xmm}) && kind(1, {K::Xmm, K::Mem});
  if (!Ok) {
    Why = "this form has no replacement";
    return false;
  }
  if (Extract || Crc)
    if (O[0].Kind == K::Gpr && O[0].Reg == SP) {
      Why = "it writes the stack pointer";
      return false;
    }
  const XOperand &Dst = O[0], &Src = O[1];
  if (Src.Kind == K::Byte && N.byteOf(Src.Reg) == SP) {
    Why = "a register it uses has no replacement here";
    return false;
  }
  const bool FromMem = Src.Kind == K::Mem;
  const int D = Dst.Kind == K::Xmm ? Dst.Reg : -1;
  const bool Same = Src.Kind == K::Xmm && Src.Reg == D;

  // ---- registers and frame ----
  // Copy: the source has to survive the destination, or changes itself.
  // T: xmm registers of its own, beside a copy of the source.
  struct Needs { bool Copy; unsigned T, G, Data; bool Flags; };
  auto need = [&]() -> Needs {
    if (F == "move" || F == "pmovzx") return {false, 0, unsigned(Mn.ends_with("bq") && FromMem), 0, false};
    if (F == "pmovsx") return {false, Mn.ends_with("q"), unsigned(Mn.ends_with("bq") && FromMem), 0, false};
    if (F == "addsub") return {true, 2, 0, 0, false};
    if (F == "hop") return {false, 1, 0, 0, false};
    if (F == "hopw") return {true, 2, 0, 0, false};
    if (F == "pshufb") return {true, 5, 1, 0, false};
    if (F == "pmaddubsw") return {true, 2, 0, 0, false};
    if (F == "pmulhrsw" || F == "pmuldq" || F == "pmulld" || F == "pcmpgtq") return {false, 2, 0, 0, false};
    if (F == "psign") return {Same, 1, 0, 0, false};
    if (F == "pabs") return {Same || FromMem, Mn == "pabsd", 0, 0, false};
    if (F == "palignr") return {Imm < 16, 0, 0, 0, false};
    if (F == "blend") return {true, 1, 0, 1, false};
    if (F == "blendv") return {true, 1, 0, 0, false};
    if (F == "packusdw") return {true, 3, 0, 0, false};
    if (F == "pcmpeqq") return {false, 1, 0, 0, false};
    if (F == "pminmax") return {false, unsigned(Same ? 0 : Mn.ends_with("ud") ? 3 : Mn == "pmaxuw" ? 0 : 1), 0, 0, false};
    if (F == "ptest") return {false, 2, 2, 0, true};
    if (F == "insertps") return {false, 0, 1, unsigned(FromMem ? 1 : 2), false};
    if (Pinsr) return {false, 0, 1, 1, false};
    if (Extract) return {false, 0, unsigned(Dst.Kind == K::Mem), 1, false};
    if (F == "round") return {true, 4, 1, 1, true};
    if (F == "phminposuw") return {false, 4, 0, 1, false};
    if (F == "mpsadbw") return {true, 4, 0, 0, false};
    return {false, 0, 2, 1, true}; // crc32
  }();
  // A source in memory that is read more than once, or after a change, is loaded.
  const bool Unary = F == "move" || F == "pmovzx" || F == "pmovsx";
  const bool Load = !Unary && !Crc && !Pinsr && F != "insertps" && (need.Copy || FromMem) && !Extract;
  SmallVector<int, 8> BusyX, BusyG;
  for (const XOperand &A : O) {
    if (A.Kind == K::Xmm)
      BusyX.push_back(A.Reg);
    if (A.Kind == K::Gpr)
      BusyG.push_back(A.Reg);
    if (A.Kind == K::Byte)
      BusyG.push_back(N.byteOf(A.Reg));
    if (A.Kind == K::Mem) {
      if (A.M[3].isImm() && !isInt<31>(A.M[3].getImm())) {
        Why = "the displacement of its address is too large";
        return false;
      }
      for (unsigned J : {0u, 2u})
        if (int R = N.gpr(A.M[J].getReg()); R != NoGPR)
          BusyG.push_back(R);
    }
  }
  if (F == "blendv")
    BusyX.push_back(0); // the implicit mask
  int FrameReg = NoGPR;
  if (hasUnfinishedDwarfFrameInfo() && cfa().Reg != spDwarf())
    if (auto R = getContext().getRegisterInfo()->getLLVMRegNum(cfa().Reg, true))
      FrameReg = N.gpr(*R);
  XPlan P;
  P.Data = need.Data;
  P.Flags = need.Flags;
  for (int R = 0; R < (C.Is64 ? 16 : 8) && P.X.size() < need.T + Load; ++R)
    if (!is_contained(BusyX, R))
      P.X.push_back(R);
  // Four of them have a byte register in 32-bit code. The loop of pshufb counts in rcx.
  static const int Pool[] = {AX, CX, DX, BX, SI, DI};
  if (F == "pshufb") {
    if (FrameReg == CX) {
      Why = "too few free registers";
      return false;
    }
    P.G.push_back(CX); // its source is read before rcx changes
  } else {
    for (int R : Pool)
      if (P.G.size() < need.G && !is_contained(BusyG, R) && R != FrameReg)
        P.G.push_back(R);
  }
  if (hasUnfinishedDwarfFrameInfo() && cfa().Reg != spDwarf())
    if (any_of(P.G, [&](int R) { return !callersValues(r(R, ptr())).empty(); }) ||
        any_of(P.X, [&](int R) { return !callersValues(x(R)).empty(); })) {
      Why = "too few registers that the unwinder does not need";
      return false;
    }
  if (P.X.size() < need.T + Load || P.G.size() < need.G || (Mn.ends_with("b") && Pinsr && P.G[0] > BX) ||
      (Mn == "pextrb" && need.G && P.G[0] > BX)) {
    Why = "too few free registers";
    return false;
  }
  if (Dry) {
    XP = P;
    return true;
  }

  // ---- the parts ----
  xBegin(P);
  auto v = [&](StringRef Name, int A, int B) { put((Name + "rr").str(), {x(A), x(B)}); };
  auto vi = [&](StringRef Name, int A, unsigned V) { put((Name + "ri").str(), {x(A), imm(V)}); };
  auto shuf = [&](int A, int B, unsigned V) { put("PSHUFDri", {x(A), x(B), imm(V)}); };
  auto copy = [&](int A, int B) { if (A != B) v("MOVDQA", A, B); };
  auto ones = [&](int A) { v("PCMPEQD", A, A); };
  auto zeros = [&](int A) { v("PXOR", A, A); };
  // An offset in the data part of the frame.
  auto slot = [&](int64_t Off) { return stack(Off + (XP.Flags ? ptr() / 8 : 0)); };
  auto mem = [&](const XOperand &A) {
    Ops M = A.M;
    if (N.gpr(M[0].getReg()) == SP) {
      if (M[3].isImm())
        M[3] = imm(M[3].getImm() + Depth);
      else
        M[3] = MCOperand::createExpr(MCBinaryExpr::createAdd(
            M[3].getExpr(), MCConstantExpr::create(Depth, getContext()), getContext()));
    }
    return M;
  };
  /// Reads the source once: Bytes of it, 16 with the alignment the instruction asks for.
  auto load = [&](int To, unsigned Bytes, bool Aligned = true) {
    if (!FromMem)
      return copy(To, Src.Reg);
    if (Bytes == 2) {
      put("MOVZX32rm16", cat({{r(P.G[0], 32)}, mem(Src)}));
      put("MOVDI2PDIrr", {x(To), r(P.G[0], 32)});
      return;
    }
    put(Bytes == 4 ? "MOVDI2PDIrm" : Bytes == 8 ? "MOVQI2PQIrm" : Aligned ? "MOVDQArm" : "MOVDQUrm", cat({{x(To)}, mem(Src)}));
  };
  auto T = [&](unsigned J) { return P.X[J + Load]; };
  int B = Src.Kind == K::Xmm ? Src.Reg : -1;
  if (Load) {
    B = P.X[0];
    load(B, F != "round" || Mn.ends_with("ps") || Mn.ends_with("pd") ? 16 : Mn.ends_with("ss") ? 4 : 8);
  }

  if (F == "move") {
    if (Mn == "lddqu" || Mn == "movntdqa") {
      load(D, 16, Mn == "movntdqa");
    } else if (Mn == "movddup") {
      load(D, 8);
      v("PUNPCKLQDQ", D, D);
    } else {
      const unsigned V = Mn == "movshdup" ? 0xf5 : 0xa0;
      if (FromMem)
        load(D, 16);
      shuf(D, FromMem ? D : B, V);
    }
  } else if (F == "pmovzx" || F == "pmovsx") {
    const char From = Mn[Mn.size() - 2], To = Mn.back();
    auto bits = [](char X) { return X == 'b' ? 8u : X == 'w' ? 16u : X == 'd' ? 32u : 64u; };
    const unsigned A = bits(From), Z = bits(To);
    load(D, 16 * A / Z == 16 ? 16 : 16 * A / Z);
    if (A == 8)
      v("PUNPCKLBW", D, D);
    if (A <= 16 && Z >= 32)
      v("PUNPCKLWD", D, D);
    if (F == "pmovzx") {
      if (Z == 64)
        v("PUNPCKLDQ", D, D);
      vi(Z == 16 ? "PSRLW" : Z == 32 ? "PSRLD" : "PSRLQ", D, Z - A);
    } else if (Z == 16) {
      vi("PSRAW", D, 8);
    } else {
      if (A < 32)
        vi("PSRAD", D, 32 - A);
      if (Z == 64) {
        copy(T(0), D);
        vi("PSRAD", T(0), 31);
        v("PUNPCKLDQ", D, T(0));
      }
    }
  } else if (F == "addsub") {
    // Two operations, each on its own lanes with zeros in the others: a - b as a + (-b)
    // would change the sign of a NaN, and an unused lane could raise an exception.
    const bool Ps = Mn == "addsubps";
    const int A1 = T(0), B1 = T(1);
    auto low = [&](int R) { Ps ? (vi("PSLLQ", R, 32), vi("PSRLQ", R, 32)) : (vi("PSLLDQ", R, 8), vi("PSRLDQ", R, 8)); };
    auto high = [&](int R) { Ps ? (vi("PSRLQ", R, 32), vi("PSLLQ", R, 32)) : (vi("PSRLDQ", R, 8), vi("PSLLDQ", R, 8)); };
    copy(A1, D);
    copy(B1, B);
    low(A1), low(B1);
    v(Ps ? "SUBPS" : "SUBPD", A1, B1);
    low(A1); // 0 - 0 is -0 when rounding down
    high(D), high(B);
    v(Ps ? "ADDPS" : "ADDPD", D, B);
    high(D);
    v("POR", D, A1);
  } else if (F == "hop") { // hadd, hsub, phaddd, phsubd: even with odd elements of both
    const int H = T(0);
    copy(H, D);
    if (Mn.ends_with("pd")) {
      v("UNPCKHPD", H, B);
      v("UNPCKLPD", D, B);
    } else {
      put("SHUFPSrri", {x(H), x(B), imm(0xdd)});
      put("SHUFPSrri", {x(D), x(B), imm(0x88)});
    }
    v(StringSwitch<StringRef>(Mn).Case("haddps", "ADDPS").Case("haddpd", "ADDPD").Case("hsubps", "SUBPS")
          .Case("hsubpd", "SUBPD").Case("phaddd", "PADDD").Default("PSUBD"), D, H);
  } else if (F == "hopw") {
    const int A1 = T(0), B1 = T(1);
    copy(A1, D);
    copy(B1, B);
    vi("PSRAD", A1, 16), vi("PSRAD", B1, 16);
    v("PACKSSDW", A1, B1); // the odd words
    for (int R : {D, B})
      vi("PSLLD", R, 16), vi("PSRAD", R, 16);
    v("PACKSSDW", D, B); // the even words
    v(StringSwitch<StringRef>(Mn).Case("phaddw", "PADDW").Case("phaddsw", "PADDSW").Case("phsubw", "PSUBW")
          .Default("PSUBSW"), D, A1);
  } else if (F == "pshufb") {
    // Every one of the 16 bytes is offered to every place: no address depends on the data.
    const int R = T(0), Nr = T(1), One = T(2), V = T(3), M = T(4);
    ones(One);
    copy(V, One);
    vi("PSRLW", V, 12);
    v("PACKUSWB", V, V); // 0x0f in every byte
    copy(M, One);
    vi("PSLLW", M, 15);
    v("PACKSSWB", M, M); // 0x80 in every byte
    v("POR", V, M);
    zeros(R);
    v("PAND", B, V); // the index, and the bit that asks for zero
    zeros(Nr);
    put("MOV32ri", {r(CX, 32), imm(16)});
    MCSymbol *Top = getContext().createTempSymbol("swarog_loop");
    MCELFStreamer::emitLabel(Top);
    copy(V, D);
    v("PUNPCKLBW", V, V);
    put("PSHUFLWri", {x(V), x(V), imm(0)});
    v("PUNPCKLQDQ", V, V);
    copy(M, Nr);
    v("PCMPEQB", M, B);
    v("PAND", V, M);
    v("POR", R, V);
    v("PSUBB", Nr, One);
    vi("PSRLDQ", D, 1);
    put("LOOP", {MCOperand::createExpr(MCSymbolRefExpr::create(Top, getContext()))}); // changes no flag
    copy(D, R);
  } else if (F == "pmaddubsw") {
    const int A1 = T(0), B1 = T(1);
    copy(A1, D);
    copy(B1, B);
    vi("PSLLW", D, 8), vi("PSRLW", D, 8);
    vi("PSLLW", B, 8), vi("PSRAW", B, 8);
    v("PMULLW", D, B);
    vi("PSRLW", A1, 8);
    vi("PSRAW", B1, 8);
    v("PMULLW", A1, B1);
    v("PADDSW", D, A1);
  } else if (F == "pmulhrsw") { // (product >> 14, plus 1) >> 1
    const int Lo = T(0), One = T(1);
    copy(Lo, D);
    v("PMULLW", Lo, B);
    v("PMULHW", D, B);
    vi("PSRLW", Lo, 14);
    ones(One);
    v("PSUBW", Lo, One);
    vi("PSRLW", Lo, 1);
    v("PADDW", D, D);
    v("PADDW", D, Lo);
  } else if (F == "psign") {
    const char L = Mn.back() == 'b' ? 'B' : Mn.back() == 'w' ? 'W' : 'D';
    const int M = T(0);
    zeros(M);
    v(std::string("PCMPGT") + L, M, B);
    v("PXOR", D, M);
    v(std::string("PSUB") + L, D, M);
    zeros(M);
    v(std::string("PCMPEQ") + L, M, B);
    v("PANDN", M, D);
    copy(D, M);
  } else if (F == "pabs") {
    if (Mn == "pabsd") {
      copy(D, B);
      copy(T(0), D);
      vi("PSRAD", T(0), 31);
      v("PXOR", D, T(0));
      v("PSUBD", D, T(0));
    } else {
      zeros(D);
      v(Mn == "pabsb" ? "PSUBB" : "PSUBW", D, B);
      v(Mn == "pabsb" ? "PMINUB" : "PMAXSW", D, B);
    }
  } else if (F == "palignr") {
    if (Imm < 16) {
      vi("PSLLDQ", D, 16 - Imm);
      vi("PSRLDQ", B, Imm);
      v("POR", D, B);
    } else {
      vi("PSRLDQ", D, std::min(Imm - 16, 16u));
    }
  } else if (F == "blend") {
    const int M = T(0);
    unsigned Words = Mn == "pblendw" ? Imm : 0;
    for (unsigned J = 0; J < 4 && Mn == "blendps"; ++J)
      Words |= (Imm >> J & 1) * (3u << 2 * J);
    for (unsigned J = 0; J < 2 && Mn == "blendpd"; ++J)
      Words |= (Imm >> J & 1) * (15u << 4 * J);
    for (unsigned J = 0; J < 4; ++J)
      put("MOV32mi", cat({slot(4 * J), {imm(int32_t((Words >> 2 * J & 1 ? 0xffffu : 0) | (Words >> (2 * J + 1) & 1 ? 0xffff0000u : 0)))}}));
    put("MOVDQUrm", cat({{x(M)}, slot(0)}));
    v("PAND", B, M);
    v("PANDN", M, D);
    v("POR", M, B);
    copy(D, M);
  } else if (F == "blendv") {
    const int M = T(0);
    if (Mn == "pblendvb") {
      zeros(M);
      v("PCMPGTB", M, 0);
    } else {
      copy(M, 0);
      vi("PSRAD", M, 31);
      if (Mn == "blendvpd")
        shuf(M, M, 0xf5);
    }
    v("PAND", B, M);
    v("PANDN", M, D);
    v("POR", M, B);
    copy(D, M);
  } else if (F == "packusdw") {
    const int A = T(0), Over = T(1), Max = T(2);
    ones(Max);
    vi("PSRLD", Max, 16);
    for (int R : {D, B}) {
      copy(A, R);
      vi("PSRAD", A, 31);
      v("PANDN", A, R); // negative: 0
      copy(Over, A);
      v("PCMPGTD", Over, Max);
      v("POR", A, Over); // above 65535: all ones
      vi("PSLLD", A, 16), vi("PSRAD", A, 16);
      copy(R, A);
    }
    v("PACKSSDW", D, B);
  } else if (F == "pcmpeqq") {
    v("PCMPEQD", D, B);
    shuf(T(0), D, 0xb1);
    v("PAND", D, T(0));
  } else if (F == "pcmpgtq") {
    const int L = T(0), E = T(1);
    copy(L, B);
    v("PSUBQ", L, D); // its high half is -1 when the high halves are equal and the low one is above
    copy(E, D);
    v("PCMPEQD", E, B);
    v("PAND", L, E);
    v("PCMPGTD", D, B);
    v("POR", D, L);
    shuf(D, D, 0xf5);
  } else if (F == "pminmax") {
    const bool Max = Mn.starts_with("pmax");
    const StringRef E = Mn.take_back(2);
    if (Same) {
      v("MOVDQA", D, D);
    } else if (E == "uw") {
      if (Max) {
        v("PSUBUSW", D, B);
        v("PADDW", D, B);
      } else {
        copy(T(0), D);
        v("PSUBUSW", T(0), B);
        v("PSUBW", D, T(0));
      }
    } else {
      const int M = T(0);
      int X = D, Y = B;
      if (E == "ud") { // compared as signed numbers after the highest bit is turned over
        X = T(1), Y = T(2);
        ones(M);
        vi("PSLLD", M, 31);
        copy(X, D), copy(Y, B);
        v("PXOR", X, M), v("PXOR", Y, M);
      }
      copy(M, Max ? X : Y);
      v(E == "sb" ? "PCMPGTB" : "PCMPGTD", M, Max ? Y : X); // the destination wins
      v("PAND", D, M);
      v("PANDN", M, B);
      v("POR", D, M);
    }
  } else if (F == "pmuldq") {
    const int A1 = T(0), B1 = T(1);
    copy(A1, D);
    vi("PSRAD", A1, 31);
    v("PAND", A1, B);
    copy(B1, B);
    vi("PSRAD", B1, 31);
    v("PAND", B1, D);
    v("PADDD", A1, B1);
    vi("PSLLQ", A1, 32);
    v("PMULUDQ", D, B);
    v("PSUBQ", D, A1);
  } else if (F == "pmulld") {
    const int A1 = T(0), B1 = T(1);
    copy(A1, D);
    vi("PSRLQ", A1, 32);
    copy(B1, B);
    vi("PSRLQ", B1, 32);
    v("PMULUDQ", A1, B1);
    v("PMULUDQ", D, B);
    shuf(D, D, 8);
    shuf(A1, A1, 8);
    v("PUNPCKLDQ", D, A1);
  } else if (F == "ptest") {
    const int A1 = T(0), B1 = T(1), Z = P.G[0], Q = P.G[1];
    copy(A1, D);
    v("PAND", A1, B);
    copy(B1, D);
    v("PANDN", B1, B);
    auto none = [&](int R, int To) { // To = 1 when R is zero
      // compared with zero without one more register
      put("PACKSSDWrr", {x(R), x(R)});   // a dword that is not 0 stays not 0
      put("PACKSSWBrr", {x(R), x(R)});
      put("MOVPDI2DIrr", {r(To, 32), x(R)});
      ri("CMP", 32, To, 1, "ri8");
      put("MOV32ri", {r(To, 32), imm(0)});
      put("ADC32ri8", {r(To, 32), imm(0)});
    };
    none(A1, Z);
    ri("SHL", 32, Z, 6, "ri");
    none(B1, Q);
    rr("OR", 32, Q, Z);
    patchFlags(Q, CF | PF | AF | ZF | SF | OF);
  } else if (F == "insertps") {
    const int G = P.G[0];
    if (FromMem) {
      put("MOV32rm", cat({{r(G, 32)}, mem(Src)})); // the bits that choose an element mean nothing here
    } else {
      put("MOVDQUmr", cat({slot(16), {x(B)}}));
      put("MOV32rm", cat({{r(G, 32)}, slot(16 + 4 * (Imm >> 6))}));
    }
    put("MOVDQUmr", cat({slot(0), {x(D)}}));
    put("MOV32mr", cat({slot(4 * (Imm >> 4 & 3)), {r(G, 32)}}));
    for (unsigned J = 0; J < 4; ++J)
      if (Imm >> J & 1)
        put("MOV32mi", cat({slot(4 * J), {imm(0)}}));
    put("MOVDQUrm", cat({{x(D)}, slot(0)}));
  } else if (Pinsr) {
    const int G = P.G[0];
    const char L = Mn.back();
    if (FromMem) {
      put(L == 'b' ? "MOVZX32rm8" : L == 'd' ? "MOV32rm" : "MOV64rm", cat({{r(G, L == 'q' ? 64 : 32)}, mem(Src)}));
    } else {
      Source R;
      R.Reg = Src.Reg;
      read(L == 'q' ? 64 : 32, G, R);
    }
    put("MOVDQUmr", cat({slot(0), {x(D)}}));
    if (L == 'b')
      put("MOV8mr", cat({slot(Imm & 15), {MCOperand::createReg(N.byte(G))}}));
    else if (L == 'd')
      put("MOV32mr", cat({slot(4 * (Imm & 3)), {r(G, 32)}}));
    else
      put("MOV64mr", cat({slot(8 * (Imm & 1)), {r(G, 64)}}));
    put("MOVDQUrm", cat({{x(D)}, slot(0)}));
  } else if (Extract) {
    const char L = Mn == "extractps" ? 'd' : Mn.back();
    const int G = Dst.Kind == K::Mem ? P.G[0] : Dst.Reg;
    put("MOVDQUmr", cat({slot(0), {x(B)}}));
    if (L == 'q')
      put("MOV64rm", cat({{r(G, 64)}, slot(8 * (Imm & 1))}));
    else if (L == 'd')
      put("MOV32rm", cat({{r(G, 32)}, slot(4 * (Imm & 3))}));
    else if (L == 'w')
      put("MOVZX32rm16", cat({{r(G, 32)}, slot(2 * (Imm & 7))}));
    else
      put("MOVZX32rm8", cat({{r(G, 32)}, slot(Imm & 15)}));
    if (Dst.Kind == K::Mem)
      put(L == 'q' ? "MOV64mr" : L == 'd' ? "MOV32mr" : L == 'w' ? "MOV16mr" : "MOV8mr",
          cat({mem(Dst), {L == 'b' ? MCOperand::createReg(N.byte(G)) : r(G, L == 'q' ? 64 : L == 'd' ? 32 : 16)}}));
  } else if (F == "round") {
    // Adding and taking away 2^23 (2^52) rounds a smaller number to an integer in the current
    // mode. The others are integers already; times one makes a signalling NaN quiet.
    const bool Pd = Mn.ends_with("d"), Scalar = Mn[Mn.size() - 2] == 's';
    const int S1 = T(0), M = T(1), Y = T(2), Big = T(3), G = P.G[0];
    const StringRef Sfx = Pd ? "PD" : "PS";
    if (Scalar && !FromMem) { // a number above it must not raise an exception
      vi("PSLLDQ", B, Pd ? 8 : 12);
      vi("PSRLDQ", B, Pd ? 8 : 12);
    }
    put("STMXCSR", slot(0));
    put("MOV32rm", cat({{r(G, 32)}, slot(0)}));
    put("AND32ri", {r(G, 32), imm(Imm & 4 ? ~0x3f : ~0x603f)});
    put("OR32ri", {r(G, 32), imm(0x1f80 | (Imm & 4 ? 0 : (Imm & 3) << 13))});
    put("MOV32mr", cat({slot(4), {r(G, 32)}}));
    put("LDMXCSR", slot(4));
    auto splat = [&](int To, uint32_t High) { // the high (or only) word of every element
      put("MOV32ri", {r(G, 32), imm(High)});
      put("MOVDI2PDIrr", {x(To), r(G, 32)});
      shuf(To, To, Pd ? 0x11 : 0); // for Pd: 0, High, 0, High
    };
    const char *Left = Pd ? "PSLLQ" : "PSLLD", *Right = Pd ? "PSRLQ" : "PSRLD";
    const unsigned Top = Pd ? 63 : 31;
    copy(S1, B);
    vi(Right, S1, Top), vi(Left, S1, Top); // the signs
    splat(Big, Pd ? 0x43300000 : 0x4b000000);
    copy(Y, B);
    v("PXOR", Y, S1);
    copy(M, Big);
    v("PCMPGTD", M, Y); // compared as integers: a NaN raises nothing
    if (Pd)
      shuf(M, M, 0xf5);
    v("POR", Big, S1);
    copy(Y, B);
    v("PAND", Y, M);
    v(("ADD" + Sfx).str(), Y, Big);
    v(("SUB" + Sfx).str(), Y, Big);
    vi(Left, Y, 1), vi(Right, Y, 1); // 0 has the sign of the number, not of the mode
    v("POR", Y, S1);
    v("PAND", Y, M);
    v("PANDN", M, B);
    splat(Big, Pd ? 0x3ff00000 : 0x3f800000);
    v(("MUL" + Sfx).str(), M, Big);
    v("POR", Y, M);
    // Of the exceptions only "invalid" and, unless the immediate says no, "inexact" count.
    put("STMXCSR", slot(4));
    put("MOV32rm", cat({{r(G, 32)}, slot(4)}));
    put("AND32ri", {r(G, 32), imm(Imm & 8 ? 0x01 : 0x21)});
    put("OR32mr", cat({slot(0), {r(G, 32)}}));
    put("LDMXCSR", slot(0));
    if (Scalar)
      v(Pd ? "MOVSD" : "MOVSS", D, Y);
    else
      copy(D, Y);
  } else if (F == "phminposuw") {
    const int L = T(0), H = T(1), M = T(2), X = T(3);
    for (unsigned J = 0; J < 4; ++J)
      put("MOV32mi", cat({slot(4 * J), {imm(int32_t((2 * J + 1) << 16 | 2 * J))}}));
    put("MOVDQUrm", cat({{x(L)}, slot(0)}));
    copy(H, L);
    v("PUNPCKLWD", L, B); // number << 16 | place: the smallest with the first place wins
    v("PUNPCKHWD", H, B);
    ones(M);
    vi("PSLLD", M, 31);
    v("PXOR", L, M), v("PXOR", H, M);
    auto less = [&] { // L = min(L, H)
      copy(X, H);
      v("PCMPGTD", X, L);
      v("PAND", L, X);
      v("PANDN", X, H);
      v("POR", L, X);
    };
    less();
    shuf(H, L, 0x4e);
    less();
    shuf(H, L, 0xb1);
    less();
    v("PXOR", L, M);
    vi("PSLLDQ", L, 12), vi("PSRLDQ", L, 12);
    copy(D, L);
    vi("PSRLD", D, 16);
    vi("PSLLD", L, 16);
    v("POR", D, L);
  } else if (F == "mpsadbw") {
    const int A = T(0), Sum = T(1), X = T(2), Y = T(3);
    vi("PSRLDQ", D, Imm & 4);
    vi("PSRLDQ", B, 4 * (Imm & 3));
    zeros(Sum);
    for (unsigned J = 0; J < 4; ++J) { // byte J of the block against the 8 windows
      copy(Y, B);
      v("PUNPCKLBW", Y, Y);
      put("PSHUFLWri", {x(Y), x(Y), imm(0)});
      v("PUNPCKLQDQ", Y, Y);
      copy(X, D);
      v("PSUBUSB", X, Y);
      v("PSUBUSB", Y, D);
      v("POR", X, Y);
      zeros(A);
      v("PUNPCKLBW", X, A);
      v("PADDW", Sum, X);
      vi("PSRLDQ", D, 1);
      vi("PSRLDQ", B, 1);
    }
    copy(D, Sum);
  } else { // crc32: CRC32C, one bit a turn
    const int V = P.G[0], M = P.G[1];
    unsigned W = S.Form == "8" ? 8 : S.Form == "16" ? 16 : S.Form == "32" ? 32 : 64;
    if (FromMem)
      put(W == 8 ? "MOVZX32rm8" : W == 16 ? "MOVZX32rm16" : W == 32 ? "MOV32rm" : "MOV64rm", cat({{r(V, W == 64 ? 64 : 32)}, mem(Src)}));
    else if (Src.Kind == K::Byte)
      put("MOVZX32rr8", {r(V, 32), MCOperand::createReg(Src.Reg)});
    else {
      Source R;
      R.Reg = Src.Reg;
      read(W, V, R);
    }
    const unsigned Z = W == 64 ? 64 : 32;
    rr("MOV", 32, M, Dst.Reg);
    rr("XOR", Z, V, M);
    put("MOV32mi", cat({slot(0), {imm(W)}}));
    MCSymbol *Top = getContext().createTempSymbol("swarog_loop");
    MCELFStreamer::emitLabel(Top);
    ri("SHR", Z, V, 1, "ri");
    rr("SBB", 32, M, M);
    put("AND32ri", {r(M, 32), imm(int32_t(0x82f63b78))});
    rr("XOR", Z, V, M);
    put("SUB32mi8", cat({slot(0), {imm(1)}}));
    put("JCC_1", {MCOperand::createExpr(MCSymbolRefExpr::create(Top, getContext())), imm(CondNE)});
    rr("MOV", 32, Dst.Reg, V);
  }
  xEnd();
  return true;
}
} // namespace swarog_asm
