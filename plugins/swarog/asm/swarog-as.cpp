// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// swarog-as: an assembler with the command line of GNU as that replaces x86 instructions
// the target CPU lacks (docs/assembly.md). It writes the object itself only when it
// replaced something. In every other case (nothing to replace, a file or an option it does
// not know, a crash, too much time) the ordinary assembler does the work with the
// original arguments, and the report says why.
//
// Environment:
//   SWAROG_TARGET_CPU, SWAROG_TARGET_FEATURES   as for the pass
//   SWAROG_REPORT      directory of the JSON reports
//   SWAROG_LOWER_ALL   1: also replace what the target has (tests)
//   SWAROG_AS          the ordinary assembler (default /usr/bin/as)
//   SWAROG_AS_CLANG    set by the compiler wrapper: this clang assembles the file instead
//   SWAROG_AS_MARK     file created when an object was written here
//   SWAROG_AS_IDENTITY 1: write the object with LLVM and replace nothing (tests)
#include "Rewrite.h"
#include "llvm/MC/MCAsmInfo.h"
#include "llvm/MC/MCInstPrinter.h"
#include "llvm/MC/MCObjectFileInfo.h"
#include "llvm/MC/MCParser/MCAsmParser.h"
#include "llvm/MC/MCParser/MCTargetAsmParser.h"
#include "llvm/MC/MCTargetOptions.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/JSON.h"
#include "llvm/Support/FileSystem.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/SourceMgr.h"
#include "llvm/Support/TargetSelect.h"
#include "llvm/Support/raw_ostream.h"
#include <cerrno>
#include <csignal>
#include <cstdlib>
#include <cstring>
#include <fcntl.h>
#include <new>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#ifndef SWAROG_COMMIT
#define SWAROG_COMMIT ""
#endif

using namespace llvm;
using namespace swarog_asm;

static const Rule AsmRules[] = {
#include "SWARogAsmRules.inc"
};

static const Need AsmNeeds[] = {
#include "SWARogAsmNeeds.inc"
};

namespace {
constexpr uint64_t MemoryLimit = 4ull << 30;
constexpr unsigned TimeLimit = 120;       // seconds for one file
constexpr size_t MaxSites = 2000;         // listed one by one in a report
constexpr uint64_t MaxInput = 256u << 20; // bytes

struct Options {
  std::string In = "-", Out = "a.out", Unknown;
  std::vector<std::string> Includes, Defsyms;
  bool Query = false, Verbose = false; // --version and the like; -v
  bool Is64 = sizeof(void *) == 8, NoExecStack = false, Debug = false, NoWarn = false, RelaxRelocs = true;
  int Dwarf = 5;
  std::string Compress;
};

std::string env(const char *K) {
  const char *V = getenv(K);
  return V ? V : "";
}

/// GNU as options this tool gives the same meaning. Anything else is left to the
/// ordinary assembler (Unknown).
Options parse(int argc, char **argv) {
  Options O;
  unsigned Files = 0;
  bool OnlyFiles = false; // after "--"
  for (int I = 1; I < argc; ++I) {
    StringRef A = argv[I];
    auto value = [&]() -> std::string {
      if (I + 1 < argc)
        return argv[++I];
      O.Unknown = A.str();
      return "";
    };
    if (OnlyFiles || A == "-" || !A.starts_with("-")) {
      O.In = A.str();
      if (++Files > 1) O.Unknown = "several input files";
    } else if (A == "--") OnlyFiles = true;
    else if (A == "-o") O.Out = value();
    else if (A.starts_with("-o")) O.Out = A.drop_front(2).str();
    else if (A.starts_with("--version") || A == "--help" || A == "--target-help" || A == "--dump-config") O.Query = true;
    else if (A == "-v" || A == "-version") O.Verbose = true; // says its version and does the work
    else if (A == "-I") O.Includes.push_back(value());
    else if (A.starts_with("-I")) O.Includes.push_back(A.drop_front(2).str());
    else if (A == "--defsym" || A == "-defsym") O.Defsyms.push_back(value());
    else if (A.consume_front("--defsym=") || A.consume_front("-defsym=")) O.Defsyms.push_back(A.str());
    else if (A == "--64") O.Is64 = true;
    else if (A == "--32") O.Is64 = false;
    else if (A == "--noexecstack") O.NoExecStack = true;
    else if (A == "-g" || A == "--gen-debug" || A == "--gdwarf2" || A == "-gdwarf-2") O.Debug = true, O.Dwarf = 2;
    else if (A.consume_front("--gdwarf-") || A.consume_front("-gdwarf-")) {
      O.Debug = true;
      if (A.getAsInteger(10, O.Dwarf) || O.Dwarf < 2 || O.Dwarf > 5) O.Unknown = argv[I];
    } else if (A == "-W" || A == "--no-warn") O.NoWarn = true;
    else if (A == "-mrelax-relocations=no") O.RelaxRelocs = false;
    else if (A == "--compress-debug-sections=none" || A == "--nocompress-debug-sections") O.Compress.clear();
    // Speed, and which instructions GNU as accepts: no other meaning for the object.
    else if (A == "-mrelax-relocations=yes" || A.starts_with("-mtune=") || A.starts_with("-march=") || A == "-Qy" ||
             A == "-Qn" || A == "-K" || A == "-KPIC" || A == "-k" || A == "--warn" || A == "-s") {
    } else
      O.Unknown = A.str();
  }
  return O;
}

struct Result {
  enum { Unchanged, Rewritten, NotRead } Status = Unchanged;
  std::string Why;
  Plan P;
};

/// First error of LLVM's assembler, with its place. It ends the work at once: a macro that
/// calls itself can make millions of them.
struct Diags {
  std::function<void(const std::string &)> Fail; // does not return
  std::string First;
  SMLoc *Outer = nullptr; // set: only the last place named is wanted
  static void handle(const SMDiagnostic &D, void *C) {
    auto *Self = static_cast<Diags *>(C);
    if (Self->Outer) {
      *Self->Outer = D.getLoc();
      return;
    }
    if (D.getKind() == SourceMgr::DK_Error && Self->First.empty())
      Self->Fail(Self->First = ("line " + Twine(D.getLineNo()) + ": " + D.getMessage()).str());
  }
};

/// Line and file of a place in the source: the line of the outermost macro call, through
/// the preprocessor's "# 12 "file.S"" marks.
class Places {
public:
  explicit Places(const SourceMgr &SM, StringRef Name) : SM(SM), Name(Name) {}
  std::pair<std::string, unsigned> find(SMLoc L) {
    if (!L.isValid())
      return {Name.str(), 0};
    unsigned B = SM.FindBufferContainingLoc(L);
    if (!B)
      return {Name.str(), 0};
    unsigned Line = SM.getLineAndColumn(L, B).first;
    auto &M = Marks[B];
    if (!M.first) {
      M.first = true;
      StringRef Rest = SM.getMemoryBuffer(B)->getBuffer();
      for (unsigned N = 1; !Rest.empty(); ++N) {
        auto [One, More] = Rest.split('\n');
        Rest = More;
        unsigned To;
        if (!One.consume_front("# ") || One.consumeInteger(10, To) || !One.consume_front(" \""))
          continue;
        M.second.push_back({N, To, One.take_until([](char C) { return C == '"'; }).str()});
      }
    }
    std::string File = B == SM.getMainFileID() ? Name.str() : SM.getMemoryBuffer(B)->getBufferIdentifier().str();
    auto &V = M.second;
    auto It = std::upper_bound(V.begin(), V.end(), Line, [](unsigned A, const Mark &X) { return A < X.At; });
    if (It != V.begin()) {
      const Mark &X = *std::prev(It);
      return {X.File, X.To + (Line - X.At - 1)};
    }
    return {File, Line};
  }

private:
  struct Mark { unsigned At, To; std::string File; };
  const SourceMgr &SM;
  StringRef Name;
  std::map<unsigned, std::pair<bool, std::vector<Mark>>> Marks;
};

struct Listed { std::string Instruction, Rule, Oracle, File, Reason; unsigned Line; };

/// One pass over the file. False: LLVM could not assemble it (Why).
bool pass(const Options &O, MemoryBufferRef Input, bool Write, bool Identity, Plan &P, SmallVectorImpl<char> &Obj,
          std::vector<Listed> *Sites, std::string &Why, std::function<void(const std::string &)> Fail) {
  const Triple TT(O.Is64 ? "x86_64-unknown-linux-gnu" : "i386-unknown-linux-gnu");
  std::string Err;
#if LLVM_VERSION_MAJOR >= 22
  const Target *T = TargetRegistry::lookupTarget(TT, Err);
#else
  const Target *T = TargetRegistry::lookupTarget(TT.str(), Err);
#endif
  if (!T) {
    Why = Err;
    return false;
  }
#if LLVM_VERSION_MAJOR >= 22
  const Triple &TN = TT;
#else
  const std::string TN = TT.str();
#endif
  SourceMgr SM;
  Diags D;
  D.Fail = std::move(Fail);
  SM.setDiagHandler(Diags::handle, &D);
  SM.setIncludeDirs(O.Includes);
  SM.AddNewSourceBuffer(MemoryBuffer::getMemBuffer(Input, false), SMLoc());

  MCTargetOptions MO;
  MO.MCNoExecStack = O.NoExecStack;
  MO.MCNoWarn = O.NoWarn;
  MO.MCUseDwarfDirectory = MCTargetOptions::EnableDwarfDirectory;
#if LLVM_VERSION_MAJOR >= 19
  MO.X86RelaxRelocations = O.RelaxRelocs;
#endif
  std::unique_ptr<MCRegisterInfo> MRI(T->createMCRegInfo(TN));
  std::unique_ptr<MCAsmInfo> MAI(T->createMCAsmInfo(*MRI, TN, MO));
#if LLVM_VERSION_MAJOR < 19
  MAI->setRelaxELFRelocations(O.RelaxRelocs);
#endif
  std::unique_ptr<MCInstrInfo> MII(T->createMCInstrInfo());
  std::unique_ptr<MCSubtargetInfo> STI(T->createMCSubtargetInfo(TN, O.Is64 ? "x86-64" : "i686", ""));
  std::string Cpu = env("SWAROG_TARGET_CPU");
  if (Cpu.empty())
    Cpu = O.Is64 ? "x86-64" : "i686";
  std::unique_ptr<MCSubtargetInfo> Target(T->createMCSubtargetInfo(TN, Cpu, env("SWAROG_TARGET_FEATURES")));
#if LLVM_VERSION_MAJOR >= 23
  MCContext Ctx(TT, *MAI, *MRI, *STI, &SM);
#else
  MCContext Ctx(TT, MAI.get(), MRI.get(), STI.get(), &SM, &MO);
#endif
  // Errors found after parsing (a distance that does not fit) do not come through SM.
  Ctx.setDiagnosticHandler(
      [&D](const SMDiagnostic &X, bool, const SourceMgr &, std::vector<const MDNode *> &) { Diags::handle(X, &D); });
  std::unique_ptr<MCObjectFileInfo> MOFI(T->createMCObjectFileInfo(Ctx, /*PIC=*/false));
  Ctx.setObjectFileInfo(MOFI.get());
  if (O.Debug) {
    Ctx.setGenDwarfForAssembly(true);
    Ctx.setDwarfVersion(O.Dwarf);
    SmallString<256> Dir;
    if (!sys::fs::current_path(Dir))
      Ctx.setCompilationDir(Dir);
    Ctx.setMainFileName(O.In);
    Ctx.setDwarfDebugProducer(StringRef("swarog-as"));
    std::string Name = O.In == "-" ? "<stdin>" : O.In;
    Ctx.setGenDwarfRootFile(Name, Input.getBuffer());
  }

  raw_svector_ostream OS(Obj);
  std::unique_ptr<MCAsmBackend> MAB(T->createMCAsmBackend(*STI, *MRI, MO));
  std::unique_ptr<MCObjectWriter> OW = MAB->createObjectWriter(OS);
  std::unique_ptr<MCCodeEmitter> CE(T->createMCCodeEmitter(*MII, Ctx));

  // The target's own constructor adds its target streamer to ours.
  static Rewriter::Config *TheConfig;
  Names N(*MII, *MRI);
  std::unique_ptr<MCInstPrinter> IP(T->createMCInstPrinter(TT, /*Intel*/ 1, *MAI, *MII, *MRI));
  std::unique_ptr<MCDisassembler> Dis(T->createMCDisassembler(*STI, Ctx));
  Rewriter::Config Conf{N, Identity ? ArrayRef<Rule>() : ArrayRef<Rule>(AsmRules), AsmNeeds, *IP, *Dis, *Target, O.Is64,
                        env("SWAROG_LOWER_ALL") == "1", Write, P, {}};
  TheConfig = &Conf;
#if LLVM_VERSION_MAJOR >= 19
  TargetRegistry::RegisterELFStreamer(
      *const_cast<llvm::Target *>(T),
      [](const Triple &, MCContext &C, std::unique_ptr<MCAsmBackend> &&B, std::unique_ptr<MCObjectWriter> &&W,
         std::unique_ptr<MCCodeEmitter> &&E) -> MCStreamer * {
        return new Rewriter(C, std::move(B), std::move(W), std::move(E), *TheConfig);
      });
  std::unique_ptr<MCStreamer> Str(
      T->createMCObjectStreamer(TT, Ctx, std::move(MAB), std::move(OW), std::move(CE), *STI));
#else
  TargetRegistry::RegisterELFStreamer(
      *const_cast<llvm::Target *>(T),
      [](const Triple &, MCContext &C, std::unique_ptr<MCAsmBackend> &&B, std::unique_ptr<MCObjectWriter> &&W,
         std::unique_ptr<MCCodeEmitter> &&E, bool) -> MCStreamer * {
        return new Rewriter(C, std::move(B), std::move(W), std::move(E), *TheConfig);
      });
  std::unique_ptr<MCStreamer> Str(T->createMCObjectStreamer(TT, Ctx, std::move(MAB), std::move(OW), std::move(CE),
                                                            *STI, false, false, false));
#endif
#if LLVM_VERSION_MAJOR >= 21
  Str->initSections(*STI);
#else
  Str->initSections(O.NoExecStack, *STI);
#endif

  Str->setUseAssemblerInfoForParsing(true); // as clang: .if of a distance

  std::unique_ptr<MCAsmParser> Parser(createMCAsmParser(SM, Ctx, *Str, *MAI));
#if LLVM_VERSION_MAJOR >= 23
  std::unique_ptr<MCTargetAsmParser> TAP(T->createMCAsmParser(*STI, *Parser, *MII));
#else
  std::unique_ptr<MCTargetAsmParser> TAP(T->createMCAsmParser(*STI, *Parser, *MII, MO));
#endif
  Parser->setTargetParser(*TAP);
  // A line of a macro or .rept lives in a buffer of its own. A note makes the parser say
  // where the macro was called, the outermost call last.
  static MCAsmParser *TheParser;
  static Diags *TheDiags;
  static const SourceMgr *TheSM;
  TheParser = Parser.get();
  TheDiags = &D;
  TheSM = &SM;
  if (!Write)
    Conf.Outer = [](SMLoc L) {
      if (!L.isValid())
        return L;
      unsigned B = TheSM->FindBufferContainingLoc(L);
      if (!B || !TheSM->getMemoryBuffer(B)->getBufferIdentifier().starts_with("<instantiation"))
        return L;
      TheDiags->Outer = &L;
      TheParser->Note(L, "");
      TheDiags->Outer = nullptr;
      return L;
    };
  for (const std::string &S : O.Defsyms) {
    auto [Sym, Val] = StringRef(S).split('=');
    int64_t V;
    if (Val.getAsInteger(0, V)) {
      Why = "--defsym " + S;
      return false;
    }
    MCSymbol *M = Ctx.getOrCreateSymbol(Sym);
    M->setVariableValue(MCConstantExpr::create(V, Ctx));
  }
  bool Failed = Parser->Run(/*NoInitialTextSection=*/false, /*NoFinalize=*/true);
  if (!Failed && !Ctx.hadError())
    static_cast<Rewriter *>(Str.get())->end();
  Failed |= Ctx.hadError() || !D.First.empty();
  if (Failed) {
    Why = D.First.empty() ? "LLVM's assembler does not accept it" : D.First;
    return false;
  }
  if (!Identity)
    static_cast<Rewriter *>(Str.get())->finishPlan();
  if (Sites) {
    Places Where(SM, Input.getBufferIdentifier());
    std::vector<unsigned> Order;
    for (auto &S : P.Sites)
      Order.push_back(S.first);
    llvm::sort(Order);
    for (unsigned K : Order) {
      const Site &S = P.Sites[K];
      auto [File, Line] = Where.find(S.Loc);
      Sites->push_back({S.Mnemonic, S.R ? S.R->Id : "", S.R ? S.R->Oracle : "", File, S.Refused, Line});
    }
    for (const Site &S : P.Raw) {
      auto [File, Line] = Where.find(S.Loc);
      Sites->push_back({S.Mnemonic, "", "", File, S.Refused, Line});
    }
    if (!P.FileRefused.empty()) {
      auto [File, Line] = Where.find(P.FileRefusedLoc);
      Why = (Twine(File) + ":" + Twine(Line) + ": " + P.FileRefused).str();
    }
  }
  return true;
}

std::string clean(StringRef S) {
  std::string O;
  for (char C : S.take_front(400))
    O += (unsigned char)C < 0x20 || (unsigned char)C >= 0x7f ? '?' : C;
  return O;
}

/// One report file in the pass's format, with the member `assembly`.
void report(const Options &O, StringRef Status, StringRef Why, ArrayRef<Listed> Sites) {
  std::string Dir = env("SWAROG_REPORT");
  if (Dir.empty() || (Status == "unchanged" && Sites.empty()))
    return;
  std::string Name = clean(O.In);
  std::string Text;
  raw_string_ostream OS(Text);
  json::OStream J(OS);
  std::map<std::string, std::pair<const Listed *, int64_t>> Replaced;
  J.object([&] {
    J.attribute("schema", 1);
    J.attribute("swarog", SWAROG_VERSION);
    J.attribute("commit", SWAROG_COMMIT);
    J.attribute("llvm", LLVM_VERSION_STRING);
    J.attribute("source", Name);
    J.attribute("target_cpu", clean(env("SWAROG_TARGET_CPU")));
    J.attribute("target_features", env("SWAROG_TARGET_FEATURES"));
    J.attributeArray("allow", [] {});
    J.attributeArray("functions", [] {});
    J.attributeObject("assembly", [&] {
      J.attribute("status", Status);
      if (!Why.empty())
        J.attribute("reason", clean(Why));
      J.attribute("sites_total", int64_t(Sites.size()));
      J.attributeArray("sites", [&] {
        for (const Listed &S : Sites.take_front(MaxSites))
          J.object([&] {
            J.attribute("file", clean(S.File));
            J.attribute("line", S.Line);
            J.attribute("instruction", S.Instruction);
            if (!S.Reason.empty() || Status != "rewritten") {
              J.attribute("action", "refused");
              J.attribute("reason", clean(S.Reason.empty() ? Why : StringRef(S.Reason)));
            } else {
              J.attribute("action", "replaced");
              J.attribute("rule", S.Rule);
              J.attribute("test", S.Oracle);
            }
          });
      });
    });
  });
  for (unsigned N = 0; N < 1000; ++N) {
    std::string Path = Dir + "/asm-" + std::to_string(getpid()) + "-" + std::to_string(N) + ".json";
    int Fd = open(Path.c_str(), O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0644);
    if (Fd < 0 && errno == EEXIST)
      continue;
    if (Fd >= 0) {
      raw_fd_ostream F(Fd, true);
      F << OS.str() << "\n";
      F.close();
      if (!F.has_error())
        return;
      F.clear_error();
    }
    break;
  }
  errs() << "swarog: cannot write a report to " << Dir << "\n";
  if (std::string M = env("SWAROG_AS_MARK"); !M.empty()) // swarog-cc must not try again without us
    close(open((M + ".lost").c_str(), O_WRONLY | O_CREAT | O_CLOEXEC, 0644));
  _exit(1); // as the pass: a lost report must not go unnoticed
}

enum Exit { Wrote = 0, Ordinary = 10, NoMemory = 11 };

/// The work, in a child process: a crash or an endless file does not break the build.
int work(const Options &O) {
  struct stat St;
  if (O.In != "-" && stat(O.In.c_str(), &St) == 0 && S_ISREG(St.st_mode) && uint64_t(St.st_size) > MaxInput) {
    report(O, "not_read", "the file is too large", {});
    return Ordinary;
  }
  auto Buf = O.In == "-" ? MemoryBuffer::getSTDIN() : MemoryBuffer::getFile(O.In);
  if (!Buf)
    return Ordinary; // the ordinary assembler says it
  if ((*Buf)->getBufferSize() > MaxInput) {
    report(O, "not_read", "the file is too large", {});
    return Ordinary;
  }
  MemoryBufferRef In((*Buf)->getBuffer(), O.In == "-" ? "<stdin>" : StringRef(O.In));
  const bool Identity = env("SWAROG_AS_IDENTITY") == "1";
  Plan P;
  SmallString<0> Obj;
  std::string Why;
  std::vector<Listed> Sites;
  auto notRead = [&](const std::string &E) {
    report(O, "not_read", E, {});
    _exit(Ordinary);
  };
  if (!pass(O, In, false, Identity, P, Obj, &Sites, Why, notRead)) {
    report(O, "not_read", Why, {});
    return Ordinary;
  }
  if (!Identity) {
    bool Any = false;
    for (auto &S : P.Sites)
      Any |= S.second.Refused.empty();
    if (!Any || !P.FileRefused.empty()) {
      report(O, "unchanged", Why, Sites);
      return Ordinary;
    }
    Obj.clear();
    Plan Again = P;
    auto tooLong = [&](const std::string &E) {
      report(O, "unchanged", "the longer code does not fit the file: " + E, Sites);
      _exit(Ordinary);
    };
    if (!pass(O, In, true, false, Again, Obj, nullptr, Why, tooLong))
      tooLong(Why);
    if (!Again.Mismatch.empty())
      tooLong(Again.Mismatch);
  }
  std::error_code EC;
  raw_fd_ostream Out(O.Out, EC, sys::fs::OF_None);
  if (!EC) {
    Out << Obj;
    Out.close();
  }
  if (EC || Out.has_error()) {
    errs() << "swarog-as: cannot write " << O.Out << "\n";
    Out.clear_error();
    return 1;
  }
  if (!Identity)
    report(O, "rewritten", "", Sites);
  if (std::string M = env("SWAROG_AS_MARK"); !M.empty())
    close(open(M.c_str(), O_WRONLY | O_CREAT | O_CLOEXEC, 0644));
  return Wrote;
}

/// The assembler that would have run without us, with the original arguments.
[[noreturn]] void ordinary(int argc, char **argv, const Options &O) {
  std::vector<std::string> A;
  std::string Clang = env("SWAROG_AS_CLANG");
  if (!Clang.empty() && O.Unknown.empty()) {
    A = {Clang, O.Is64 ? "--target=x86_64-linux-gnu" : "--target=i686-linux-gnu", "-c", "-x", "assembler", "-integrated-as",
         "-Wno-unused-command-line-argument", "-o", O.Out};
    for (const std::string &I : O.Includes) A.push_back("-I" + I);
    for (const std::string &D : O.Defsyms) A.push_back("-Wa,-defsym," + D);
    if (O.NoExecStack) A.push_back("-Wa,--noexecstack");
    if (O.NoWarn) A.push_back("-Wa,-W");
    if (!O.RelaxRelocs) A.push_back("-Wa,-mrelax-relocations=no");
    if (O.Debug) A.push_back("-gdwarf-" + std::to_string(O.Dwarf));
    A.push_back(O.In);
  } else {
    std::string As = env("SWAROG_AS");
    A.push_back(As.empty() ? "/usr/bin/as" : As);
    A.insert(A.end(), argv + 1, argv + argc);
  }
  std::vector<char *> V;
  for (std::string &S : A)
    V.push_back(S.data());
  V.push_back(nullptr);
  execv(V[0], V.data());
  errs() << "swarog-as: cannot run " << V[0] << ": " << strerror(errno) << "\n";
  _exit(127);
}

/// Standard input can be read once; two readers need a file.
bool keepStdin() {
  int M = memfd_create("swarog-as", 0);
  if (M < 0)
    return false;
  uint64_t Total = 0;
  char B[65536];
  for (ssize_t N; (N = read(0, B, sizeof B)) != 0;) {
    if (N < 0) {
      if (errno == EINTR) continue;
      return false;
    }
    if ((Total += N) > MaxInput) {
      errs() << "swarog-as: the standard input is larger than " << (MaxInput >> 20) << " MiB\n";
      return false;
    }
    for (char *P = B; N > 0;) {
      ssize_t K = write(M, P, N);
      if (K <= 0) return false;
      P += K, N -= K;
    }
  }
  bool Ok = dup2(M, 0) == 0 && lseek(0, 0, SEEK_SET) == 0;
  close(M);
  return Ok;
}
} // namespace

int main(int argc, char **argv) {
  if (argc == 2 && StringRef(argv[1]) == "--swarog-rules") {
    for (const Rule &R : AsmRules)
      outs() << R.Id << ' ' << R.Mnemonic << ' ' << R.Feature << ' ' << R.Oracle << '\n';
    return 0;
  }
  Options O = parse(argc, argv);
  if (O.Query)
    ordinary(argc, argv, O);
  if (O.Verbose)
    errs() << "GNU assembler version 2 (swarog-as " SWAROG_VERSION ", which runs the ordinary assembler)\n";
  if (!O.Unknown.empty()) {
    report(O, "not_read", "the assembler option " + O.Unknown + " is not known here", {});
    ordinary(argc, argv, O);
  }
  if (O.In == "-" && !keepStdin()) {
    errs() << "swarog-as: cannot read the standard input\n";
    return 1;
  }
  outs().flush();
  pid_t Child = fork();
  if (Child == 0) {
    alarm(TimeLimit);
    rlimit L{MemoryLimit, MemoryLimit}; // .incbin of an endless file
    setrlimit(RLIMIT_AS, &L);
    // LLVM gives up by abort(): here that is an answer like any other, and never a core dump.
    prctl(PR_SET_DUMPABLE, 0);
    std::set_new_handler([] { _exit(NoMemory); });
    install_bad_alloc_error_handler([](void *, const char *, bool) { _exit(NoMemory); });
    install_fatal_error_handler([](void *Opts, const char *Why, bool) {
      report(*static_cast<const Options *>(Opts), "not_read", std::string("LLVM gave up: ") + Why, {});
      _exit(Ordinary);
    }, &O);
    LLVMInitializeX86TargetInfo();
    LLVMInitializeX86TargetMC();
    LLVMInitializeX86AsmParser();
    LLVMInitializeX86Disassembler();
    _exit(work(O));
  }
  int Status = 0;
  while (Child > 0 && waitpid(Child, &Status, 0) < 0 && errno == EINTR) {
  }
  if (Child > 0 && WIFEXITED(Status) && WEXITSTATUS(Status) <= 1)
    return WEXITSTATUS(Status);
  if (O.In == "-")
    lseek(0, 0, SEEK_SET);
  if (Child < 0 || !WIFEXITED(Status) || WEXITSTATUS(Status) != Ordinary) {
    const char *Why = Child > 0 && WIFSIGNALED(Status) && WTERMSIG(Status) == SIGALRM         ? "it took too long"
                      : Child > 0 && WIFEXITED(Status) && WEXITSTATUS(Status) == NoMemory ? "it needs too much memory"
                                                                                          : "reading it failed inside LLVM";
    errs() << "swarog-as: " << O.In << ": " << Why << "; the ordinary assembler does the work\n";
    report(O, "not_read", Why, {});
  }
  ordinary(argc, argv, O);
}
