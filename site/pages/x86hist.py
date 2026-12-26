# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The instructions of the catalogue in the order of history (imported by instructions.py).

The catalogue (inventory.json, from Intel XED) knows sets of instructions and the processors that have them, but no
years. GROUPS puts every set into one subgroup; a set that is in none, or in two, stops the generator, so that new data
cannot vanish. An instruction that stands in several sets is counted once, in the oldest of them.
"""
import re

# Processors of the catalogue that can be the first with something: name, year of the first ones.
# Years: Wikipedia, read 26 December 2026: "List of Intel CPU microarchitectures", "AVX-512" (Xeon Phi, Cannon Lake), "VIA PadLock",
# "X86 virtualization" (Pentium 4 of 2005), "F16C" (Piledriver), "3DNow!" (Zen), "Arrow Lake", "Zen 3" (INVLPGB is new there, so the
# catalogue's AMD_FUTURE is that one or later), "Bulldozer (microarchitecture)", "Zen 2"; Panther Lake and Clearwater Forest:
# servethehome.com, theregister.com (5 January 2026). None: not on sale that day; Diamond Rapids and Nova Lake are expected in 2027
# (tomshardware.com). FUTURE and FUTURE_AG are the catalogue's own names for the unknown.
CHIPS = {
    "I86": ("8086", 1978), "I186": ("80186", 1982), "I286REAL": ("80286", 1982), "I286": ("80286", 1982), "I386REAL": ("80386", 1985), "I386": ("80386", 1985),
    "I486REAL": ("80486", 1989), "I486": ("80486", 1989), "PENTIUMREAL": ("Pentium", 1993), "PENTIUM": ("Pentium", 1993), "PENTIUMPRO": ("Pentium Pro", 1995),
    "PENTIUMMMXREAL": ("Pentium MMX", 1997), "PENTIUMMMX": ("Pentium MMX", 1997), "PENTIUM2": ("Pentium II", 1997), "PENTIUM3": ("Pentium III", 1999),
    "PENTIUM4": ("Pentium 4", 2000), "VIA": ("VIA C3", 2003), "P4PRESCOTT": ("Pentium 4 Prescott", 2004), "P4PRESCOTT_VTX": ("Pentium 4", 2005), "MEROM": ("Core 2", 2006),
    "PENRYN": ("Core 2 Penryn", 2007), "AMD_K10": ("AMD K10", 2007), "NEHALEM": ("Nehalem", 2008), "BONNELL": ("Atom", 2008), "WESTMERE": ("Westmere", 2010),
    "SANDYBRIDGE": ("Sandy Bridge", 2011), "AMD_BULLDOZER": ("AMD Bulldozer", 2011), "AMD_PILEDRIVER": ("AMD Piledriver", 2012), "IVYBRIDGE": ("Ivy Bridge", 2012),
    "HASWELL": ("Haswell", 2013), "SILVERMONT": ("Silvermont", 2013), "BROADWELL": ("Broadwell", 2014), "SKYLAKE": ("Skylake", 2015), "KNL": ("Xeon Phi", 2016),
    "GOLDMONT": ("Goldmont", 2016), "SKYLAKE_SERVER": ("Skylake Xeon", 2017), "KNM": ("Xeon Phi Knights Mill", 2017), "GOLDMONT_PLUS": ("Goldmont Plus", 2017),
    "AMD_ZEN": ("AMD Zen", 2017), "CANNONLAKE": ("Cannon Lake", 2018), "CASCADE_LAKE": ("Cascade Lake", 2019), "ICE_LAKE": ("Ice Lake", 2019), "AMD_ZEN2": ("AMD Zen 2", 2019),
    "COOPER_LAKE": ("Cooper Lake", 2020), "TIGER_LAKE": ("Tiger Lake", 2020), "TREMONT": ("Tremont", 2020), "SNOW_RIDGE": ("Snow Ridge", 2020),
    "AMD_FUTURE": ("AMD Zen 3", 2020), "ALDER_LAKE": ("Alder Lake", 2021), "ICE_LAKE_SERVER": ("Ice Lake Xeon", 2021), "SAPPHIRE_RAPIDS": ("Sapphire Rapids", 2023),
    "EMERALD_RAPIDS": ("Emerald Rapids", 2023), "GRANITE_RAPIDS": ("Granite Rapids", 2024), "SIERRA_FOREST": ("Sierra Forest", 2024), "ARROW_LAKE": ("Arrow Lake", 2024),
    "PANTHER_LAKE": ("Panther Lake", 2026), "CLEARWATER_FOREST": ("Clearwater Forest", 2026),
    "NOVA_LAKE": ("Nova Lake", None), "DIAMOND_RAPIDS": ("Diamond Rapids", None), "CORAL_RAPIDS": ("Coral Rapids", None), "FUTURE_AG": (None, None), "FUTURE": (None, None),
}
# Where the catalogue does not know the first one: subgroup -> (processor, year). The same source, pages "x87", "3DNow!", "x86-64",
# "F16C", "X86 Bit manipulation instruction set".
FIRST = {"x87": ("8087", 1980), "3dnow": ("AMD K6-2", 1998), "64-bit": ("AMD Opteron", 2003), "lzcnt-popcnt": ("AMD K10", 2007),
         "f16c": ("Ivy Bridge", 2012), "bmi": ("AMD Piledriver", 2012)}
# K10 stands in the catalogue for all AMD processors up to it, with sets that only later ones have (AES), so it counts as the first only of AMD's own sets
DOUBTFUL = {"AMD_K10"}

SAME = lambda x: (x, x)
# group: address, name, what it is; subgroups: address, name, sets of the catalogue (regular expression), what it brought
GROUPS = [
    ("basic", ("8086 and the basics", "8086 i podstawy"),
     ("What every program is made of: moving, adding, comparing, jumping. Almost all of it is in every PC.",
      "Z tego składa się każdy program: przenoszenie, dodawanie, porównywanie, skoki. Prawie wszystko ma każdy PC."), [
        ("8086", SAME("8086"), "I86|LAHF", ("The beginning: whole numbers of 8 and 16 bits, jumps and text.", "Początek: liczby całkowite po 8 i 16 bitów, skoki i napisy.")),
        ("80186", SAME("80186"), "I186", ("Shorter ways to call functions and to use the stack.", "Krótsze sposoby wołania funkcji i używania stosu.")),
        ("80286", SAME("80286"), "I286.*", ("Protection of memory: programs can no longer overwrite each other. Mostly for the operating system.", "Ochrona pamięci: programy nie mogą już nadpisywać się nawzajem. Głównie dla systemu operacyjnego.")),
        ("80386", SAME("80386"), "I386", ("Numbers and addresses of 32 bits, and work on single bits.", "Liczby i adresy 32-bitowe oraz praca na pojedynczych bitach.")),
        ("80486", SAME("80486"), "I486.*", ("First steps for programs on several processors at once.", "Pierwsze kroki dla programów na kilku procesorach naraz.")),
        ("pentium", ("Pentium to Pentium 4", "Pentium do Pentium 4"), "PENTIUMREAL|RDPMC|PPRO.*|CMOV|FAT_NOP|PREFETCH_NOP|SEP|PAUSE|CLFSH",
         ("The clock, choosing without a jump, a faster way into the system.", "Zegar, wybór bez skoku, szybsza droga do systemu.")),
        ("x87", ("x87, numbers with a fraction", "x87, liczby z ułamkiem"), "X87|FCMOV|FCOMI|SSE3X87",
         ("Calculating with fractions, at first in a chip of its own. Today mostly replaced by SSE.", "Liczenie na ułamkach, z początku w osobnym układzie. Dziś zastąpione głównie przez SSE.")),
        ("64-bit", ("64-bit mode", "Tryb 64-bitowy"), "LONGMODE|CMPXCHG16B", ("Numbers and addresses of 64 bits. Invented by AMD.", "Liczby i adresy 64-bitowe. Wymyślił je AMD.")),
    ]),
    ("mmx", SAME("MMX"), ("One instruction works on several small whole numbers at once, for pictures and sound.", "Jedna instrukcja liczy kilka małych liczb całkowitych naraz, dla obrazu i dźwięku."), [
        ("mmx", SAME("MMX"), "PENTIUMMMX|SSE2MMX", ("Up to 8 numbers in 64 bits; SSE and SSE2 added more.", "Do 8 liczb w 64 bitach; SSE i SSE2 dołożyły kolejne.")),
    ]),
    ("3dnow", SAME("3DNow!"), ("AMD’s answer for games: two fractions at once. AMD has dropped it since.", "Odpowiedź AMD dla gier: dwa ułamki naraz. AMD już z tego zrezygnował."), [
        ("3dnow", SAME("3DNow!"), "3DNOW", ("Only in AMD processors up to about 2010.", "Tylko w procesorach AMD do około 2010 roku.")),
    ]),
    ("sse", ("SSE family", "Rodzina SSE"), ("Registers of 128 bits: four fractions or sixteen bytes in one move.", "Rejestry po 128 bitów: cztery ułamki albo szesnaście bajtów jednym ruchem."), [
        ("sse", SAME("SSE"), "SSE|SSEMXCSR|SSE_PREFETCH", ("Four 32-bit fractions at once.", "Cztery 32-bitowe ułamki naraz.")),
        ("sse2", SAME("SSE2"), "SSE2", ("The same for 64-bit fractions and whole numbers. Every 64-bit PC has it.", "To samo dla ułamków 64-bitowych i liczb całkowitych. Ma to każdy 64-bitowy PC.")),
        ("sse3", SAME("SSE3"), "SSE3", ("Adding neighbours inside one register.", "Dodawanie sąsiadów w jednym rejestrze.")),
        ("ssse3", SAME("SSSE3"), "SSSE3.*", ("Putting bytes into any order.", "Układanie bajtów w dowolnej kolejności.")),
        ("sse4-1", SAME("SSE4.1"), "SSE4", ("Mixing two registers, rounding, more kinds of numbers.", "Mieszanie dwóch rejestrów, zaokrąglanie, więcej rodzajów liczb.")),
        ("sse4-2", SAME("SSE4.2"), "SSE42", ("Searching text and a checksum.", "Szukanie w tekście i suma kontrolna.")),
        ("sse4a", SAME("SSE4a"), "SSE4A", ("A small set that only AMD has.", "Mały zestaw, który ma tylko AMD.")),
    ]),
    ("avx", ("AVX family", "Rodzina AVX"), ("Registers of 256 bits, twice as wide as SSE.", "Rejestry po 256 bitów, dwa razy szersze niż w SSE."), [
        ("avx", SAME("AVX"), "AVX", ("Fractions in 256 bits, and all of SSE in a new form with three operands.", "Ułamki w 256 bitach i całe SSE w nowej postaci, z trzema argumentami.")),
        ("f16c", SAME("F16C"), "F16C", ("Converting 16-bit fractions.", "Zamiana ułamków 16-bitowych.")),
        ("fma", SAME("FMA"), "FMA", ("Multiply and add in one step, with one rounding.", "Mnożenie i dodawanie w jednym kroku, z jednym zaokrągleniem.")),
        ("avx2", SAME("AVX2"), "AVX2|AVX2GATHER", ("Whole numbers in 256 bits. Many programs ask for it today.", "Liczby całkowite w 256 bitach. Dziś chce tego wiele programów.")),
        ("avx-vnni", SAME("AVX-VNNI"), "AVX_VNNI.*", ("Short multiplications for AI.", "Krótkie mnożenia dla AI.")),
        ("avx-ifma-ne-convert", SAME("AVX-IFMA, AVX-NE-CONVERT"), "AVX_IFMA|AVX_NE_CONVERT", ("Long numbers for cryptography, and 16-bit fractions for AI.", "Długie liczby dla kryptografii i 16-bitowe ułamki dla AI.")),
        ("xop-fma4", SAME("XOP, FMA4"), "XOP|FMA4", ("AMD’s own way, dropped again with Zen.", "Własna droga AMD, porzucona od Zen.")),
    ]),
    ("bits", ("Bits and whole numbers", "Bity i liczby całkowite"), ("Small tools for single numbers: counting bits, cutting out a part, long additions.", "Małe narzędzia dla pojedynczych liczb: liczenie bitów, wycinanie części, długie dodawania."), [
        ("lzcnt-popcnt", SAME("LZCNT, POPCNT"), "LZCNT|POPCNT", ("Counting bits.", "Liczenie bitów.")),
        ("movbe", SAME("MOVBE"), "MOVBE", ("Reading numbers whose bytes stand the other way round.", "Czytanie liczb, których bajty stoją w odwrotnej kolejności.")),
        ("bmi", SAME("BMI1, BMI2"), "BMI1|BMI2", ("Cutting out, gathering and scattering bits.", "Wycinanie, zbieranie i rozkładanie bitów.")),
        ("tbm", SAME("TBM"), "TBM", ("More of the same, only from AMD, dropped with Zen.", "Więcej tego samego, tylko u AMD, porzucone od Zen.")),
        ("adx", SAME("ADX"), "ADOX_ADCX", ("Adding very long numbers in two chains at once.", "Dodawanie bardzo długich liczb w dwóch łańcuchach naraz.")),
        ("cmpccxadd-raoint", SAME("CMPccXADD, RAO-INT"), "CMPCCXADD|RAO_INT", ("Changing a number in memory that several cores share.", "Zmiana liczby w pamięci, której używa kilka rdzeni.")),
    ]),
    ("avx-512", ("AVX-512 family", "Rodzina AVX-512"), ("Registers of 512 bits and masks that leave out single elements. Mostly in servers.", "Rejestry po 512 bitów i maski, które pomijają pojedyncze elementy. Głównie w serwerach."), [
        ("avx-512-f-vl", SAME("AVX-512 F, VL"), r"AVX512F_\w+", ("The foundation, in 512, 256 and 128 bits.", "Fundament, w 512, 256 i 128 bitach.")),
        ("avx-512-cd", SAME("AVX-512 CD"), r"AVX512CD_\w+", ("Finding elements that would get in each other’s way.", "Szukanie elementów, które weszłyby sobie w drogę.")),
        ("avx-512-phi", ("AVX-512 of the Xeon Phi", "AVX-512 z Xeon Phi"), r"AVX512ER_\w+|AVX512PF_\w+|AVX512_4\w+", ("Only for these special processors, which are no longer made.", "Tylko dla tych specjalnych procesorów, których już się nie robi.")),
        ("avx-512-bw", SAME("AVX-512 BW"), r"AVX512BW_\w+", ("Bytes and 16-bit numbers.", "Bajty i liczby 16-bitowe.")),
        ("avx-512-dq", SAME("AVX-512 DQ"), r"AVX512DQ_\w+", ("More for 32 and 64-bit numbers.", "Więcej dla liczb 32- i 64-bitowych.")),
        ("avx-512-vbmi", SAME("AVX-512 IFMA, VBMI, VBMI2, BITALG"), r"AVX512_(IFMA|VBMI|VBMI2|BITALG|VPOPCNTDQ|VP2INTERSECT)_\w+", ("Mixing bytes, counting bits, long numbers, common elements of two lists.", "Mieszanie bajtów, liczenie bitów, długie liczby, wspólne elementy dwóch list.")),
        ("avx-512-vnni-bf16", SAME("AVX-512 VNNI, BF16"), r"AVX512_(VNNI|BF16)_\d+", ("Multiplying and adding for AI.", "Mnożenie i dodawanie dla AI.")),
    ]),
    ("fp16", SAME("FP16"), ("Calculating directly with 16-bit fractions, for AI.", "Liczenie wprost na ułamkach 16-bitowych, dla AI."), [
        ("fp16", SAME("AVX-512 FP16"), r"AVX512_FP16_(128N?|256|512|SCALAR)", ("The whole arithmetic for 16-bit fractions.", "Cała arytmetyka dla ułamków 16-bitowych.")),
    ]),
    ("amx", SAME("AMX"), ("Whole tables of numbers multiplied by one instruction, for AI in servers.", "Całe tabele liczb mnożone jedną instrukcją, dla AI w serwerach."), [
        ("amx", SAME("AMX"), r"AMX_\w+", ("Tables of up to 1024 bytes, called tiles.", "Tabele do 1024 bajtów, zwane kafelkami.")),
    ]),
    ("crypto", ("Cryptography", "Kryptografia"), ("Encrypting, checksums that cannot be forged, random numbers.", "Szyfrowanie, sumy, których nie da się podrobić, liczby losowe."), [
        ("aes", SAME("AES"), r"AES|AVXAES|VAES|AVX512_VAES_\d+", ("The most used cipher, step by step.", "Najczęściej używany szyfr, krok po kroku.")),
        ("pclmulqdq", SAME("PCLMULQDQ"), r"PCLMULQDQ|VPCLMULQDQ|AVX512_VPCLMULQDQ_\d+", ("Multiplying without carrying, for checksums.", "Mnożenie bez przenoszenia, dla sum kontrolnych.")),
        ("rdrand", SAME("RDRAND, RDSEED"), "RDRAND|RDSEED", ("Random numbers from the processor.", "Liczby losowe z procesora.")),
        ("sha", SAME("SHA-1, SHA-256, SHA-512"), "SHA|SHA512", ("Fingerprints of files.", "Odciski palców plików.")),
        ("gfni", SAME("GFNI"), r"GFNI|AVX_GFNI|AVX512_GFNI_\d+", ("Calculating in the special number system of ciphers.", "Rachunki w specjalnym systemie liczb, którego używają szyfry.")),
        ("sm3-sm4", SAME("SM3, SM4"), r"SM3|SM4(_\d+)?", ("The Chinese standards.", "Chińskie standardy.")),
        ("key-locker", SAME("Key Locker"), r"KEYLOCKER\w*", ("Encrypting without showing the key to programs.", "Szyfrowanie bez pokazywania klucza programom.")),
        ("via-padlock", SAME("VIA PadLock"), r"VIA_\w+", ("Only in VIA’s processors.", "Tylko w procesorach VIA.")),
    ]),
    ("system", ("For the operating system", "Dla systemu operacyjnego"), ("Protection, virtual machines, saved state, power. Ordinary programs call few of these, and nobody can put something else in place of most.",
                                                                       "Ochrona, maszyny wirtualne, zapis stanu, energia. Zwykłe programy wołają niewiele z nich, a większości nikt nie zastąpi czymś innym."), [
        ("state", ("Saving the registers", "Zapis rejestrów"), "FXSAVE|FXSAVE64|XSAVE|XSAVEC|XSAVEOPT|XSAVES|RDWRFSGS|LKGS", ("Setting a program aside and going on with it later.", "Odłożenie programu na bok i powrót do niego później.")),
        ("virtual-machines", ("Virtual machines", "Maszyny wirtualne"), "VTX|VMFUNC|SVM|TDX|SNP|AMD_INVLPGB", ("A computer inside the computer.", "Komputer w komputerze.")),
        ("protection", ("Protection", "Ochrona"), r"SMX|SGX|SGX_ENCLV|SMAP|PKU|MPX|CET|PCONFIG|PBNDKB|IBHF|INVPCID", ("Closed boxes, forbidden memory, protected returns.", "Zamknięte skrzynki, zakazana pamięć, chronione powroty.")),
        ("transactions", ("Transactions", "Transakcje"), "RTM|TSX_LDTRK", ("Several changes in memory at once or not at all. Switched off in many processors.", "Kilka zmian w pamięci naraz albo wcale. W wielu procesorach wyłączone.")),
        ("memory", ("Memory and cache", "Pamięć i pamięć podręczna"), "CLFLUSHOPT|CLWB|CLDEMOTE|CLZERO|WBNOINVD|MOVDIRI|MOVDIR64B|ENQCMD|PREFETCHWT1|ICACHE_PREFETCH|MCOMMIT", ("Writing back, preparing, sending to devices.", "Odsyłanie, przygotowanie, wysyłanie do urządzeń.")),
        ("clock-waiting", ("Clock, waiting, measuring", "Zegar, czekanie, pomiary"), "MONITOR|MONITORX|WAITPKG|HRESET|SERIALIZE|RDTSCP|RDPID|RDPRU|PTWRITE|LWP", ("What time is it, on which core am I, wake me when something changes.", "Która godzina, na którym jestem rdzeniu, obudź mnie, gdy coś się zmieni.")),
        ("control", ("Messages and settings", "Komunikaty i ustawienia"), "UINTR|FRED|AMD|WRMSRNS|MSRLIST|MSR_IMM|USER_MSR", ("How the processor calls the system and how the system sets it up.", "Jak procesor woła system i jak system go ustawia.")),
    ]),
    ("announced", ("Announced", "Zapowiedziane"), ("Known from Intel’s documents, but no processor on sale has them. Almost no program uses them yet.", "Znane z dokumentów Intela, ale nie ma ich żaden procesor w sprzedaży. Prawie żaden program ich jeszcze nie używa."), [
        ("apx", SAME("APX"), r"APX_\w+", ("Twice as many registers and the old instructions in a new form.", "Dwa razy więcej rejestrów i stare instrukcje w nowej postaci.")),
        ("movrs", SAME("MOVRS"), r"MOVRS|AVX10_MOVRS_\d+", ("Reading data that other cores use too.", "Czytanie danych, których używają też inne rdzenie.")),
        ("avx10-2", SAME("AVX10.2"), r"AVX10_2_\w+|AVX512_(COM_EF|FP16_CONVERT|FP8_CONVERT|MEDIAX|MINMAX|MOVZXC|SAT_CVT|SAT_CVT_DS|VNNI_FP16|VNNI_INT16|VNNI_INT8)_\w+",
         ("The successor of AVX-512, with more for AI.", "Następca AVX-512, z dodatkami dla AI.")),
        ("avx10-later", ("AVX10 after that", "AVX10, dalszy ciąg"), r"AVX10_(BMM|CVT_BF16|INT4_FP4|V2_AUX|VPINTERLEAVE|VPMLDSABFLYDQ)_\d+", ("Numbers of 8, 6 and even 4 bits.", "Liczby po 8, 6, a nawet 4 bity.")),
        ("ace", SAME("ACE"), r"ACE_\w+", ("The next step after AMX.", "Następny krok po AMX.")),
    ]),
]


class History:
    def __init__(self, inventory):
        self.sets = inventory["isa_sets"]
        unknown = [c for v in self.sets.values() for c in v["chips"] if c not in CHIPS and self._needs(v, c)]
        self.sub_of = {}  # set -> (group number, subgroup number)
        for s in self.sets:
            hits = [(g, i) for g, (_, _, _, subs) in enumerate(GROUPS) for i, (_, _, sets, _) in enumerate(subs) if re.fullmatch(sets, s)]
            if len(hits) != 1:
                raise SystemExit("x86hist.py: the set %s of the catalogue is in %d subgroups, not in one" % (s, len(hits)))
            self.sub_of[s] = hits[0]
        if unknown:
            raise SystemExit("x86hist.py: no year for %s" % ", ".join(sorted(set(unknown))))
        self.sets_of = {}  # instruction -> its sets
        for s, v in self.sets.items():
            for c in v["iclasses"]:
                self.sets_of.setdefault(c, []).append(s)
        self.home = {c: min((self.year(s) or 9999, self.sub_of[s]) for s in sets)[1] for c, sets in self.sets_of.items()}

    def _needs(self, v, chip):
        """A chip without a year is harmless where an older one of the same set has a year."""
        return not any(c in CHIPS and CHIPS[c][1] for c in v["chips"])

    def first(self, sets):
        """(processor, year) of the first one on sale that has one of the sets, or None."""
        found = [(CHIPS[c][1], list(CHIPS).index(c)) for s in sets for c in self.sets[s]["chips"]
                 if c in CHIPS and CHIPS[c][1] and (c not in DOUBTFUL or self.sets[s]["amd_only"])]
        return (list(CHIPS.values())[min(found)[1]]) if found else None

    def year(self, s):
        got = self.first([s])
        return got and got[1]

    def first_of(self, sub, at):
        """The first processor with something of a subgroup."""
        return FIRST.get(sub) or self.first([s for s, x in self.sub_of.items() if x == at])

    def announced(self, name):
        return all(self.first([s]) is None for s in self.sets_of[name])

    def vendor(self, name):
        """"amd", "via" or "phi" when only their processors have it."""
        chips = {c for s in self.sets_of[name] for c in self.sets[s]["chips"]}
        if all(self.sets[s]["amd_only"] for s in self.sets_of[name]):
            return "amd"
        return "via" if chips == {"VIA"} else "phi" if chips <= {"KNL", "KNM"} else None

    def category(self, name):
        return {x for s in self.sets_of[name] for x in self.sets[s].get("iclass_category", {}).get(name, self.sets[s]["category"])}

    def names(self, g, i):
        return sorted(c for c, h in self.home.items() if h == (g, i))

    def forms(self, g, i):
        """Instructions of the sets of this subgroup that are counted in an older one: {name: sets here}."""
        out = {}
        for c, sets in self.sets_of.items():
            here = [s for s in sets if self.sub_of[s] == (g, i)]
            if here and self.home[c] != (g, i):
                out[c] = here
        return out
