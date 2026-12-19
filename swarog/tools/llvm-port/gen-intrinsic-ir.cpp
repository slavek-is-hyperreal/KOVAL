// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// For every non-overloaded llvm.x86.* intrinsic of the LLVM this is built
// against, write <outdir>/<name>.ll: one function calling the intrinsic, its
// ordinary operands taken from the function's arguments (so nothing folds) and
// every immarg operand set to <imm>. Input for verify-features.sh. AMX tile
// intrinsics with x86_amx operands are skipped (printed as "skip-amx").
//
// Build (no CMake needed), with the clang of the same LLVM:
//   $LLVM/bin/clang++ -fuse-ld=lld -std=c++17 -fno-rtti gen-intrinsic-ir.cpp \
//     $($LLVM/bin/llvm-config --cxxflags --ldflags --libs core support --system-libs) -o gen-intrinsic-ir
// Run: gen-intrinsic-ir <outdir> <imm>
#include "llvm/Config/llvm-config.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/Intrinsics.h"
#include "llvm/IR/Module.h"
#include "llvm/Support/raw_ostream.h"
#include <cstdlib>
#include <string>
using namespace llvm;

int main(int argc, char **argv) {
  if (argc != 3) {
    errs() << "usage: gen-intrinsic-ir <outdir> <imm>\n";
    return 2;
  }
  LLVMContext C;
  for (unsigned ID = 1; ID < Intrinsic::num_intrinsics; ++ID) {
    auto IID = (Intrinsic::ID)ID;
    StringRef N = Intrinsic::getBaseName(IID);
    if (!N.starts_with("llvm.x86.") || Intrinsic::isOverloaded(IID))
      continue;
    Module M("m", C);
#if LLVM_VERSION_MAJOR >= 21
    M.setTargetTriple(Triple("x86_64-unknown-linux-gnu"));
#else
    M.setTargetTriple("x86_64-unknown-linux-gnu");
#endif
    FunctionType *FT = Intrinsic::getType(C, IID);
    bool Amx = FT->getReturnType()->isX86_AMXTy();
    for (Type *T : FT->params())
      Amx |= T->isX86_AMXTy();
    if (Amx) {
      outs() << "skip-amx " << N << "\n";
      continue;
    }
#if LLVM_VERSION_MAJOR >= 20
    Function *Decl = Intrinsic::getOrInsertDeclaration(&M, IID);
#else
    Function *Decl = Intrinsic::getDeclaration(&M, IID);
#endif
    SmallVector<Type *, 8> PT;
    for (unsigned I = 0; I < FT->getNumParams(); ++I)
      if (!Decl->hasParamAttribute(I, Attribute::ImmArg))
        PT.push_back(FT->getParamType(I));
    Function *F = Function::Create(FunctionType::get(FT->getReturnType(), PT, false),
                                   GlobalValue::ExternalLinkage, "f", &M);
    IRBuilder<> B(BasicBlock::Create(C, "e", F));
    SmallVector<Value *, 8> A;
    unsigned K = 0;
    for (unsigned I = 0; I < FT->getNumParams(); ++I)
      A.push_back(Decl->hasParamAttribute(I, Attribute::ImmArg)
                      ? (Value *)ConstantInt::get(FT->getParamType(I), atoi(argv[2]))
                      : (Value *)F->getArg(K++));
    Value *R = B.CreateCall(Decl, A);
    if (FT->getReturnType()->isVoidTy())
      B.CreateRetVoid();
    else
      B.CreateRet(R);
    std::error_code EC;
    raw_fd_ostream OS(std::string(argv[1]) + "/" + N.drop_front(9).str() + ".ll", EC);
    if (EC) {
      errs() << "cannot write: " << EC.message() << "\n";
      return 1;
    }
    M.print(OS, nullptr);
  }
  return 0;
}
