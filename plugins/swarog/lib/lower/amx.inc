// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog Runtime, stage R6: AMX tiles in software (docs/stage6-amx.md). Included by SWARogLower.cpp inside
// its namespace. The functions are built here, one internal copy per module, and share one thread-local block.
//
// Nothing below needs a 64-bit register or an 8-byte pointer: counters are i32, addresses and strides have the
// pointer's width, and the block's layout is the same for both. So the runtime and the 128-bit kernel also
// compile for i686 (32-bit AMX intrinsics stay refused; Emu64 will use this, see the document).

// ---- the thread block ----------------------------------------------------------------
// Offsets in bytes. The layout is part of the name of the symbol: objects built by different
// versions of the pass must not share a block with another layout.
constexpr const char *AmxStateName = "swarog.rt.amx.state.v1";
constexpr unsigned AmxTile = 1024;           // tile t: 1024 * t; bytes beyond rows/colsb are 0
constexpr unsigned AmxCfg = 8192;            // the STTILECFG image; byte 0 == 0: not configured
constexpr unsigned AmxKind = 8256;           // 8 bytes: what split form of tile t is valid (AmxSplit*)
constexpr unsigned AmxSplitData = 8320;      // per tile 2048 bytes of split data and 64 bytes of column sums
constexpr unsigned AmxSplitStride = 2112;    //   (the last 64 bytes are reserved; nothing uses them yet)
constexpr unsigned AmxStateBytes = AmxSplitData + 8 * AmxSplitStride;
// Split forms of a tile used as the second operand. 1024 bytes of "even" then 1024 bytes of "odd" elements:
// for INT8 the i16 extensions of bytes 0, 2 and of bytes 1, 3 of every dword, row after row (64 bytes a row);
// for BF16 and FP16 the low and the high element of every dword as floats.
enum AmxSplit : unsigned { AmxSplitNone = 0, AmxSplitS8 = 1, AmxSplitU8 = 2, AmxSplitBF16 = 3, AmxSplitFP16 = 4 };

// Mutation-test hook (test/groups/amx-mutation.sh), 160..: see the description of the option.
bool amxMut(int N) { return OptDbgAmxMut == N; }

GlobalVariable *amxState(Module &M) {
  if (GlobalVariable *G = M.getNamedGlobal(AmxStateName))
    return G;
  auto *Ty = ArrayType::get(Type::getInt8Ty(M.getContext()), AmxStateBytes);
  auto *G = new GlobalVariable(M, Ty, false, amxMut(166) ? GlobalValue::InternalLinkage : GlobalValue::LinkOnceODRLinkage,
                               ConstantAggregateZero::get(Ty), AmxStateName, nullptr,
                               GlobalValue::GeneralDynamicTLSModel);
  G->setAlignment(Align(64));
  if (!amxMut(166))
    G->setComdat(M.getOrInsertComdat(AmxStateName));
  // as the front end does for a thread_local of an executable: local-exec there, __tls_get_addr only in PIC code
  if (M.getPICLevel() == PICLevel::NotPIC || M.getPIELevel() != PIELevel::Default)
    G->setDSOLocal(true);
  return G;
}

// ---- building blocks -----------------------------------------------------------------
// Vector width of the kernels in bits, by the features of the function that uses them.
unsigned amxWidth(const TargetInfo &T) {
  return T.has("avx512bw") ? 512 : T.has("avx2") ? 256 : 128;
}

// A new internal runtime function with the features of its callers, or the existing one. The name carries the
// vector width, so functions of one module with different features each get their own copy.
Function *amxFunction(Module &M, const TargetInfo &T, const Twine &Base, ArrayRef<Type *> Params, bool &New) {
  std::string Name = ("swarog.rt.amx." + Base + "." + Twine(amxWidth(T))).str();
  // A function that forbids features (target("no-avx"), an explicit list) gets copies of its own, which forbid
  // them, too: target-cpu alone would bring them back (finding 5.7).
  if (!T.Without.empty() && !amxMut(196)) {
    uint64_t H = 0xCBF29CE484222325ull;
    for (const std::string &N : T.Without)
      for (char K : N + ",")
        H = (H ^ (unsigned char)K) * 0x100000001B3ull;
    Name += ".x" + utohexstr(H, /*LowerCase=*/true);
  }
  Function *F = M.getFunction(Name);
  New = !F;
  if (F)
    return F;
  LLVMContext &C = M.getContext();
  F = Function::Create(FunctionType::get(Type::getVoidTy(C), Params, false), GlobalValue::InternalLinkage, Name, &M);
  F->addFnAttr(Attribute::NoUnwind);
  std::string Fs;
  for (const std::string &S : T.Sorted)
    if (S != "rdtscp" && S != "amx-tile" && !StringRef(S).starts_with("amx-"))
      Fs += (Fs.empty() ? "+" : ",+") + S;
  // a wider target-cpu must not put wider instructions into the copy of a function that negates them
  if (amxWidth(T) < 512)
    Fs += ",-avx512f";
  if (!T.has("avx"))
    Fs += ",-avx";
  if (!amxMut(196))
    for (const std::string &N : T.Without)
      if (N != "rdtscp") // no feature of LLVM
        Fs += ",-" + N;
  F->addFnAttr("target-features", Fs);
  F->addFnAttr("target-cpu", T.CPU);
  BasicBlock::Create(C, "entry", F);
  return F;
}

// for (I = Lo; I < Hi; ++I) Body(I, V), where V are the values carried around the loop. B ends behind the loop;
// the result are the carried values there.
SmallVector<Value *, 4> amxLoop(IRBuilder<> &B, Value *Lo, Value *Hi, ArrayRef<Value *> Init,
                                function_ref<void(Value *, SmallVectorImpl<Value *> &)> Body) {
  Function *F = B.GetInsertBlock()->getParent();
  BasicBlock *Pre = B.GetInsertBlock();
  BasicBlock *Head = BasicBlock::Create(B.getContext(), "head", F);
  BasicBlock *In = BasicBlock::Create(B.getContext(), "body", F);
  BasicBlock *Out = BasicBlock::Create(B.getContext(), "done", F);
  B.CreateBr(Head);
  B.SetInsertPoint(Head);
  PHINode *I = B.CreatePHI(B.getInt32Ty(), 2);
  I->addIncoming(Lo, Pre);
  SmallVector<PHINode *, 4> Phis;
  for (Value *V : Init) {
    PHINode *P = B.CreatePHI(V->getType(), 2);
    P->addIncoming(V, Pre);
    Phis.push_back(P);
  }
  B.CreateCondBr(B.CreateICmpULT(I, Hi), In, Out);
  B.SetInsertPoint(In);
  SmallVector<Value *, 4> V(Phis.begin(), Phis.end());
  Body(I, V);
  BasicBlock *Latch = B.GetInsertBlock();
  I->addIncoming(B.CreateAdd(I, B.getInt32(1)), Latch);
  for (unsigned K = 0; K < Phis.size(); ++K)
    Phis[K]->addIncoming(V[K], Latch);
  B.CreateBr(Head);
  B.SetInsertPoint(Out);
  return SmallVector<Value *, 4>(Phis.begin(), Phis.end());
}

// if (Cond) Then(); -- Then may end the block itself (a trap)
void amxIf(IRBuilder<> &B, Value *Cond, function_ref<void()> Then) {
  Function *F = B.GetInsertBlock()->getParent();
  BasicBlock *Yes = BasicBlock::Create(B.getContext(), "if", F);
  BasicBlock *Next = BasicBlock::Create(B.getContext(), "next", F);
  B.CreateCondBr(Cond, Yes, Next);
  B.SetInsertPoint(Yes);
  Then();
  if (BasicBlock *Last = B.GetInsertBlock(); Last->empty() || !Last->back().isTerminator())
    B.CreateBr(Next);
  B.SetInsertPoint(Next);
}

// #UD: ud2, SIGILL, as the instruction.
void amxTrapIf(IRBuilder<> &B, Value *Cond) {
  amxIf(B, Cond, [&] {
    B.CreateCall(swarog_compat::intrinsicDecl(B.GetInsertBlock()->getModule(), Intrinsic::trap));
    B.CreateUnreachable();
  });
}

Value *amxAt(IRBuilder<> &B, Value *Base, Value *Offset) { return B.CreateGEP(B.getInt8Ty(), Base, Offset); }
Value *amxAt(IRBuilder<> &B, Value *Base, unsigned Offset) { return amxAt(B, Base, B.getInt32(Offset)); }
Value *amxTileAt(IRBuilder<> &B, Value *S, Value *T) { return amxAt(B, S, B.CreateMul(T, B.getInt32(AmxTile))); }
Value *amxByte(IRBuilder<> &B, Value *S, unsigned Offset) {
  return B.CreateZExt(B.CreateLoad(B.getInt8Ty(), amxAt(B, S, Offset)), B.getInt32Ty());
}
Value *amxRows(IRBuilder<> &B, Value *S, Value *T) {
  Value *P = amxAt(B, S, B.CreateAdd(T, B.getInt32(AmxCfg + 48)));
  return B.CreateZExt(B.CreateLoad(B.getInt8Ty(), P), B.getInt32Ty());
}
Value *amxColsb(IRBuilder<> &B, Value *S, Value *T) {
  Value *P = amxAt(B, S, B.CreateAdd(B.CreateShl(T, 1), B.getInt32(AmxCfg + 16)));
  return B.CreateZExt(B.CreateAlignedLoad(B.getInt16Ty(), P, Align(2)), B.getInt32Ty());
}
void amxSetStartRow(IRBuilder<> &B, Value *S) {
  if (!amxMut(165))
    B.CreateStore(B.getInt8(0), amxAt(B, S, AmxCfg + 1));
}
// Order of stores, against the compiler and a signal handler on the same thread.
void amxFence(IRBuilder<> &B) {
  B.CreateFence(AtomicOrdering::SequentiallyConsistent, SyncScope::SingleThread);
}
// The split form of tile T is no longer valid. Always BEFORE the first byte of the tile changes: a load that
// faults half-way and is left with siglongjmp must not leave a stale split form behind.
void amxForget(IRBuilder<> &B, Value *S, Value *T) {
  B.CreateAlignedStore(B.getInt8(0), amxAt(B, S, B.CreateAdd(T, B.getInt32(AmxKind))), Align(1), true);
  amxFence(B);
}
// Not configured: every tile operation is #UD.
void amxNeedConfig(IRBuilder<> &B, Value *S) { amxTrapIf(B, B.CreateICmpEQ(amxByte(B, S, AmxCfg), B.getInt32(0))); }

// A shape the compiler could not configure a tile with: rows 1..16, colsb 4..64 in dwords.
void amxCheckShape(IRBuilder<> &B, Value *Rows, Value *Colsb) {
  Value *Bad = B.CreateICmpUGT(B.CreateSub(Rows, B.getInt32(1)), B.getInt32(15));
  Bad = B.CreateOr(Bad, B.CreateICmpUGT(B.CreateSub(Colsb, B.getInt32(1)), B.getInt32(63)));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(B.CreateAnd(Colsb, B.getInt32(3)), B.getInt32(0)));
  amxTrapIf(B, Bad);
}

void amxZero(IRBuilder<> &B, Value *P, unsigned Bytes) { B.CreateMemSet(P, B.getInt8(0), Bytes, MaybeAlign(64)); }

// INIT state, or the zeroed tiles of a new configuration.
void amxClearTiles(IRBuilder<> &B, Value *S) {
  B.CreateMemSet(amxAt(B, S, AmxKind), B.getInt8(0), 8, MaybeAlign(8), true);
  amxFence(B);
  if (!amxMut(164))
    amxZero(B, S, 8 * AmxTile);
}

// Copy Colsb bytes (a multiple of 4, at most 64) of one row. User memory is accessed with volatile operations:
// exactly these bytes, once, in order of the rows, and never turned into a memcpy that reads more.
void amxCopyRow(IRBuilder<> &B, Value *Dst, Value *Src, Value *Colsb, bool SrcIsUser) {
  auto Move = [&](Type *Ty, Value *Offset, Align TileAlign) {
    Value *V = B.CreateAlignedLoad(Ty, amxAt(B, Src, Offset), SrcIsUser ? Align(1) : TileAlign, SrcIsUser);
    B.CreateAlignedStore(V, amxAt(B, Dst, Offset), SrcIsUser ? TileAlign : Align(1), !SrcIsUser);
  };
  Function *F = B.GetInsertBlock()->getParent();
  BasicBlock *Full = BasicBlock::Create(B.getContext(), "full", F), *Part = BasicBlock::Create(B.getContext(), "part", F);
  BasicBlock *End = BasicBlock::Create(B.getContext(), "rowend", F);
  B.CreateCondBr(B.CreateICmpEQ(Colsb, B.getInt32(64)), Full, Part);
  B.SetInsertPoint(Full);
  for (unsigned K = 0; K < 4; ++K)
    Move(vty(B.getInt8Ty(), 16), B.getInt32(16 * K), Align(16));
  B.CreateBr(End);
  B.SetInsertPoint(Part);
  Value *N = amxMut(170) ? static_cast<Value *>(B.getInt32(16)) : B.CreateLShr(Colsb, 2);
  amxLoop(B, B.getInt32(0), N, {}, [&](Value *J, SmallVectorImpl<Value *> &) {
    Move(B.getInt32Ty(), B.CreateShl(J, 2), Align(4));
  });
  B.CreateBr(End);
  B.SetInsertPoint(End);
}

// ---- configuration -------------------------------------------------------------------
Function *amxLdConfig(Module &M, const TargetInfo &T) {
  LLVMContext &C = M.getContext();
  bool New;
  Function *F = amxFunction(M, T, "ldtilecfg", {PointerType::getUnqual(C)}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *Image = B.CreateAlloca(ArrayType::get(B.getInt8Ty(), 64));
  Value *S = B.CreateThreadLocalAddress(amxState(M));
  for (unsigned K = 0; K < 16; ++K)
    B.CreateAlignedStore(B.CreateAlignedLoad(B.getInt32Ty(), amxAt(B, F->getArg(0), 4 * K), Align(1), true),
                         amxAt(B, Image, 4 * K), Align(1));
  auto Byte = [&](unsigned At) { return amxByte(B, Image, At); };
  Value *Palette = Byte(0);
  amxIf(B, B.CreateICmpEQ(Palette, B.getInt32(0)), [&] { // INIT state, the other bytes are ignored
    amxClearTiles(B, S);
    amxZero(B, amxAt(B, S, AmxCfg), 64);
    B.CreateRetVoid();
  });
  Value *Bad = B.CreateICmpUGT(Palette, B.getInt32(1));
  Value *Reserved = B.getInt32(0);
  for (auto [Lo, Hi] : {std::pair<unsigned, unsigned>{2, 16}, {32, 48}, {56, 64}})
    for (unsigned At = Lo; At < Hi; ++At)
      Reserved = B.CreateOr(Reserved, Byte(At));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(Reserved, B.getInt32(0)));
  for (unsigned I = 0; I < 8; ++I) {
    Value *Rows = Byte(48 + I);
    Value *Colsb = B.CreateOr(Byte(16 + 2 * I), B.CreateShl(Byte(17 + 2 * I), 8));
    Bad = B.CreateOr(Bad, B.CreateICmpUGT(Rows, B.getInt32(16)));
    Bad = B.CreateOr(Bad, B.CreateICmpUGT(Colsb, B.getInt32(64)));
    Bad = B.CreateOr(Bad, B.CreateXor(B.CreateICmpEQ(Rows, B.getInt32(0)), B.CreateICmpEQ(Colsb, B.getInt32(0))));
  }
  // #GP: the old state stays. HLT is privileged, so it raises #GP here as well (SIGSEGV with address 0). A
  // handler that returns runs the HLT again (the hardware would read the memory operand again).
  amxIf(B, amxMut(168) ? B.getFalse() : Bad, [&] {
    BasicBlock *Halt = BasicBlock::Create(C, "gp", F);
    B.CreateBr(Halt);
    B.SetInsertPoint(Halt);
    B.CreateCall(InlineAsm::get(FunctionType::get(B.getVoidTy(), false), "hlt", "~{dirflag},~{fpsr},~{flags}", true));
    B.CreateBr(Halt); // a handler that returns finds the fault again
  });
  amxClearTiles(B, S);
  B.CreateMemCpy(amxAt(B, S, AmxCfg), Align(64), Image, Align(1), 64);
  B.CreateRetVoid();
  return F;
}

Function *amxStConfig(Module &M, const TargetInfo &T) {
  bool New;
  Function *F = amxFunction(M, T, "sttilecfg", {PointerType::getUnqual(M.getContext())}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *S = B.CreateThreadLocalAddress(amxState(M));
  // not configured: the image in the block is all zero, as STTILECFG writes it
  for (unsigned K = 0; K < 16; ++K)
    B.CreateAlignedStore(B.CreateAlignedLoad(B.getInt32Ty(), amxAt(B, S, AmxCfg + 4 * K), Align(4)),
                         amxAt(B, F->getArg(0), 4 * K), Align(1), true);
  B.CreateRetVoid();
  return F;
}

Function *amxRelease(Module &M, const TargetInfo &T) {
  bool New;
  Function *F = amxFunction(M, T, "tilerelease", {}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *S = B.CreateThreadLocalAddress(amxState(M));
  amxClearTiles(B, S);
  amxZero(B, amxAt(B, S, AmxCfg), 64);
  B.CreateRetVoid();
  return F;
}

Function *amxTileZero(Module &M, const TargetInfo &T) {
  bool New;
  Function *F = amxFunction(M, T, "tilezero", {Type::getInt32Ty(M.getContext())}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *S = B.CreateThreadLocalAddress(amxState(M)), *Tile = F->getArg(0);
  amxNeedConfig(B, S);
  amxTrapIf(B, B.CreateICmpEQ(amxRows(B, S, Tile), B.getInt32(0)));
  if (!amxMut(161))
    amxForget(B, S, Tile);
  amxZero(B, amxTileAt(B, S, Tile), AmxTile);
  amxSetStartRow(B, S);
  B.CreateRetVoid();
  return F;
}

// TILELOADD (the T1 form is the same) and TILESTORED: tile, base, stride.
Function *amxMove(Module &M, const TargetInfo &T, bool Load) {
  LLVMContext &C = M.getContext();
  Type *Word = M.getDataLayout().getIntPtrType(C);
  bool New;
  Function *F = amxFunction(M, T, Load ? "tileloadd" : "tilestored",
                            {Type::getInt32Ty(C), PointerType::getUnqual(C), Word}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *S = B.CreateThreadLocalAddress(amxState(M));
  Value *Tile = F->getArg(0), *Base = F->getArg(1), *Stride = F->getArg(2);
  amxNeedConfig(B, S);
  Value *Rows = amxRows(B, S, Tile), *Colsb = amxColsb(B, S, Tile), *Start = amxByte(B, S, AmxCfg + 1);
  // an unused tile has rows 0, so start_row >= rows covers it
  amxTrapIf(B, B.CreateICmpNE(B.CreateAnd(Colsb, B.getInt32(3)), B.getInt32(0)));
  amxTrapIf(B, B.CreateICmpUGE(Start, Rows));
  if (Load && !amxMut(160) && !amxMut(162))
    amxForget(B, S, Tile);
  Value *Data = amxTileAt(B, S, Tile);
  amxLoop(B, amxMut(171) ? static_cast<Value *>(B.getInt32(0)) : Start, Rows, {},
          [&](Value *R, SmallVectorImpl<Value *> &) {
            // start_row names the row a fault stops at, so that the same instruction goes on there (finding 5.8)
            if (!amxMut(197))
              B.CreateAlignedStore(B.CreateTrunc(R, B.getInt8Ty()), amxAt(B, S, AmxCfg + 1), Align(1), /*isVolatile=*/true);
            Value *Mem = amxAt(B, Base, B.CreateMul(B.CreateZExtOrTrunc(R, Word), Stride));
            Value *Row = amxAt(B, Data, B.CreateShl(R, 6));
            amxCopyRow(B, Load ? Row : Mem, Load ? Mem : Row, Colsb, Load);
          });
  if (Load && amxMut(162))
    amxForget(B, S, Tile);
  amxSetStartRow(B, S);
  B.CreateRetVoid();
  return F;
}

// ---- TDPB[SU][SU]D, kernel K1 ----------------------------------------------------------
// The second operand is split from bytes into two sets of 16-bit values once; then every dword of the first
// operand, split in the same way, is multiplied with it by pmaddwd and added with paddd. pmaddwd of values in
// [-128, 255] cannot saturate or overflow, and the sums wrap as the instruction's do.

// bytes 0 and 2 (Even) or 1 and 3 of every dword, extended to 16 bits
Value *amxHalf(IRBuilder<> &B, Value *V, bool Even, bool Signed) {
  if (amxMut(163))
    Signed = true;
  if (!Even)
    return Signed ? B.CreateAShr(V, 8) : B.CreateLShr(V, 8);
  return Signed ? B.CreateAShr(B.CreateShl(V, 8), 8) : B.CreateAnd(V, ConstantInt::get(V->getType(), 255));
}

// split(dst 2048 bytes, tile, rows)
Function *amxSplitFn(Module &M, const TargetInfo &T, bool Signed) {
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C);
  bool New;
  Function *F = amxFunction(M, T, Signed ? "split.s8" : "split.u8", {Ptr, Ptr, Type::getInt32Ty(C)}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  unsigned Bytes = amxWidth(T) / 8;
  Type *Vec = vty(B.getInt16Ty(), Bytes / 2);
  Value *Dst = F->getArg(0), *Src = F->getArg(1);
  Value *N = B.CreateMul(F->getArg(2), B.getInt32(64 / Bytes));
  amxLoop(B, B.getInt32(0), N, {}, [&](Value *I, SmallVectorImpl<Value *> &) {
    Value *Off = B.CreateMul(I, B.getInt32(Bytes));
    Value *V = B.CreateAlignedLoad(Vec, amxAt(B, Src, Off), Align(Bytes));
    B.CreateAlignedStore(amxHalf(B, V, true, Signed), amxAt(B, Dst, Off), Align(Bytes));
    B.CreateAlignedStore(amxHalf(B, V, false, Signed), amxAt(B, Dst, B.CreateAdd(Off, B.getInt32(AmxTile))), Align(Bytes));
  });
  B.CreateRetVoid();
  return F;
}

// kernel(c, a, split of b, rows of c, dwords per row of a): c += a * b. All 16 columns are computed: beyond
// colsb, b and c are zero. With Skip, a zero dword of a is not multiplied (it adds nothing, whatever the signs).
Function *amxKernel(Module &M, const TargetInfo &T, bool ASigned, bool Skip) {
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Twine(ASigned ? "dpb.s" : "dpb.u") + (Skip ? ".skip" : ""), {Ptr, Ptr, Ptr, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  unsigned Width = amxWidth(T), Bytes = Width / 8, Chunks = 64 / Bytes;
  Type *Sum = vty(I32, Width / 32), *Pairs = vty(B.getInt16Ty(), Width / 16);
  Function *Mul = swarog_compat::intrinsicDecl(&M, Width == 512   ? Intrinsic::x86_avx512_pmaddw_d_512
                                                   : Width == 256 ? Intrinsic::x86_avx2_pmadd_wd
                                                                  : Intrinsic::x86_sse2_pmadd_wd);
  Value *Cp = F->getArg(0), *Ap = F->getArg(1), *Bs = F->getArg(2), *Rows = F->getArg(3), *K = F->getArg(4);
  amxLoop(B, B.getInt32(0), Rows, {}, [&](Value *R, SmallVectorImpl<Value *> &) {
    Value *Row = B.CreateShl(R, 6);
    SmallVector<Value *, 4> Acc;
    for (unsigned V = 0; V < Chunks; ++V)
      Acc.push_back(B.CreateAlignedLoad(Sum, amxAt(B, Cp, B.CreateAdd(Row, B.getInt32(V * Bytes))), Align(Bytes)));
    Acc = amxLoop(B, B.getInt32(0), K, Acc, [&](Value *J, SmallVectorImpl<Value *> &V) {
      Value *Word = B.CreateAlignedLoad(I32, amxAt(B, Ap, B.CreateAdd(Row, B.CreateShl(J, 2))), Align(4));
      auto Multiply = [&] {
        Value *Splat = B.CreateBitCast(B.CreateVectorSplat(Width / 32, Word), Pairs);
        Value *Even = amxHalf(B, Splat, true, ASigned), *Odd = amxHalf(B, Splat, false, ASigned);
        for (unsigned N = 0; N < Chunks; ++N) {
          Value *Off = B.CreateAdd(B.CreateShl(J, 6), B.getInt32(N * Bytes));
          Value *Be = B.CreateAlignedLoad(Pairs, amxAt(B, Bs, Off), Align(Bytes));
          Value *Bo = B.CreateAlignedLoad(Pairs, amxAt(B, Bs, B.CreateAdd(Off, B.getInt32(AmxTile))), Align(Bytes));
          V[N] = B.CreateAdd(V[N], B.CreateAdd(B.CreateCall(Mul, {Even, Be}), B.CreateCall(Mul, {Odd, Bo})));
        }
      };
      if (!Skip)
        return Multiply();
      SmallVector<Value *, 4> Before(V.begin(), V.end());
      BasicBlock *From = B.GetInsertBlock();
      BasicBlock *Some = BasicBlock::Create(C, "some", F), *Merge = BasicBlock::Create(C, "merge", F);
      Value *Test = amxMut(177) ? B.CreateAnd(Word, B.getInt32(0xffff)) : Word;
      B.CreateCondBr(B.CreateICmpEQ(Test, B.getInt32(0)), Merge, Some);
      B.SetInsertPoint(Some);
      Multiply();
      BasicBlock *Done = B.GetInsertBlock();
      B.CreateBr(Merge);
      B.SetInsertPoint(Merge);
      for (unsigned N = 0; N < Chunks; ++N) {
        PHINode *P = B.CreatePHI(Sum, 2);
        P->addIncoming(Before[N], From);
        P->addIncoming(V[N], Done);
        V[N] = P;
      }
    });
    for (unsigned V = 0; V < Chunks; ++V)
      B.CreateAlignedStore(Acc[V], amxAt(B, Cp, B.CreateAdd(Row, B.getInt32(V * Bytes))), Align(Bytes));
  });
  B.CreateRetVoid();
  return F;
}

// ---- the VNNI kernel --------------------------------------------------------------------
// The width of vpdpbusd on this target, or 0. It multiplies unsigned by signed bytes and does not saturate
// (unlike vpdpbusds), so no split of b is needed:
//   sud: the operands swap their places; usd: as it is;
//   ssd: a ^ 0x80 is a + 128, so 128 * (the column sums of b) is subtracted;
//   uud: b ^ 0x80 is b - 128, so 128 * (the sum of the row of a) is added.
unsigned amxVnni(const TargetInfo &T) {
  if (amxMut(1002))
    return 0;
  if (amxWidth(T) == 512)
    return T.has("avx512vnni") ? 512 : 0;
  return amxWidth(T) == 256 && T.has("avxvnni") ? 256 : 0;
}

// kernel(c, a, b as it is, rows of c, dwords per row of a)
Function *amxVnniKernel(Module &M, const TargetInfo &T, bool ASigned, bool BSigned) {
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Twine("vnni.") + (ASigned ? "s" : "u") + (BSigned ? "s" : "u"),
                            {Ptr, Ptr, Ptr, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  unsigned Width = amxVnni(T), Bytes = Width / 8, Chunks = 64 / Bytes;
  Type *Vec = vty(I32, Width / 32);
  bool Sat = amxMut(176);
  Function *Dp = swarog_compat::intrinsicDecl(
      &M, Width == 512 ? (Sat ? Intrinsic::x86_avx512_vpdpbusds_512 : Intrinsic::x86_avx512_vpdpbusd_512)
                       : (Sat ? Intrinsic::x86_avx512_vpdpbusds_256 : Intrinsic::x86_avx512_vpdpbusd_256));
  // the operand types differ between LLVM versions (dwords or bytes)
  auto Dot = [&](Value *Acc, Value *Unsigned, Value *Signed) {
    FunctionType *Ty = Dp->getFunctionType();
    return B.CreateCall(Dp, {Acc, B.CreateBitCast(Unsigned, Ty->getParamType(1)), B.CreateBitCast(Signed, Ty->getParamType(2))});
  };
  Value *Cp = F->getArg(0), *Ap = F->getArg(1), *Bp = F->getArg(2), *Rows = F->getArg(3), *K = F->getArg(4);
  Value *Zero = Constant::getNullValue(Vec), *High = B.CreateVectorSplat(Width / 32, B.getInt32(0x80808080u));
  auto LoadB = [&](Value *J, unsigned N) {
    return B.CreateAlignedLoad(Vec, amxAt(B, Bp, B.CreateAdd(B.CreateShl(J, 6), B.getInt32(N * Bytes))), Align(Bytes));
  };
  SmallVector<Value *, 4> Columns(Chunks, Zero); // ssd: 128 * the column sums of b
  if (ASigned && BSigned)
    Columns = amxLoop(B, B.getInt32(0), K, Columns, [&](Value *J, SmallVectorImpl<Value *> &V) {
      for (unsigned N = 0; N < Chunks; ++N)
        V[N] = Dot(V[N], High, LoadB(J, N));
    });
  amxLoop(B, B.getInt32(0), Rows, {}, [&](Value *R, SmallVectorImpl<Value *> &) {
    Value *Row = B.CreateShl(R, 6);
    SmallVector<Value *, 5> Acc;
    for (unsigned N = 0; N < Chunks; ++N) {
      Value *V = B.CreateAlignedLoad(Vec, amxAt(B, Cp, B.CreateAdd(Row, B.getInt32(N * Bytes))), Align(Bytes));
      Acc.push_back(ASigned && BSigned && !amxMut(174) ? B.CreateSub(V, Columns[N]) : V);
    }
    Acc.push_back(B.getInt32(0)); // uud: the sum of the bytes of the row of a
    Acc = amxLoop(B, B.getInt32(0), K, Acc, [&](Value *J, SmallVectorImpl<Value *> &V) {
      Value *Word = B.CreateAlignedLoad(I32, amxAt(B, Ap, B.CreateAdd(Row, B.CreateShl(J, 2))), Align(4));
      Value *Splat = B.CreateVectorSplat(Width / 32, Word);
      if (!ASigned && !BSigned) {
        Value *One = B.CreateInsertElement(Constant::getNullValue(vty(I32, 4)), Word, B.getInt32(0));
        Value *Sad = B.CreateCall(swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse2_psad_bw),
                                  {B.CreateBitCast(One, vty(B.getInt8Ty(), 16)), Constant::getNullValue(vty(B.getInt8Ty(), 16))});
        V[Chunks] = B.CreateAdd(V[Chunks], B.CreateTrunc(B.CreateExtractElement(Sad, B.getInt32(0)), I32));
      }
      for (unsigned N = 0; N < Chunks; ++N) {
        Value *Bv = LoadB(J, N);
        if (ASigned && BSigned)
          V[N] = Dot(V[N], B.CreateXor(Splat, High), Bv);
        else if (ASigned)
          V[N] = Dot(V[N], Bv, Splat);
        else if (BSigned)
          V[N] = Dot(V[N], Splat, Bv);
        else
          V[N] = Dot(V[N], Splat, B.CreateXor(Bv, High));
      }
    });
    for (unsigned N = 0; N < Chunks; ++N) {
      Value *V = Acc[N];
      if (!ASigned && !BSigned && !amxMut(175))
        V = B.CreateAdd(V, B.CreateVectorSplat(Width / 32, B.CreateShl(Acc[Chunks], 7)));
      B.CreateAlignedStore(V, amxAt(B, Cp, B.CreateAdd(Row, B.getInt32(N * Bytes))), Align(Bytes));
    }
  });
  B.CreateRetVoid();
  return F;
}

// ---- which kernel --------------------------------------------------------------------------
// call(c, a, b or its split form, rows of c, dwords per row of a): the kernel of this target for one sign form;
// the pmaddwd kernels count the zero dwords of a first and choose per tile: skipping where more than a third are
// zero, which pays at every width (docs/stage6-amx.md).
void amxMultiply(IRBuilder<> &B, Module &M, const TargetInfo &T, bool ASigned, ArrayRef<Value *> Args) {
  Function *Plain = amxKernel(M, T, ASigned, false);
  if (amxMut(1000)) {
    B.CreateCall(Plain, Args);
    return;
  }
  Function *Skipping = amxKernel(M, T, ASigned, true);
  Value *A = Args[1], *Rows = Args[3], *K = Args[4];
  Type *Dwords = vty(B.getInt32Ty(), 16);
  // dwords of a beyond colsb are zero and are taken off again; the count only chooses the kernel
  Value *Count = amxLoop(B, B.getInt32(0), Rows, {Constant::getNullValue(Dwords)},
                         [&](Value *R, SmallVectorImpl<Value *> &V) {
                           Value *Row = B.CreateAlignedLoad(Dwords, amxAt(B, A, B.CreateShl(R, 6)), Align(64));
                           V[0] = B.CreateSub(V[0], B.CreateSExt(B.CreateICmpEQ(Row, Constant::getNullValue(Dwords)), Dwords));
                         })[0];
  Value *Zeros = B.CreateSub(B.CreateAddReduce(Count), B.CreateMul(Rows, B.CreateSub(B.getInt32(16), K)));
  Value *Sparse = B.CreateICmpSGT(B.CreateMul(Zeros, B.getInt32(3)), B.CreateMul(Rows, K));
  if (amxMut(1001) || amxMut(177))
    Sparse = B.getTrue();
  Function *F = B.GetInsertBlock()->getParent();
  BasicBlock *S = BasicBlock::Create(M.getContext(), "sparse", F), *D = BasicBlock::Create(M.getContext(), "dense", F);
  BasicBlock *End = BasicBlock::Create(M.getContext(), "multiplied", F);
  B.CreateCondBr(Sparse, S, D);
  B.SetInsertPoint(S);
  B.CreateCall(Skipping, Args);
  B.CreateBr(End);
  B.SetInsertPoint(D);
  B.CreateCall(Plain, Args);
  B.CreateBr(End);
  B.SetInsertPoint(End);
}

// ---- TDPBF16PS and TDPFP16PS ------------------------------------------------------------------
// Per element two running sums (the even and the odd halves of the dwords) from +0, one fused step per k; then
// even + odd; then destination + that. Round to nearest, denormal results flushed, MXCSR neither read nor
// written; BF16 denormals count as zero, FP16 denormals do not.
//
// A step is mulps + addps where that is the fused operation: the product of two such numbers is exact in float
// unless it leaves the range (amxFloatExact). Every other tile goes through double: the product is exact there,
// and rounding the sum to double and then to float does no harm (53 >= 2 * 24 + 2).
//
// Which NaN comes out is not in the manual. The order here is the one Intel SDE shows on an Intel host: in a step
// A, then B, then the sum; the even sum before the odd one; the destination before both. It has NOT been seen on a
// processor with AMX (test/amx_hw.c asks one). It is all in amxFirstNaN and its callers.

// x if x is a NaN (quieted), else Else
Value *amxFirstNaN(IRBuilder<> &B, Value *X, Value *Else) {
  auto *VT = cast<FixedVectorType>(X->getType());
  Type *I = vty(B.getInt32Ty(), VT->getNumElements());
  Value *Quiet = B.CreateBitCast(B.CreateOr(B.CreateBitCast(X, I), ConstantInt::get(I, 0x400000)), VT);
  return B.CreateSelect(B.CreateFCmpUNO(X, X), Quiet, Else);
}
// x + y with the NaN of x before that of y
Value *amxAddF(IRBuilder<> &B, Value *X, Value *Y) {
  Value *Sum = B.CreateFAdd(X, Y);
  if (amxMut(183))
    return Sum;
  return amxFirstNaN(B, X, amxFirstNaN(B, Y, Sum));
}

// The float value of one half (bits 0..15, or 16..31 with High) of every dword of V.
Value *amxHalfFloat(IRBuilder<> &B, Value *V, bool High, bool FP16) {
  auto *IT = cast<FixedVectorType>(V->getType());
  Type *FT = vty(B.getFloatTy(), IT->getNumElements());
  auto K = [&](uint32_t C) { return ConstantInt::get(IT, C); };
  if (!FP16) // BF16 is the upper half of a float
    return B.CreateBitCast(High ? B.CreateAnd(V, K(0xffff0000u)) : B.CreateShl(V, K(16)), FT);
  Value *H = High ? B.CreateLShr(V, K(16)) : B.CreateAnd(V, K(0xffff));
  Value *Sign = B.CreateShl(B.CreateAnd(H, K(0x8000)), K(16));
  Value *E = B.CreateAnd(B.CreateLShr(H, K(10)), K(31)), *Frac = B.CreateAnd(H, K(1023));
  Value *Normal = B.CreateOr(B.CreateShl(B.CreateAdd(E, K(112)), K(23)), B.CreateShl(Frac, K(13)));
  Value *Special = B.CreateOr(K(0x7f800000), B.CreateShl(Frac, K(13)));
  // a denormal half is Frac * 2^-24, a normal float: exact, and no denormal on the way
  Value *Tiny = B.CreateBitCast(B.CreateFMul(B.CreateSIToFP(Frac, FT), ConstantFP::get(FT, 0x1p-24)), IT);
  Value *Bits = B.CreateSelect(B.CreateICmpEQ(E, K(0)), Tiny, B.CreateSelect(B.CreateICmpEQ(E, K(31)), Special, Normal));
  return B.CreateBitCast(B.CreateOr(Sign, Bits), FT);
}

// split(dst 2048 bytes, tile, rows): the even elements as floats, then the odd ones.
Function *amxSplitFloatFn(Module &M, const TargetInfo &T, bool FP16) {
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C);
  bool New;
  Function *F = amxFunction(M, T, FP16 ? "split.fp16" : "split.bf16", {Ptr, Ptr, Type::getInt32Ty(C)}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  unsigned Bytes = amxWidth(T) / 8;
  Type *Vec = vty(B.getInt32Ty(), Bytes / 4);
  Value *Dst = F->getArg(0), *Src = F->getArg(1);
  amxLoop(B, B.getInt32(0), B.CreateMul(F->getArg(2), B.getInt32(64 / Bytes)), {}, [&](Value *I, SmallVectorImpl<Value *> &) {
    Value *Off = B.CreateMul(I, B.getInt32(Bytes));
    Value *V = B.CreateAlignedLoad(Vec, amxAt(B, Src, Off), Align(Bytes));
    B.CreateAlignedStore(amxHalfFloat(B, V, false, FP16), amxAt(B, Dst, Off), Align(Bytes));
    B.CreateAlignedStore(amxHalfFloat(B, V, true, FP16), amxAt(B, Dst, B.CreateAdd(Off, B.getInt32(AmxTile))), Align(Bytes));
  });
  B.CreateRetVoid();
  return F;
}

// kernel(c, a, split of b, rows of c, dwords per row of a, columns): the arithmetic alone. It must run under the
// MXCSR set by the caller, so it is never inlined into the function that sets it.
// Form: 0 BF16, 1 FP16, 2 and 3 the real and imaginary part of the complex FP16 product (tcmmrlfp16ps,
// tcmmimfp16ps: elements are (real, imaginary) pairs; the two sums are the two terms of the part).
constexpr const char *AmxFormName[] = {"bf16", "fp16", "cmmrl", "cmmim"};

Function *amxFloatKernel(Module &M, const TargetInfo &T, int Form, bool Exact) {
  bool FP16 = Form != 0;
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Twine(AmxFormName[Form]) + (Exact ? ".exact" : ".fast"),
                            {Ptr, Ptr, Ptr, I32, I32, I32}, New);
  if (!New)
    return F;
  F->addFnAttr(Attribute::NoInline);
  IRBuilder<> B(&F->getEntryBlock());
  unsigned Width = amxWidth(T), Bytes = Width / 8, Lanes = Width / 32, Chunks = 64 / Bytes;
  Type *Flt = vty(B.getFloatTy(), Lanes), *Dbl = vty(B.getDoubleTy(), Lanes);
  Value *Cp = F->getArg(0), *Ap = F->getArg(1), *Bs = F->getArg(2), *Rows = F->getArg(3), *K = F->getArg(4),
        *Cols = F->getArg(5);
  // one step of a running sum: Sum + X * Y, or Sum - X * Y with Minus (a NaN keeps its own sign either way)
  auto Step = [&](Value *X, Value *Y, Value *Sum, bool Minus = false) -> Value * {
    if (!Exact) {
      Value *P = B.CreateFMul(X, Y);
      return Minus ? B.CreateFSub(Sum, P) : B.CreateFAdd(Sum, P);
    }
    Value *P = B.CreateFMul(B.CreateFPExt(X, Dbl), B.CreateFPExt(Y, Dbl));
    Value *V = Minus ? B.CreateFSub(B.CreateFPExt(Sum, Dbl), P) : B.CreateFAdd(P, B.CreateFPExt(Sum, Dbl));
    Value *R = B.CreateFPTrunc(V, Flt);
    Value *First = amxMut(179) ? Y : X, *Second = amxMut(179) ? X : Y;
    return amxFirstNaN(B, First, amxFirstNaN(B, Second, amxFirstNaN(B, Sum, R)));
  };
  Value *Zero = Constant::getNullValue(Flt);
  amxLoop(B, B.getInt32(0), Rows, {}, [&](Value *R, SmallVectorImpl<Value *> &) {
    Value *Row = B.CreateShl(R, 6);
    SmallVector<Value *, 8> Sums(2 * Chunks, Zero); // even sums, then odd sums
    bool OneSum = amxMut(184); // the order of VDPBF16PS: one sum from the destination, odd then even per k
    if (OneSum)
      for (unsigned N = 0; N < Chunks; ++N)
        Sums[N] = B.CreateAlignedLoad(Flt, amxAt(B, Cp, B.CreateAdd(Row, B.getInt32(N * Bytes))), Align(Bytes));
    Sums = amxLoop(B, B.getInt32(0), K, Sums, [&](Value *J, SmallVectorImpl<Value *> &V) {
      Value *Word = B.CreateAlignedLoad(I32, amxAt(B, Ap, B.CreateAdd(Row, B.CreateShl(J, 2))), Align(4));
      Value *Splat = B.CreateVectorSplat(Lanes, Word);
      Value *Ae = amxHalfFloat(B, Splat, false, FP16), *Ao = amxHalfFloat(B, Splat, true, FP16);
      for (unsigned N = 0; N < Chunks; ++N) {
        Value *Off = B.CreateAdd(B.CreateShl(J, 6), B.getInt32(N * Bytes));
        Value *Be = B.CreateAlignedLoad(Flt, amxAt(B, Bs, Off), Align(Bytes));
        Value *Bo = B.CreateAlignedLoad(Flt, amxAt(B, Bs, B.CreateAdd(Off, B.getInt32(AmxTile))), Align(Bytes));
        if (OneSum) {
          V[N] = Step(Ae, Be, Step(Ao, Bo, V[N]));
        } else {
          // imaginary part: a.re * b.im, then a.im * b.re; real part: a.re * b.re, then minus a.im * b.im
          bool Cross = Form == 3 && !amxMut(187);
          V[N] = Step(Ae, Cross ? Bo : Be, V[N]);
          V[Chunks + N] = Step(Ao, Cross ? Be : Bo, V[Chunks + N], Form == 2 && !amxMut(186));
        }
      }
    });
    for (unsigned N = 0; N < Chunks; ++N) {
      Value *At = amxAt(B, Cp, B.CreateAdd(Row, B.getInt32(N * Bytes)));
      Value *Res = OneSum ? Sums[N]
                          : amxAddF(B, B.CreateAlignedLoad(Flt, At, Align(Bytes)), amxAddF(B, Sums[N], Sums[Chunks + N]));
      // Columns beyond colsb stay zero (0 * Inf there would be a NaN): the invariant of the tiles. No instruction
      // can see them (stores and movrow take colsb bytes), so no test can either.
      SmallVector<Constant *, 16> Index;
      for (unsigned L = 0; L < Lanes; ++L)
        Index.push_back(B.getInt32(N * Lanes + L));
      Value *Inside = B.CreateICmpULT(ConstantVector::get(Index), B.CreateVectorSplat(Lanes, Cols));
      Res = B.CreateSelect(Inside, Res, Zero);
      B.CreateAlignedStore(Res, At, Align(Bytes));
    }
  });
  B.CreateRetVoid();
  return F;
}

// May the whole tile use mulps + addps? BF16: no Inf and no NaN, and with the biased exponents of the numbers that
// count (not zero, not denormal) lowest(a) + lowest(b) >= 128 and highest(a) + highest(b) <= 380: every product is
// then a normal float. FP16: no Inf and no NaN (every product of finite halves is a normal float or zero).
// Lowest and highest exponent of the elements in Rows rows of the tile at Data. All 16 dwords of a row are looked
// at, which can only make the answer more careful.
std::pair<Value *, Value *> amxExponents(IRBuilder<> &B, Value *Data, Value *Rows, bool FP16) {
  Type *Vec = vty(B.getInt16Ty(), 32);
  auto K = [&](unsigned C) { return ConstantInt::get(Vec, C); };
  auto Found = amxLoop(B, B.getInt32(0), Rows, {K(255), K(0)}, [&](Value *R, SmallVectorImpl<Value *> &V) {
    Value *Row = B.CreateAlignedLoad(Vec, amxAt(B, Data, B.CreateShl(R, 6)), Align(64));
    Value *E = B.CreateAnd(B.CreateLShr(Row, K(FP16 ? 10 : 7)), K(FP16 ? 31 : 255));
    Value *Low = B.CreateSelect(B.CreateICmpEQ(E, K(0)), K(255), E);
    V[0] = B.CreateSelect(B.CreateICmpULT(Low, V[0]), Low, V[0]);
    V[1] = B.CreateSelect(B.CreateICmpUGT(E, V[1]), E, V[1]);
  });
  auto Wide = [&](Value *V) { return B.CreateZExt(V, B.getInt32Ty()); };
  return {Wide(B.CreateIntMinReduce(Found[0], false)), Wide(B.CreateIntMaxReduce(Found[1], false))};
}

// c += a * b in binary floating point: A is the first operand's tile, Split the split form of the second.
// Sets MXCSR (round to nearest, FTZ, DAZ, everything masked), chooses the arithmetic and puts MXCSR back, which
// also drops the flags the arithmetic raised.
void amxFloatMultiply(IRBuilder<> &B, Module &M, const TargetInfo &T, int Form, Value *Cp, Value *Ap, Value *Raw,
                      Value *Split, Value *Rows, Value *K, Value *Cols) {
  bool FP16 = Form != 0;
  LLVMContext &C = M.getContext();
  Function *F = B.GetInsertBlock()->getParent();
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  Value *Old = EB.CreateAlloca(B.getInt32Ty()), *Ours = EB.CreateAlloca(B.getInt32Ty());
  Function *Get = swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse_stmxcsr);
  Function *Set = swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse_ldmxcsr);
  B.CreateCall(Get, {Old});
  if (!amxMut(185)) {
    B.CreateStore(B.getInt32(0x9fc0), Ours);
    B.CreateCall(Set, {Ours});
  }
  auto [LoA, HiA] = amxExponents(B, Ap, Rows, FP16);
  auto [LoB, HiB] = amxExponents(B, Raw, K, FP16);
  Value *Fast = B.CreateAnd(B.CreateICmpULT(HiA, B.getInt32(FP16 ? 31 : 255)),
                            B.CreateICmpULT(HiB, B.getInt32(FP16 ? 31 : 255)));
  if (!FP16) {
    Fast = B.CreateAnd(Fast, B.CreateICmpUGE(B.CreateAdd(LoA, LoB), B.getInt32(amxMut(178) ? 120 : 128)));
    Fast = B.CreateAnd(Fast, B.CreateICmpULE(B.CreateAdd(HiA, HiB), B.getInt32(380)));
  }
  BasicBlock *Quick = BasicBlock::Create(C, "fast", F), *Slow = BasicBlock::Create(C, "exact", F);
  BasicBlock *End = BasicBlock::Create(C, "computed", F);
  B.CreateCondBr(Fast, Quick, Slow);
  for (bool Exact : {false, true}) {
    B.SetInsertPoint(Exact ? Slow : Quick);
    B.CreateCall(amxFloatKernel(M, T, Form, Exact), {Cp, Ap, Split, Rows, K, Cols});
    B.CreateBr(End);
  }
  B.SetInsertPoint(End);
  if (!amxMut(180))
    B.CreateCall(Set, {Old});
}

// What every product requires of its three tiles; returns rows of c, rows of b and colsb of c.
std::array<Value *, 3> amxCheckProduct(IRBuilder<> &B, Value *S, Value *D, Value *A, Value *Bt) {
  amxNeedConfig(B, S);
  amxTrapIf(B, B.CreateOr(B.CreateICmpEQ(D, A), B.CreateOr(B.CreateICmpEQ(D, Bt), B.CreateICmpEQ(A, Bt))));
  Value *Rd = amxRows(B, S, D), *Ra = amxRows(B, S, A), *Rb = amxRows(B, S, Bt);
  Value *Cd = amxColsb(B, S, D), *Ca = amxColsb(B, S, A), *Cb = amxColsb(B, S, Bt);
  Value *Bad = B.CreateOr(B.CreateICmpEQ(Rd, B.getInt32(0)), B.CreateICmpEQ(Rb, B.getInt32(0)));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(B.CreateAnd(B.CreateOr(Cd, B.CreateOr(Ca, Cb)), B.getInt32(3)), B.getInt32(0)));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(Rd, Ra));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(Cd, Cb));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(B.CreateLShr(Ca, 2), Rb));
  amxTrapIf(B, Bad);
  return {Rd, Rb, Cd};
}

// The floating-point products on the tile state: (destination, first, second).
constexpr const char *AmxFloatOp[] = {"tdpbf16ps", "tdpfp16ps", "tcmmrlfp16ps", "tcmmimfp16ps"};

Function *amxDpFloat(Module &M, const TargetInfo &T, int Form) {
  bool FP16 = Form != 0;
  LLVMContext &C = M.getContext();
  Type *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, AmxFloatOp[Form], {I32, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *S = B.CreateThreadLocalAddress(amxState(M));
  Value *D = F->getArg(0), *A = F->getArg(1), *Bt = F->getArg(2);
  std::array<Value *, 3> Shape = amxCheckProduct(B, S, D, A, Bt);
  Value *Rd = Shape[0], *Rb = Shape[1], *Cd = Shape[2];
  amxForget(B, S, D);
  Value *Sp = amxAt(B, S, B.CreateAdd(B.getInt32(AmxSplitData), B.CreateMul(Bt, B.getInt32(AmxSplitStride))));
  Value *KindPtr = amxAt(B, S, B.CreateAdd(Bt, B.getInt32(AmxKind)));
  unsigned Want = FP16 ? AmxSplitFP16 : AmxSplitBF16;
  Value *Kind = B.CreateLoad(B.getInt8Ty(), KindPtr);
  Value *Stale = amxMut(182) ? B.CreateICmpEQ(Kind, B.getInt8(0)) : B.CreateICmpNE(Kind, B.getInt8(Want));
  Function *Split = amxSplitFloatFn(M, T, FP16);
  amxIf(B, Stale, [&] {
    B.CreateCall(Split, {Sp, amxTileAt(B, S, Bt), Rb});
    amxFence(B);
    B.CreateAlignedStore(B.getInt8(Want), KindPtr, Align(1), true);
  });
  amxFloatMultiply(B, M, T, Form, amxTileAt(B, S, D), amxTileAt(B, S, A), amxTileAt(B, S, Bt), Sp, Rd, Rb,
                   B.CreateLShr(Cd, 2));
  amxSetStartRow(B, S);
  B.CreateRetVoid();
  return F;
}

// The same on values: (result = a copy of c, a, b, rows, colsb of c, colsb of a).
Function *amxDpFloatValue(Module &M, const TargetInfo &T, int Form) {
  bool FP16 = Form != 0;
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Twine("value.") + AmxFloatOp[Form], {Ptr, Ptr, Ptr, I32, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  AllocaInst *Sp = B.CreateAlloca(ArrayType::get(B.getInt8Ty(), 2048));
  Sp->setAlignment(Align(64));
  Value *Rows = F->getArg(3), *Colsb = F->getArg(4), *ColsbA = F->getArg(5);
  amxCheckShape(B, Rows, Colsb);
  amxTrapIf(B, B.CreateICmpUGT(B.CreateSub(ColsbA, B.getInt32(1)), B.getInt32(63)));
  amxTrapIf(B, B.CreateICmpNE(B.CreateAnd(ColsbA, B.getInt32(3)), B.getInt32(0)));
  Value *K = B.CreateLShr(ColsbA, 2);
  B.CreateCall(amxSplitFloatFn(M, T, FP16), {Sp, F->getArg(2), K});
  amxFloatMultiply(B, M, T, Form, F->getArg(0), F->getArg(1), F->getArg(2), Sp, Rows, K, B.CreateLShr(Colsb, 2));
  B.CreateRetVoid();
  return F;
}

// The product on the tile state: (destination, first, second).
Function *amxDp(Module &M, const TargetInfo &T, bool ASigned, bool BSigned) {
  LLVMContext &C = M.getContext();
  Type *I32 = Type::getInt32Ty(C);
  bool New;
  unsigned Vnni = amxVnni(T);
  Function *F = amxFunction(M, T, Twine("tdpb") + (ASigned ? "s" : "u") + (BSigned ? "s" : "u") + "d" + (Vnni ? ".vnni" : ""),
                            {I32, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *S = B.CreateThreadLocalAddress(amxState(M));
  Value *D = F->getArg(0), *A = F->getArg(1), *Bt = F->getArg(2);
  amxNeedConfig(B, S);
  amxTrapIf(B, B.CreateOr(B.CreateICmpEQ(D, A), B.CreateOr(B.CreateICmpEQ(D, Bt), B.CreateICmpEQ(A, Bt))));
  Value *Rd = amxRows(B, S, D), *Ra = amxRows(B, S, A), *Rb = amxRows(B, S, Bt);
  Value *Cd = amxColsb(B, S, D), *Ca = amxColsb(B, S, A), *Cb = amxColsb(B, S, Bt);
  Value *Bad = B.CreateOr(B.CreateICmpEQ(Rd, B.getInt32(0)), B.CreateICmpEQ(Rb, B.getInt32(0)));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(B.CreateAnd(B.CreateOr(Cd, B.CreateOr(Ca, Cb)), B.getInt32(3)), B.getInt32(0)));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(Rd, Ra));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(Cd, Cb));
  Bad = B.CreateOr(Bad, B.CreateICmpNE(B.CreateLShr(Ca, 2), Rb));
  amxTrapIf(B, Bad);
  if (!amxMut(161))
    amxForget(B, S, D);
  if (Vnni) { // no split form: the second operand is read as it is
    B.CreateCall(amxVnniKernel(M, T, ASigned, BSigned), {amxTileAt(B, S, D), amxTileAt(B, S, A), amxTileAt(B, S, Bt), Rd, Rb});
    amxSetStartRow(B, S);
    B.CreateRetVoid();
    return F;
  }
  Value *Sp = amxAt(B, S, B.CreateAdd(B.getInt32(AmxSplitData), B.CreateMul(Bt, B.getInt32(AmxSplitStride))));
  Value *KindPtr = amxAt(B, S, B.CreateAdd(Bt, B.getInt32(AmxKind)));
  unsigned Want = BSigned ? AmxSplitS8 : AmxSplitU8;
  Value *Kind = B.CreateLoad(B.getInt8Ty(), KindPtr);
  // mutation 172: any valid split form is taken for the one that is wanted
  Value *Stale = amxMut(172) ? B.CreateICmpEQ(Kind, B.getInt8(0)) : B.CreateICmpNE(Kind, B.getInt8(Want));
  Function *Split = amxSplitFn(M, T, BSigned);
  amxIf(B, Stale, [&] {
    B.CreateCall(Split, {Sp, amxTileAt(B, S, Bt), Rb});
    amxFence(B);
    B.CreateAlignedStore(B.getInt8(Want), KindPtr, Align(1), true);
  });
  amxMultiply(B, M, T, ASigned, {amxTileAt(B, S, D), amxTileAt(B, S, A), Sp, Rd, Rb});
  amxSetStartRow(B, S);
  B.CreateRetVoid();
  return F;
}

// ---- the __tile_* family: tiles are values with shapes, no thread state ------------------
// (tile 1024 bytes, base, stride, rows, colsb)
Function *amxMoveValue(Module &M, const TargetInfo &T, bool Load) {
  LLVMContext &C = M.getContext();
  Type *Word = M.getDataLayout().getIntPtrType(C), *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Load ? "value.load" : "value.store", {Ptr, Ptr, Word, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *Data = F->getArg(0), *Base = F->getArg(1), *Stride = F->getArg(2), *Rows = F->getArg(3), *Colsb = F->getArg(4);
  amxCheckShape(B, Rows, Colsb);
  if (Load)
    amxZero(B, Data, AmxTile);
  amxLoop(B, B.getInt32(0), Rows, {}, [&](Value *R, SmallVectorImpl<Value *> &) {
    Value *Mem = amxAt(B, Base, B.CreateMul(B.CreateZExtOrTrunc(R, Word), Stride));
    Value *Row = amxAt(B, Data, B.CreateShl(R, 6));
    amxCopyRow(B, Load ? Row : Mem, Load ? Mem : Row, Colsb, Load);
  });
  B.CreateRetVoid();
  return F;
}

// (result = a copy of c, a, b, rows, colsb of c, colsb of a)
Function *amxDpValue(Module &M, const TargetInfo &T, bool ASigned, bool BSigned) {
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  unsigned Vnni = amxVnni(T);
  Function *F = amxFunction(M, T, Twine("value.tdpb") + (ASigned ? "s" : "u") + (BSigned ? "s" : "u") + "d" + (Vnni ? ".vnni" : ""),
                            {Ptr, Ptr, Ptr, I32, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  AllocaInst *Sp = B.CreateAlloca(ArrayType::get(B.getInt8Ty(), 2048));
  Sp->setAlignment(Align(64));
  Value *Rows = F->getArg(3), *Colsb = F->getArg(4), *ColsbA = F->getArg(5);
  amxCheckShape(B, Rows, Colsb);
  amxTrapIf(B, B.CreateICmpUGT(B.CreateSub(ColsbA, B.getInt32(1)), B.getInt32(63)));
  amxTrapIf(B, B.CreateICmpNE(B.CreateAnd(ColsbA, B.getInt32(3)), B.getInt32(0)));
  Value *K = B.CreateLShr(ColsbA, 2);
  if (Vnni) {
    B.CreateCall(amxVnniKernel(M, T, ASigned, BSigned), {F->getArg(0), F->getArg(1), F->getArg(2), Rows, K});
  } else {
    B.CreateCall(amxSplitFn(M, T, BSigned), {Sp, F->getArg(2), K});
    amxMultiply(B, M, T, ASigned, {F->getArg(0), F->getArg(1), Sp, Rows, K});
  }
  B.CreateRetVoid();
  return F;
}

// ---- TILEMOVROW and TCVTROW* (AMX-AVX512, LLVM 23) ---------------------------------------------
// One row of a tile as a 512-bit value, converted. A row index of rows or more is #GP (so are bits 16..31, which
// select a further 64 bytes of a row that has none). The conversions round to nearest even whatever MXCSR says
// and raise no flag; float to BF16 takes denormals as zero.
enum class AmxRow { Move, D2Ps, Bf16High, Bf16Low, PhHigh, PhLow };

// out[0..15] = the row, converted. Inside: which dwords are within colsb.
Function *amxRowConvert(Module &M, const TargetInfo &T, AmxRow Op) {
  static const char *const Name[] = {"row.move", "row.d2ps", "row.ps2bf16h", "row.ps2bf16l", "row.ps2phh", "row.ps2phl"};
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Name[(int)Op], {Ptr, Ptr, I32}, New);
  if (!New)
    return F;
  F->addFnAttr(Attribute::NoInline); // d2ps runs under the MXCSR its caller sets
  IRBuilder<> B(&F->getEntryBlock());
  Type *Vec = vty(I32, 16), *Flt = vty(B.getFloatTy(), 16);
  auto K = [&](uint32_t V) { return ConstantInt::get(Vec, V); };
  Value *Out = F->getArg(0), *V = B.CreateAlignedLoad(Vec, F->getArg(1), Align(64));
  SmallVector<Constant *, 16> Index;
  for (unsigned L = 0; L < 16; ++L)
    Index.push_back(B.getInt32(L));
  V = B.CreateSelect(B.CreateICmpULT(ConstantVector::get(Index), B.CreateVectorSplat(16, F->getArg(2))), V, K(0));
  Value *R = V;
  if (Op == AmxRow::D2Ps) {
    R = B.CreateBitCast(B.CreateSIToFP(V, Flt), Vec);
  } else if (Op == AmxRow::Bf16High || Op == AmxRow::Bf16Low) {
    Value *Nan = B.CreateICmpUGT(B.CreateAnd(V, K(0x7fffffff)), K(0x7f800000));
    Value *Den = B.CreateICmpEQ(B.CreateAnd(V, K(0x7f800000)), K(0));
    Value *Odd = B.CreateAnd(B.CreateLShr(V, K(16)), K(1));
    Value *Up = amxMut(190) ? static_cast<Value *>(K(0x8000)) : B.CreateAdd(K(0x7fff), Odd);
    R = B.CreateLShr(B.CreateAdd(V, Up), K(16));
    R = B.CreateSelect(Nan, B.CreateOr(B.CreateLShr(V, K(16)), K(0x40)), R);
    R = B.CreateSelect(Den, B.CreateAnd(B.CreateLShr(V, K(16)), K(0x8000)), R);
  } else if (Op == AmxRow::PhHigh || Op == AmxRow::PhLow) {
    Value *Sign = B.CreateAnd(B.CreateLShr(V, K(16)), K(0x8000)), *A = B.CreateAnd(V, K(0x7fffffff));
    Value *E = B.CreateLShr(A, K(23));
    Value *Normal = B.CreateLShr(
        B.CreateAdd(B.CreateSub(A, K(0x38000000)), B.CreateAdd(K(0xfff), B.CreateAnd(B.CreateLShr(A, K(13)), K(1)))), K(13));
    // a half denormal: the value in units of 2^-24, ties to even
    Value *Mant = B.CreateOr(B.CreateAnd(A, K(0x7fffff)), K(0x800000));
    Value *Ok = B.CreateAnd(B.CreateICmpUGE(E, K(102)), B.CreateICmpULE(E, K(112)));
    Value *Sh = B.CreateSelect(Ok, B.CreateSub(K(126), E), K(24));
    Value *Half = B.CreateSub(B.CreateShl(K(1), B.CreateSub(Sh, K(1))), K(1));
    Value *Tie = B.CreateAnd(B.CreateLShr(Mant, Sh), K(1));
    Value *Tiny = B.CreateLShr(B.CreateAdd(Mant, B.CreateAdd(Half, Tie)), Sh);
    Tiny = B.CreateSelect(B.CreateICmpULT(E, K(102)), K(0), Tiny);
    R = B.CreateSelect(B.CreateICmpULT(A, K(0x38800000)), Tiny, Normal);
    R = B.CreateSelect(B.CreateICmpUGE(A, K(0x477ff000)), K(0x7c00), R);
    Value *Payload = B.CreateOr(K(0x7e00), B.CreateAnd(B.CreateLShr(A, K(13)), K(0x3ff)));
    R = B.CreateSelect(B.CreateICmpUGT(A, K(0x7f800000)), Payload, R);
    R = B.CreateOr(R, Sign);
  }
  if (Op == AmxRow::Bf16High || Op == AmxRow::PhHigh)
    R = B.CreateShl(R, K(amxMut(191) ? 0 : 16));
  B.CreateAlignedStore(R, Out, Align(64));
  B.CreateRetVoid();
  return F;
}

// #GP, as ldtilecfg raises it
void amxGpIf(IRBuilder<> &B, Value *Cond) {
  amxIf(B, Cond, [&] {
    Function *F = B.GetInsertBlock()->getParent();
    BasicBlock *Halt = BasicBlock::Create(B.getContext(), "gp", F);
    B.CreateBr(Halt);
    B.SetInsertPoint(Halt);
    B.CreateCall(InlineAsm::get(FunctionType::get(B.getVoidTy(), false), "hlt", "~{dirflag},~{fpsr},~{flags}", true));
    B.CreateBr(Halt);
  });
}

// Converts the row at Data (64 bytes a row) into Out, under MXCSR 0x1f80 where the conversion reads it.
void amxRowInto(IRBuilder<> &B, Module &M, const TargetInfo &T, AmxRow Op, Value *Out, Value *Data, Value *Row, Value *Colsb) {
  Value *At = amxAt(B, Data, B.CreateShl(Row, 6));
  Value *Dwords = B.CreateLShr(Colsb, 2);
  if (Op != AmxRow::D2Ps || amxMut(192)) {
    B.CreateCall(amxRowConvert(M, T, Op), {Out, At, Dwords});
    return;
  }
  Function *F = B.GetInsertBlock()->getParent();
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  Value *Old = EB.CreateAlloca(B.getInt32Ty()), *Ours = EB.CreateAlloca(B.getInt32Ty());
  B.CreateCall(swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse_stmxcsr), {Old});
  B.CreateStore(B.getInt32(0x1f80), Ours);
  B.CreateCall(swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse_ldmxcsr), {Ours});
  B.CreateCall(amxRowConvert(M, T, Op), {Out, At, Dwords});
  B.CreateCall(swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse_ldmxcsr), {Old});
}

// on the tile state: (out, tile, row)
Function *amxRowState(Module &M, const TargetInfo &T, AmxRow Op) {
  static const char *const Name[] = {"tilemovrow", "tcvtrowd2ps", "tcvtrowps2bf16h", "tcvtrowps2bf16l", "tcvtrowps2phh",
                                     "tcvtrowps2phl"};
  LLVMContext &C = M.getContext();
  Type *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Name[(int)Op], {PointerType::getUnqual(C), I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *S = B.CreateThreadLocalAddress(amxState(M));
  Value *Out = F->getArg(0), *Tile = F->getArg(1), *Row = F->getArg(2);
  amxNeedConfig(B, S);
  Value *Rows = amxRows(B, S, Tile), *Colsb = amxColsb(B, S, Tile);
  amxTrapIf(B, B.CreateICmpEQ(Rows, B.getInt32(0)));
  amxTrapIf(B, B.CreateICmpNE(B.CreateAnd(Colsb, B.getInt32(3)), B.getInt32(0)));
  amxGpIf(B, B.CreateICmpUGE(Row, Rows));
  amxRowInto(B, M, T, Op, Out, amxTileAt(B, S, Tile), Row, Colsb);
  amxSetStartRow(B, S);
  B.CreateRetVoid();
  return F;
}

// on a value: (out, tile data, row, rows, colsb)
Function *amxRowValue(Module &M, const TargetInfo &T, AmxRow Op) {
  static const char *const Name[] = {"value.tilemovrow", "value.tcvtrowd2ps", "value.tcvtrowps2bf16h",
                                     "value.tcvtrowps2bf16l", "value.tcvtrowps2phh", "value.tcvtrowps2phl"};
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Name[(int)Op], {Ptr, Ptr, I32, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  amxCheckShape(B, F->getArg(3), F->getArg(4));
  amxGpIf(B, B.CreateICmpUGE(F->getArg(2), F->getArg(3)));
  amxRowInto(B, M, T, Op, F->getArg(0), F->getArg(1), F->getArg(2), F->getArg(4));
  B.CreateRetVoid();
  return F;
}

// A call of fn(out, ...) in place of an instruction with a 512-bit result.
Value *amxRowResult(IRBuilder<> &B, Function *F, Function *Fn, ArrayRef<Value *> Args, Type *Result) {
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  AllocaInst *Out = EB.CreateAlloca(vty(EB.getInt32Ty(), 16));
  Out->setAlignment(Align(64));
  SmallVector<Value *, 5> All{Out};
  All.append(Args.begin(), Args.end());
  B.CreateCall(Fn, All);
  return B.CreateBitCast(B.CreateAlignedLoad(vty(B.getInt32Ty(), 16), Out, Align(64)), Result);
}

// AmxRow of a name such as "tcvtrowps2bf16hi.internal"
AmxRow amxRowOp(StringRef N) {
  if (N.starts_with("tilemovrow"))
    return AmxRow::Move;
  if (N.starts_with("tcvtrowd2ps"))
    return AmxRow::D2Ps;
  if (N.starts_with("tcvtrowps2bf16"))
    return N[14] == 'h' ? AmxRow::Bf16High : AmxRow::Bf16Low;
  return N.starts_with("tcvtrowps2phh") ? AmxRow::PhHigh : AmxRow::PhLow;
}

// ---- TDPBF8PS, TDPBHF8PS, TDPHBF8PS, TDPHF8PS (AMX-FP8, LLVM 23) ------------------------------
// Per element the 4 * K products of 8-bit floats are summed exactly, the sum is rounded to float once, and that is
// added to the destination (RNE, denormals zero and flushed, MXCSR neither read nor written). Every NaN, whatever
// it came from, is the default NaN; a zero sum is +0. Not in the manual read for this pass: established against
// Intel SDE 10.17 -dmr (docs/stage6-amx.md).
//
// A value is HF8 (E4M3: no infinity, NaN x1111111, largest 448) or BF8 (E5M2, as half). A product is exact in
// float. The sum is exact as two doubles: products below 64 are multiples of 2^-32 and sum to less than 2^12, the
// others are multiples of 1/2 and sum to less than 2^38. TwoSum of the two and rounding to odd make the step to
// float a single rounding (53 >= 24 + 2).
constexpr const char *AmxFp8Name[] = {"tdpbf8ps", "tdpbhf8ps", "tdphbf8ps", "tdphf8ps"};
bool amxFp8LeftBf8(int Form) { return Form == 0 || Form == 1; }
bool amxFp8RightBf8(int Form) { return Form == 0 || Form == 2; }

// byte Byte of every dword of V as a float
Value *amxFp8Float(IRBuilder<> &B, Value *V, unsigned Byte, bool BF8) {
  auto *IT = cast<FixedVectorType>(V->getType());
  Type *FT = vty(B.getFloatTy(), IT->getNumElements());
  auto K = [&](uint32_t C) { return ConstantInt::get(IT, C); };
  Value *X = B.CreateAnd(B.CreateLShr(V, K(8 * Byte)), K(255));
  unsigned Mant = BF8 ? 2 : 3;
  Value *Sign = B.CreateShl(B.CreateAnd(X, K(0x80)), K(24));
  Value *E = B.CreateAnd(B.CreateLShr(X, K(Mant)), K(BF8 ? 31 : 15)), *Frac = B.CreateAnd(X, K((1u << Mant) - 1));
  Value *Moved = B.CreateShl(Frac, K(23 - Mant));
  Value *Normal = B.CreateOr(B.CreateShl(B.CreateAdd(E, K(BF8 ? 112 : 120)), K(23)), Moved);
  Value *Tiny = B.CreateBitCast(B.CreateFMul(B.CreateSIToFP(Frac, FT), ConstantFP::get(FT, BF8 ? 0x1p-16 : 0x1p-9)), IT);
  Value *Bits = B.CreateSelect(B.CreateICmpEQ(E, K(0)), Tiny, Normal);
  Value *Special = BF8 ? B.CreateICmpEQ(E, K(31)) : B.CreateICmpEQ(B.CreateAnd(X, K(127)), K(127));
  Value *Other = BF8 ? B.CreateOr(K(0x7f800000), Moved) : static_cast<Value *>(K(0x7fc00000));
  Bits = B.CreateSelect(Special, Other, Bits);
  return B.CreateBitCast(B.CreateOr(Sign, Bits), FT);
}

// kernel(c, a, b, rows of c, dwords per row of a, columns): the arithmetic, under the MXCSR of the caller
Function *amxFp8Kernel(Module &M, const TargetInfo &T, int Form) {
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Twine("fp8.") + AmxFp8Name[Form], {Ptr, Ptr, Ptr, I32, I32, I32}, New);
  if (!New)
    return F;
  F->addFnAttr(Attribute::NoInline);
  IRBuilder<> B(&F->getEntryBlock());
  unsigned Width = amxWidth(T), Bytes = Width / 8, Lanes = Width / 32, Chunks = 64 / Bytes;
  Type *Int = vty(I32, Lanes), *Flt = vty(B.getFloatTy(), Lanes), *Dbl = vty(B.getDoubleTy(), Lanes);
  Type *Long = vty(B.getInt64Ty(), Lanes);
  bool LeftBf8 = amxFp8LeftBf8(Form), RightBf8 = amxFp8RightBf8(Form);
  if (amxMut(195) && LeftBf8 != RightBf8)
    std::swap(LeftBf8, RightBf8);
  Value *Cp = F->getArg(0), *Ap = F->getArg(1), *Bp = F->getArg(2), *Rows = F->getArg(3), *K = F->getArg(4),
        *Cols = F->getArg(5);
  Value *Zero = Constant::getNullValue(Dbl);
  auto Magnitude = [&](Value *V) {
    return B.CreateBitCast(B.CreateAnd(B.CreateBitCast(V, Long), ConstantInt::get(Long, ~(1ull << 63))), Dbl);
  };
  amxLoop(B, B.getInt32(0), Rows, {}, [&](Value *R, SmallVectorImpl<Value *> &) {
    Value *Row = B.CreateShl(R, 6);
    SmallVector<Value *, 8> Sums(2 * Chunks, Zero); // large products, then small ones
    Sums = amxLoop(B, B.getInt32(0), K, Sums, [&](Value *J, SmallVectorImpl<Value *> &V) {
      Value *Word = B.CreateAlignedLoad(I32, amxAt(B, Ap, B.CreateAdd(Row, B.CreateShl(J, 2))), Align(4));
      Value *Splat = B.CreateVectorSplat(Lanes, Word);
      Value *Left[4];
      for (unsigned Q = 0; Q < 4; ++Q)
        Left[Q] = amxFp8Float(B, Splat, Q, LeftBf8);
      for (unsigned N = 0; N < Chunks; ++N) {
        Value *Right =
            B.CreateAlignedLoad(Int, amxAt(B, Bp, B.CreateAdd(B.CreateShl(J, 6), B.getInt32(N * Bytes))), Align(Bytes));
        for (unsigned Q = 0; Q < 4; ++Q) {
          Value *P = B.CreateFPExt(B.CreateFMul(Left[Q], amxFp8Float(B, Right, Q, RightBf8)), Dbl);
          Value *Small = B.CreateFCmpOLT(Magnitude(P), ConstantFP::get(Dbl, 64.0));
          if (amxMut(193))
            Small = B.CreateVectorSplat(Lanes, B.getFalse()); // one double for everything
          V[N] = B.CreateFAdd(V[N], B.CreateSelect(Small, Zero, P));
          V[Chunks + N] = B.CreateFAdd(V[Chunks + N], B.CreateSelect(Small, P, Zero));
        }
      }
    });
    for (unsigned N = 0; N < Chunks; ++N) {
      Value *Hi = Sums[N], *Lo = Sums[Chunks + N];
      Value *S = B.CreateFAdd(Hi, Lo);
      Value *Bv = B.CreateFSub(S, Hi);
      Value *Err = B.CreateFAdd(B.CreateFSub(Hi, B.CreateFSub(S, Bv)), B.CreateFSub(Lo, Bv));
      Value *Bits = B.CreateBitCast(S, Long);
      // inexact (false for Inf and NaN) and the last bit even: one step towards the error, which is then odd
      Value *Step = B.CreateSelect(B.CreateICmpEQ(B.CreateFCmpOGT(Err, Zero), B.CreateFCmpOGT(S, Zero)),
                                   ConstantInt::get(Long, 1), ConstantInt::get(Long, -1ull, true));
      Value *Odd = B.CreateAnd(B.CreateFCmpONE(Err, Zero),
                               B.CreateICmpEQ(B.CreateAnd(Bits, ConstantInt::get(Long, 1)), ConstantInt::get(Long, 0)));
      Value *Rounded = B.CreateBitCast(B.CreateSelect(Odd, B.CreateAdd(Bits, Step), Bits), Dbl);
      Value *At = amxAt(B, Cp, B.CreateAdd(Row, B.getInt32(N * Bytes)));
      Value *Dst = B.CreateAlignedLoad(Flt, At, Align(Bytes));
      Value *Res = B.CreateFAdd(Dst, B.CreateFPTrunc(Rounded, Flt));
      if (amxMut(194)) // the destination joins before the sum is rounded
        Res = B.CreateFPTrunc(B.CreateFAdd(Rounded, B.CreateFPExt(Dst, Dbl)), Flt);
      Value *Default = B.CreateBitCast(ConstantInt::get(Int, 0xffc00000u), Flt);
      Res = B.CreateSelect(B.CreateFCmpUNO(Res, Res), Default, Res);
      SmallVector<Constant *, 16> Index;
      for (unsigned L = 0; L < Lanes; ++L)
        Index.push_back(B.getInt32(N * Lanes + L));
      Value *Inside = B.CreateICmpULT(ConstantVector::get(Index), B.CreateVectorSplat(Lanes, Cols));
      B.CreateAlignedStore(B.CreateSelect(Inside, Res, Constant::getNullValue(Flt)), At, Align(Bytes));
    }
  });
  B.CreateRetVoid();
  return F;
}

// MXCSR round to nearest, FTZ, DAZ around the kernel, then as it was
void amxFp8Multiply(IRBuilder<> &B, Module &M, const TargetInfo &T, int Form, Value *Cp, Value *Ap, Value *Bp,
                    Value *Rows, Value *K, Value *Cols) {
  Function *F = B.GetInsertBlock()->getParent();
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  Value *Old = EB.CreateAlloca(B.getInt32Ty()), *Ours = EB.CreateAlloca(B.getInt32Ty());
  B.CreateCall(swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse_stmxcsr), {Old});
  B.CreateStore(B.getInt32(0x9fc0), Ours);
  B.CreateCall(swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse_ldmxcsr), {Ours});
  B.CreateCall(amxFp8Kernel(M, T, Form), {Cp, Ap, Bp, Rows, K, Cols});
  B.CreateCall(swarog_compat::intrinsicDecl(&M, Intrinsic::x86_sse_ldmxcsr), {Old});
}

// on the tile state: (destination, first, second)
Function *amxDpFp8(Module &M, const TargetInfo &T, int Form) {
  Type *I32 = Type::getInt32Ty(M.getContext());
  bool New;
  Function *F = amxFunction(M, T, AmxFp8Name[Form], {I32, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *S = B.CreateThreadLocalAddress(amxState(M));
  Value *D = F->getArg(0), *A = F->getArg(1), *Bt = F->getArg(2);
  std::array<Value *, 3> Shape = amxCheckProduct(B, S, D, A, Bt);
  amxForget(B, S, D);
  amxFp8Multiply(B, M, T, Form, amxTileAt(B, S, D), amxTileAt(B, S, A), amxTileAt(B, S, Bt), Shape[0], Shape[1],
                 B.CreateLShr(Shape[2], 2));
  amxSetStartRow(B, S);
  B.CreateRetVoid();
  return F;
}

// on values: (result = a copy of c, a, b, rows, colsb of c, colsb of a)
Function *amxDpFp8Value(Module &M, const TargetInfo &T, int Form) {
  LLVMContext &C = M.getContext();
  Type *Ptr = PointerType::getUnqual(C), *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, Twine("value.") + AmxFp8Name[Form], {Ptr, Ptr, Ptr, I32, I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *Rows = F->getArg(3), *Colsb = F->getArg(4), *ColsbA = F->getArg(5);
  amxCheckShape(B, Rows, Colsb);
  amxTrapIf(B, B.CreateICmpUGT(B.CreateSub(ColsbA, B.getInt32(1)), B.getInt32(63)));
  amxTrapIf(B, B.CreateICmpNE(B.CreateAnd(ColsbA, B.getInt32(3)), B.getInt32(0)));
  amxFp8Multiply(B, M, T, Form, F->getArg(0), F->getArg(1), F->getArg(2), Rows, B.CreateLShr(ColsbA, 2),
                 B.CreateLShr(Colsb, 2));
  B.CreateRetVoid();
  return F;
}

// 0..3 for tdpbf8ps, tdpbhf8ps, tdphbf8ps, tdphf8ps (also with ".internal"), else -1
int amxFp8Form(StringRef N) {
  for (int Form = 0; Form < 4; ++Form)
    if (N == AmxFp8Name[Form] || (N.starts_with(AmxFp8Name[Form]) && N.ends_with(".internal")))
      return Form;
  return -1;
}

// __tile_zero: the configuration that clang writes for the shape faults as LDTILECFG does (#GP), and a tile
// without rows as TILEZERO does (#UD). (finding 5.9)
Function *amxZeroValue(Module &M, const TargetInfo &T) {
  LLVMContext &C = M.getContext();
  Type *I32 = Type::getInt32Ty(C);
  bool New;
  Function *F = amxFunction(M, T, "value.tilezero", {PointerType::getUnqual(C), I32, I32}, New);
  if (!New)
    return F;
  IRBuilder<> B(&F->getEntryBlock());
  Value *Rows = F->getArg(1), *Colsb = F->getArg(2), *Zero = B.getInt32(0);
  if (!amxMut(198)) {
    Value *Bad = B.CreateOr(B.CreateICmpUGT(Rows, B.getInt32(16)), B.CreateICmpUGT(Colsb, B.getInt32(64)));
    amxGpIf(B, B.CreateOr(Bad, B.CreateICmpNE(B.CreateICmpEQ(Rows, Zero), B.CreateICmpEQ(Colsb, Zero))));
    // (clang stores the value behind it, and TILESTORED refuses columns that are no whole dwords)
    amxTrapIf(B, B.CreateOr(B.CreateICmpEQ(Rows, Zero), B.CreateICmpNE(B.CreateAnd(Colsb, B.getInt32(3)), Zero)));
  }
  amxZero(B, F->getArg(0), AmxTile);
  B.CreateRetVoid();
  return F;
}

// ---- lowerings ---------------------------------------------------------------------------
enum class AmxOp { LdConfig, StConfig, Release, Zero, Load, Store };

// Can this function hold tiles in software? Otherwise the reason.
const char *amxUnusable(const Module &M, const Function &F, const TargetInfo &T) {
  Triple TT(M.getTargetTriple());
  if (TT.getArch() != Triple::x86_64 || TT.isX32())
    return "AMX exists only in 64-bit mode; 32-bit programs are not supported yet";
  if (!TT.isOSLinux())
    return "the software tiles are written for x86-64 Linux only";
  if (F.hasFnAttribute("no-builtins"))
    return "the software tiles live in thread-local memory, and the code is built freestanding (-ffreestanding or -fno-builtin)";
  if (F.hasFnAttribute(Attribute::NoRedZone) || M.getCodeModel() == CodeModel::Kernel)
    return "the software tiles live in thread-local memory, and the code looks like a kernel (no red zone or the kernel code model)";
  if (!T.has("sse2"))
    return "the software tiles need SSE2";
  if (T.has("amx-tile") && !OptLowerAll && !std::getenv("SWAROG_LOWER_ALL"))
    return "the target has AMX tiles in hardware, which a software operation cannot reach";
  return nullptr;
}

bool amxUsable(Ctx &X) {
  const char *No = amxUnusable(X.M, *X.CI.getFunction(), X.T);
  if (No)
    X.Err = No;
  return !No;
}

Value *lowerAmxState(Ctx &X, AmxOp Op) {
  if (!amxUsable(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  auto Tile = [&] { return B.CreateZExt(X.arg(0), B.getInt32Ty()); };
  switch (Op) {
  case AmxOp::LdConfig: B.CreateCall(amxLdConfig(X.M, X.T), {X.arg(0)}); break;
  case AmxOp::StConfig: B.CreateCall(amxStConfig(X.M, X.T), {X.arg(0)}); break;
  case AmxOp::Release: B.CreateCall(amxRelease(X.M, X.T)); break;
  case AmxOp::Zero: B.CreateCall(amxTileZero(X.M, X.T), {Tile()}); break;
  case AmxOp::Load:
  case AmxOp::Store:
    B.CreateCall(amxMove(X.M, X.T, Op == AmxOp::Load),
                 {Tile(), X.arg(1), B.CreateSExtOrTrunc(X.arg(2), X.M.getDataLayout().getIntPtrType(X.C()))});
    break;
  }
  return nullptr;
}

Value *lowerAmxRow(Ctx &X, AmxRow Op) {
  if (!amxUsable(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  Value *Tile = B.CreateZExt(X.arg(0), B.getInt32Ty()), *Row = X.arg(1);
  return amxRowResult(B, X.CI.getFunction(), amxRowState(X.M, X.T, Op), {Tile, Row}, X.CI.getType());
}

Value *lowerAmxDpFloat(Ctx &X, int Form) {
  if (!amxUsable(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  Value *Arg[3];
  for (unsigned I = 0; I < 3; ++I)
    Arg[I] = B.CreateZExt(X.arg(I), B.getInt32Ty());
  B.CreateCall(amxDpFloat(X.M, X.T, Form), Arg);
  return nullptr;
}

Value *lowerAmxDpFp8(Ctx &X, int Form) {
  if (!amxUsable(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  Value *Arg[3];
  for (unsigned I = 0; I < 3; ++I)
    Arg[I] = B.CreateZExt(X.arg(I), B.getInt32Ty());
  B.CreateCall(amxDpFp8(X.M, X.T, Form), Arg);
  return nullptr;
}

Value *lowerAmxDp(Ctx &X, bool ASigned, bool BSigned) {
  if (!amxUsable(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  if (amxMut(173))
    std::swap(ASigned, BSigned);
  Value *Arg[3];
  for (unsigned I = 0; I < 3; ++I)
    Arg[I] = B.CreateZExt(X.arg(I), B.getInt32Ty());
  B.CreateCall(amxDp(X.M, X.T, ASigned, BSigned), Arg);
  return nullptr;
}

// Reached only if amxLowerValues() did not take the instruction (it takes all of a function, or none).
Value *lowerAmxValue(Ctx &X) {
  if (amxUsable(X))
    X.Err = "tile values are lowered per function, and this one was left over";
  return nullptr;
}

bool isAmxValueName(StringRef N) {
  if (!N.consume_front("llvm.x86."))
    return false;
  if (N.starts_with("cast.vector.to.tile.") || N.starts_with("cast.tile.to.vector."))
    return true;
  if (!N.consume_back(".internal"))
    return false;
  if (N.starts_with("tilemovrow") || N.starts_with("tcvtrow"))
    return true;
  for (const char *Fp8 : AmxFp8Name)
    if (N == Fp8)
      return true;
  if (N == "tileloaddrs64" || N == "tileloaddrst164" || N == "tcmmrlfp16ps" || N == "tcmmimfp16ps")
    return true;
  return N == "tileloadd64" || N == "tileloaddt164" || N == "tilestored64" || N == "tilezero" || N == "tdpbssd" ||
         N == "tdpbsud" || N == "tdpbusd" || N == "tdpbuud" || N == "tdpbf16ps" || N == "tdpfp16ps";
}

// All tile values (x86_amx) of one function at once: each becomes 1 KB of stack. They cannot stay SSA values
// (a <256 x i32> takes 64 registers), and the instructions cannot be replaced one by one, because their type
// is x86_amx. Clang keeps such a value inside one basic block; a phi or an argument of that type is refused.
// Returns false and sets Why when nothing was changed.
bool amxLowerValues(Function &F, const TargetInfo &T, ArrayRef<CallInst *> Ops, std::string &Why) {
  Module &M = *F.getParent();
  if (const char *No = amxUnusable(M, F, T)) {
    Why = No;
    return false;
  }
  SmallPtrSet<const Instruction *, 32> Known(Ops.begin(), Ops.end());
  auto IsAmx = [](const Value *V) { return V->getType()->isX86_AMXTy(); };
  for (const Argument &A : F.args())
    if (IsAmx(&A)) {
      Why = "a function argument of the tile type is not supported";
      return false;
    }
  for (const Instruction &I : instructions(F))
    if (!Known.count(&I) && (IsAmx(&I) || llvm::any_of(I.operands(), [&](const Use &U) { return IsAmx(U.get()); }))) {
      Why = std::string("a tile value is used by '") + I.getOpcodeName() + "', which is not supported";
      return false;
    }

  LLVMContext &C = M.getContext();
  IRBuilder<> EB(&*F.getEntryBlock().getFirstInsertionPt());
  DenseMap<Value *, AllocaInst *> Slot;
  for (CallInst *CI : Ops)
    if (IsAmx(CI)) {
      AllocaInst *A = EB.CreateAlloca(ArrayType::get(EB.getInt8Ty(), AmxTile), nullptr, "swarog.tile");
      A->setAlignment(Align(64));
      Slot[CI] = A;
    }
  // the tile of an operand; a constant one (poison, undef, zeroinitializer) is a tile of zeros (finding 5.11)
  AllocaInst *Zeros = nullptr;
  auto SlotOf = [&](Value *V) {
    if (AllocaInst *A = Slot.lookup(V))
      return A;
    if (!isa<Constant>(V)) // cannot happen (checked above); zeros would be a silent wrong result
      report_fatal_error("swarog: a tile value without a slot");
    if (!Zeros) {
      Zeros = EB.CreateAlloca(ArrayType::get(EB.getInt8Ty(), AmxTile), nullptr, "swarog.tile.zero");
      Zeros->setAlignment(Align(64));
      EB.CreateMemSet(Zeros, EB.getInt8(0), AmxTile, MaybeAlign(64));
    }
    return Zeros;
  };
  Type *Word = M.getDataLayout().getIntPtrType(C);
  SmallVector<Instruction *, 16> Dead;
  SmallPtrSet<Value *, 16> Stored; // cast.tile.to.vector calls whose stores became copies
  for (CallInst *CI : Ops) {
    StringRef N = CI->getCalledFunction()->getName().drop_front(9);
    IRBuilder<> B(CI);
    auto Shape = [&](unsigned I) { return B.CreateZExt(CI->getArgOperand(I), B.getInt32Ty()); };
    auto Stride = [&](unsigned I) { return B.CreateSExtOrTrunc(CI->getArgOperand(I), Word); };
    if (N.starts_with("cast.vector.to.tile.")) {
      Value *V = CI->getArgOperand(0);
      auto *L = dyn_cast<LoadInst>(V);
      // (both shortcuts only within one block: across blocks, a loop could have written the slot again in between)
      if (L && L->isSimple() && L->hasOneUse() && L->getParent() == CI->getParent()) { // copy where the program loads, without the 1 KB register value
        IRBuilder<> LB(L);
        LB.CreateMemCpy(Slot[CI], Align(64), L->getPointerOperand(), L->getAlign(), AmxTile);
        Dead.push_back(CI);
        Dead.push_back(L);
        continue;
      }
      B.CreateAlignedStore(V, Slot[CI], Align(64));
    } else if (N.starts_with("cast.tile.to.vector.")) {
      AllocaInst *From = SlotOf(CI->getArgOperand(0));
      auto *S = CI->hasOneUse() ? dyn_cast<StoreInst>(CI->user_back()) : nullptr;
      if (S && S->isSimple() && S->getValueOperand() == CI && S->getParent() == CI->getParent()) {
        IRBuilder<> SB(S);
        SB.CreateMemCpy(S->getPointerOperand(), S->getAlign(), From, Align(64), AmxTile);
        Dead.push_back(S);
      } else {
        CI->replaceAllUsesWith(B.CreateAlignedLoad(CI->getType(), From, Align(64)));
      }
    } else if (N.starts_with("tilemovrow") || N.starts_with("tcvtrow")) { // (rows, colsb, tile, row)
      CI->replaceAllUsesWith(amxRowResult(B, &F, amxRowValue(M, T, amxRowOp(N)),
                                          {SlotOf(CI->getArgOperand(2)), CI->getArgOperand(3), Shape(0), Shape(1)},
                                          CI->getType()));
    } else if (N.starts_with("tileload")) {
      B.CreateCall(amxMoveValue(M, T, true), {Slot[CI], CI->getArgOperand(2), Stride(3), Shape(0), Shape(1)});
    } else if (N.starts_with("tilestored")) {
      B.CreateCall(amxMoveValue(M, T, false),
                   {SlotOf(CI->getArgOperand(4)), CI->getArgOperand(2), Stride(3), Shape(0), Shape(1)});
    } else if (N.starts_with("tilezero")) {
      B.CreateCall(amxZeroValue(M, T), {Slot[CI], Shape(0), Shape(1)});
    } else { // tdp*.internal(rows, colsb, colsb of a, c, a, b)
      bool ASigned = N[4] == 's', BSigned = N[5] == 's';
      AllocaInst *Acc = SlotOf(CI->getArgOperand(3)), *Res = Slot[CI];
      if (!amxMut(167))
        B.CreateMemCpy(Res, Align(64), Acc, Align(64), AmxTile);
      int Form = N.starts_with("tdpbf16") ? 0 : N.starts_with("tdpfp16") ? 1 : N.starts_with("tcmmrl") ? 2
                 : N.starts_with("tcmmim") ? 3 : -1;
      int Fp8 = amxFp8Form((N + ".internal").str());
      B.CreateCall(Fp8 >= 0 ? amxDpFp8Value(M, T, Fp8)
                   : Form >= 0 ? amxDpFloatValue(M, T, Form)
                               : amxDpValue(M, T, ASigned, BSigned),
                   {Res, SlotOf(CI->getArgOperand(4)), SlotOf(CI->getArgOperand(5)), Shape(0), Shape(1), Shape(2)});
    }
    Dead.push_back(CI);
  }
  for (Instruction *I : Dead)
    if (!I->getType()->isVoidTy())
      I->replaceAllUsesWith(PoisonValue::get(I->getType()));
  for (Instruction *I : Dead)
    I->eraseFromParent();
  return true;
}

// ---- signal handlers ----------------------------------------------------------------------
// The kernel gives a handler a fresh tile state and restores the old one; ours is one block per thread, so a
// handler that uses tiles changes the tiles of the code it interrupted. Warn where the module shows it.
void amxFunctionsIn(const Value *V, SmallPtrSetImpl<const Value *> &Seen, SmallVectorImpl<const Function *> &Out) {
  if (isa<ConstantData>(V) || !Seen.insert(V).second) // constants such as 0 have no use list (LLVM 21+)
    return;
  if (auto *F = dyn_cast<Function>(V)) {
    Out.push_back(F);
    return;
  }
  if (auto *G = dyn_cast<GlobalVariable>(V)) {
    if (G->hasInitializer())
      amxFunctionsIn(G->getInitializer(), Seen, Out);
  } else if (auto *CA = dyn_cast<ConstantAggregate>(V)) {
    for (const Use &U : CA->operands())
      amxFunctionsIn(U.get(), Seen, Out);
    return;
  }
  // what the program writes into a struct sigaction (a local or a global one)
  for (const User *U : V->users()) {
    if (auto *S = dyn_cast<StoreInst>(U)) {
      if (S->getPointerOperand() == V)
        amxFunctionsIn(S->getValueOperand(), Seen, Out);
    } else if (auto *G = dyn_cast<GEPOperator>(U)) {
      amxFunctionsIn(G, Seen, Out);
    } else if (auto *MC = dyn_cast<MemCpyInst>(U)) {
      if (MC->getRawDest() == V)
        amxFunctionsIn(MC->getRawSource(), Seen, Out);
    }
  }
}

void amxSignalWarnings(Module &M, std::vector<std::string> &Warnings) {
  SmallPtrSet<const Function *, 16> Uses; // functions that reach the tile state
  SmallVector<const Function *, 16> Work;
  for (Function &F : M)
    if (F.getName().starts_with("swarog.rt.amx.") && !F.getName().starts_with("swarog.rt.amx.value."))
      Work.push_back(&F);
  while (!Work.empty()) {
    const Function *F = Work.pop_back_val();
    for (const User *U : F->users())
      if (auto *CB = dyn_cast<CallBase>(U))
        if (CB->getCalledFunction() == F && Uses.insert(CB->getFunction()).second)
          Work.push_back(CB->getFunction());
  }
  if (Uses.empty())
    return;
  std::set<std::string> Names;
  for (auto [Name, Arg] : {std::pair<const char *, unsigned>{"signal", 1}, {"bsd_signal", 1}, {"__sysv_signal", 1},
                           {"sysv_signal", 1}, {"sigset", 1}, {"sigaction", 1}, {"__sigaction", 1}})
    if (Function *F = M.getFunction(Name))
      for (const User *U : F->users())
        if (auto *CB = dyn_cast<CallBase>(U))
          if (CB->getCalledFunction() == F && CB->arg_size() > Arg) {
            SmallPtrSet<const Value *, 16> Seen;
            SmallVector<const Function *, 4> Handlers;
            amxFunctionsIn(CB->getArgOperand(Arg), Seen, Handlers);
            for (const Function *H : Handlers)
              if (Uses.count(H) && !H->getName().starts_with("swarog."))
                Names.insert(H->getName().str());
          }
  for (const std::string &N : Names)
    Warnings.push_back("swarog: warning: signal handler " + N +
                       " uses AMX tiles: the tiles emulated in software are one block per thread, so it changes the "
                       "tiles of the code it interrupts (hardware gives a handler its own)");
}

// ---- test hook --------------------------------------------------------------------------------
// The runtime under external names (swarog_amx_test_*), so that a test can call it from C, also in a 32-bit
// program, where there are no AMX intrinsics to lower.
void amxEmitForTest(Module &M, const TargetInfo &T) {
  auto Export = [&](Function *F, const Twine &Name) {
    std::string Full = ("swarog_amx_test_" + Name).str();
    if (Function *Declared = M.getFunction(Full)) { // the test's own declaration
      Declared->replaceAllUsesWith(F);
      F->takeName(Declared);
      Declared->eraseFromParent();
    } else
      F->setName(Full);
    F->setLinkage(GlobalValue::ExternalLinkage);
  };
  Export(amxLdConfig(M, T), "ldtilecfg");
  Export(amxStConfig(M, T), "sttilecfg");
  Export(amxRelease(M, T), "tilerelease");
  Export(amxTileZero(M, T), "tilezero");
  Export(amxMove(M, T, true), "tileloadd");
  Export(amxMove(M, T, false), "tilestored");
  for (bool A : {false, true})
    for (bool Bs : {false, true})
      Export(amxDp(M, T, A, Bs), Twine("tdpb") + (A ? "s" : "u") + (Bs ? "s" : "u") + "d");
  for (int Form = 0; Form < 4; ++Form)
    Export(amxDpFloat(M, T, Form), AmxFloatOp[Form]);
  for (int Form = 0; Form < 4; ++Form)
    Export(amxDpFp8(M, T, Form), AmxFp8Name[Form]);
}
