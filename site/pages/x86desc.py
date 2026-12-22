# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""What an x86 function does, in a few words of our own, English and Polish (imported by x86map.py).

A description is put together from the name: the operation, the element type, the number of
elements, the form (masked, one element only, extra rounding argument). Nothing is taken from Intel's
or anybody's documentation. A name that no rule covers gets no description: never a guess.
"""
import re

# element code -> (bits, name)
TYPES = {"epi8": (8, "int8"), "epi16": (16, "int16"), "epi32": (32, "int32"), "epi64": (64, "int64"),
         "epu8": (8, "uint8"), "epu16": (16, "uint16"), "epu32": (32, "uint32"), "epu64": (64, "uint64"),
         "pi8": (8, "int8"), "pi16": (16, "int16"), "pi32": (32, "int32"), "pi64": (64, "int64"),
         "pu8": (8, "uint8"), "pu16": (16, "uint16"), "su32": (32, "uint32"),
         "ps": (32, "float"), "pd": (64, "double"), "ph": (16, "fp16"),
         "ss": (32, "float"), "sd": (64, "double"), "sh": (16, "fp16"),
         "pbh": (16, "bf16"), "sbh": (16, "bf16"), "bf16": (16, "bf16"), "pch": (32, "fp16"), "sch": (32, "fp16"),
         "i32": (32, "int32"), "i64": (64, "int64"), "u32": (32, "uint32"), "u64": (64, "uint64"),
         "si32": (32, "int32"), "si64": (64, "int64"), "si16": (16, "int16")}
SCALARS = ("ss", "sd", "sh", "sch")
ALLBITS = ("si64", "si128", "si256", "si512")

# operations on each element: name -> (English, Polish)
EACH = {
    "add": ("Adds", "Dodaje"), "sub": ("Subtracts", "Odejmuje"), "mul": ("Multiplies", "Mnoży"),
    "div": ("Divides", "Dzieli"),
    "adds": ("Adds with saturation (stops at the limit of the type)", "Dodaje z nasyceniem (zatrzymuje się na granicy typu)"),
    "subs": ("Subtracts with saturation (stops at the limit of the type)", "Odejmuje z nasyceniem (zatrzymuje się na granicy typu)"),
    "and": ("Bitwise AND", "AND bit po bicie"), "or": ("Bitwise OR", "OR bit po bicie"),
    "xor": ("Bitwise XOR", "XOR bit po bicie"),
    "andnot": ("Bitwise AND of the second with the negated first", "AND drugiego argumentu z zanegowanym pierwszym"),
    "min": ("Picks the smaller value", "Wybiera mniejszą wartość"), "max": ("Picks the larger value", "Wybiera większą wartość"),
    "avg": ("Average, rounded up", "Średnia zaokrąglona w górę"),
    "abs": ("Absolute value", "Wartość bezwzględna"), "sqrt": ("Square root", "Pierwiastek kwadratowy"),
    "rcp": ("Approximate 1/x", "Przybliżone 1/x"), "rcp14": ("Approximate 1/x", "Przybliżone 1/x"),
    "rsqrt": ("Approximate 1/√x", "Przybliżone 1/√x"), "rsqrt14": ("Approximate 1/√x", "Przybliżone 1/√x"),
    "floor": ("Rounds down to a whole number", "Zaokrągla w dół do liczby całkowitej"),
    "ceil": ("Rounds up to a whole number", "Zaokrągla w górę do liczby całkowitej"),
    "round": ("Rounds to a whole number, the argument chooses how", "Zaokrągla do liczby całkowitej w sposób podany argumentem"),
    "roundscale": ("Rounds to a chosen number of fraction bits", "Zaokrągla do wybranej liczby bitów po przecinku"),
    "reduce": ("Subtracts from each value its rounded part, leaving the small remainder", "Odejmuje od wartości jej zaokrągloną część, zostawia małą resztę"),
    "getexp": ("Takes the exponent, as a floating-point number", "Wyciąga wykładnik jako liczbę zmiennoprzecinkową"),
    "getmant": ("Takes the mantissa, scaled to a chosen range", "Wyciąga mantysę przeskalowaną do wybranego zakresu"),
    "scalef": ("Multiplies the first by 2 to the power of the rounded-down second", "Mnoży pierwszą liczbę przez 2 do potęgi drugiej zaokrąglonej w dół"),
    "fixupimm": ("Replaces special values (NaN, zero, infinity…) as a table says", "Podmienia wartości specjalne (NaN, zero, nieskończoność…) według tabeli"),
    "range": ("Minimum or maximum with the sign chosen by a constant", "Minimum lub maksimum ze znakiem wybranym stałą"),
    "lzcnt": ("Counts the leading zero bits", "Liczy zera od najstarszego bitu"),
    "popcnt": ("Counts the bits set to 1", "Liczy bity ustawione na 1"),
    "conflict": ("For each element, marks the earlier elements equal to it", "Dla każdego elementu zaznacza wcześniejsze elementy równe jemu"),
    "sll": ("Shifts left, all by the same count", "Przesuwa w lewo, wszystkie o tyle samo"),
    "slli": ("Shifts left by a given count", "Przesuwa w lewo o podaną liczbę bitów"),
    "sllv": ("Shifts left, each by its own count", "Przesuwa w lewo, każdy o własną liczbę bitów"),
    "srl": ("Shifts right filling with zeros, all by the same count", "Przesuwa w prawo, dopełniając zerami, wszystkie o tyle samo"),
    "srli": ("Shifts right by a given count, filling with zeros", "Przesuwa w prawo o podaną liczbę bitów, dopełniając zerami"),
    "srlv": ("Shifts right filling with zeros, each by its own count", "Przesuwa w prawo, dopełniając zerami, każdy o własną liczbę bitów"),
    "sra": ("Shifts right keeping the sign, all by the same count", "Przesuwa w prawo z zachowaniem znaku, wszystkie o tyle samo"),
    "srai": ("Shifts right by a given count, keeping the sign", "Przesuwa w prawo o podaną liczbę bitów, z zachowaniem znaku"),
    "srav": ("Shifts right keeping the sign, each by its own count", "Przesuwa w prawo z zachowaniem znaku, każdy o własną liczbę bitów"),
    "rol": ("Rotates left by a constant", "Obraca bity w lewo o stałą"), "ror": ("Rotates right by a constant", "Obraca bity w prawo o stałą"),
    "rolv": ("Rotates left, each by its own count", "Obraca bity w lewo, każdy o własną liczbę"),
    "rorv": ("Rotates right, each by its own count", "Obraca bity w prawo, każdy o własną liczbę"),
    "shldi": ("Joins two elements, shifts left by a constant, keeps the upper half", "Łączy dwa elementy, przesuwa w lewo o stałą, zostawia górną połowę"),
    "shrdi": ("Joins two elements, shifts right by a constant, keeps the lower half", "Łączy dwa elementy, przesuwa w prawo o stałą, zostawia dolną połowę"),
    "shldv": ("Joins two elements, shifts left by a per-element count, keeps the upper half", "Łączy dwa elementy, przesuwa w lewo o osobną liczbę bitów, zostawia górną połowę"),
    "shrdv": ("Joins two elements, shifts right by a per-element count, keeps the lower half", "Łączy dwa elementy, przesuwa w prawo o osobną liczbę bitów, zostawia dolną połowę"),
    "fmadd": ("a×b+c with one rounding", "a×b+c z jednym zaokrągleniem"),
    "fmsub": ("a×b−c with one rounding", "a×b−c z jednym zaokrągleniem"),
    "fnmadd": ("−(a×b)+c with one rounding", "−(a×b)+c z jednym zaokrągleniem"),
    "fnmsub": ("−(a×b)−c with one rounding", "−(a×b)−c z jednym zaokrągleniem"),
    "fmaddsub": ("a×b−c in even positions, a×b+c in odd ones", "a×b−c na pozycjach parzystych, a×b+c na nieparzystych"),
    "fmsubadd": ("a×b+c in even positions, a×b−c in odd ones", "a×b+c na pozycjach parzystych, a×b−c na nieparzystych"),
    "addsub": ("Subtracts in even positions, adds in odd ones", "Na pozycjach parzystych odejmuje, na nieparzystych dodaje"),
    "sign": ("Negates, zeroes or keeps each value of the first by the sign of the second", "Neguje, zeruje lub zostawia wartość z pierwszego zależnie od znaku drugiej"),
    "mulhi": ("Multiplies and keeps the upper half of each product", "Mnoży i zostawia górną połowę każdego iloczynu"),
    "mullo": ("Multiplies and keeps the lower half of each product", "Mnoży i zostawia dolną połowę każdego iloczynu"),
    "mullox": ("Multiplies and keeps the lower 64 bits of each product", "Mnoży i zostawia dolne 64 bity każdego iloczynu"),
    "mulhrs": ("Multiplies as fixed-point fractions and keeps the upper bits, rounded", "Mnoży jak ułamki stałoprzecinkowe, zostawia górne bity z zaokrągleniem"),
    "madd52lo": ("Multiplies 52-bit integers, adds the low 52 bits of the product to the first argument", "Mnoży liczby 52-bitowe, dolne 52 bity iloczynu dodaje do pierwszego argumentu"),
    "madd52hi": ("Multiplies 52-bit integers, adds the high 52 bits of the product to the first argument", "Mnoży liczby 52-bitowe, górne 52 bity iloczynu dodaje do pierwszego argumentu"),
    "gf2p8mul": ("Multiplies bytes in the finite field GF(2^8)", "Mnoży bajty w ciele skończonym GF(2^8)"),
    "gf2p8affine": ("Affine transformation of each byte over GF(2)", "Przekształcenie afiniczne każdego bajtu nad GF(2)"),
    "gf2p8affineinv": ("Inverse in GF(2^8), then an affine transformation, per byte", "Odwrotność w GF(2^8), potem przekształcenie afiniczne, dla każdego bajtu"),
    "multishift": ("Takes 8-bit fields from 64-bit words at chosen bit positions", "Wycina 8-bitowe pola z 64-bitowych słów od wybranych bitów"),
    "ternarylogic": ("Any logic function of three inputs, chosen by a constant", "Dowolna funkcja logiczna trzech wejść, wybrana stałą"),
    "mov": ("Copies the elements", "Kopiuje elementy"),
}
# these work separately in every 128-bit part of a wider vector
IN_LANE = {"shuffle", "shufflehi", "shufflelo", "unpackhi", "unpacklo", "packs", "packus", "alignr", "hadd", "hsub", "hadds",
           "hsubs", "permute", "permutevar", "bslli", "bsrli", "mpsadbw", "dp"}
CMP = {"eq": ("equal", "równe"), "neq": ("not equal", "różne"), "lt": ("less than", "mniejsze"),
       "le": ("less than or equal", "mniejsze lub równe"), "gt": ("greater than", "większe"),
       "ge": ("greater than or equal", "większe lub równe"), "nlt": ("not less than", "nie mniejsze"),
       "nle": ("not less than or equal", "nie mniejsze ani równe"), "ngt": ("not greater than", "nie większe"),
       "nge": ("not greater than or equal", "nie większe ani równe"),
       "ord": ("neither is NaN", "żadna to nie NaN"), "unord": ("at least one NaN", "co najmniej jedna to NaN")}


def count(n, name):
    return "%d × %s" % (n, name)


def bits_text(w):
    return "%d bits" % w, "%d bity" % w if w % 10 in (2, 3, 4) and w % 100 not in (12, 13, 14) else "%d bitów" % w


MASKED = {
    "maskz_": ("where the mask bit is 0: zero", "gdzie bit maski to 0: zero"),
    "other": ("where the mask bit is 0: taken from the argument before the mask", "gdzie bit maski to 0: z argumentu stojącego przed maską"),
}
ROUNDING = ("extra argument: rounding or exception control", "dodatkowy argument: zaokrąglanie lub wyciszanie wyjątków")


def notes(out, *extra):
    en, pl = out
    for e, p in extra:
        en += "; " + e
        pl += "; " + p
    return en, pl


def alike(body, w):
    """Names whose type suffix is unusual -> (text, masking kind, operation) or None."""
    plain = lambda en, pl, op="": ((en, pl), "plain", op)
    m = re.match(r"^(gf2p8affine|gf2p8affineinv|multishift)_epi64_epi8$", body)
    if m:
        return plain(*EACH[m.group(1)])
    if body in ("set1_epi64x", "set_epi64x", "setr_epi64x"):
        n = w // 64
        if body.startswith("set1"):
            return plain("Fills all %d elements with one int64 value" % n, "Wypełnia wszystkie elementy (%d) jedną wartością int64" % n)
        order = ("lowest", "najniższego") if body.startswith("setr") else ("highest", "najwyższego")
        return plain("Builds a vector of %d × int64 from separate values, listed from the %s" % (n, order[0]), "Buduje wektor %d × int64 z osobnych wartości, podanych od %s" % (n, order[1]))
    if body in ("cvtne2ps_pbh", "cvtneps_pbh", "cvtneps_avx_pbh"):
        n = w // 32 * (2 if "ne2" in body else 1)
        return plain("Converts %d × float%s to bf16, rounding to nearest even" % (n, " from two vectors" if "ne2" in body else ""),
                     "Zamienia %d × float%s na bf16, zaokrąglając do najbliższej parzystej" % (n, " z dwóch wektorów" if "ne2" in body else ""), "cvt")
    if body == "cvtpbh_ps":
        return plain("Converts %d × bf16 to float" % (w // 32), "Zamienia %d × bf16 na float" % (w // 32), "cvt")
    if body in ("cvtepi32lo_pd", "cvtepu32lo_pd"):
        x = "int32" if "epi" in body else "uint32"
        return plain("Converts the lower half of the %s values to double" % x, "Zamienia dolną połowę wartości %s na double" % x, "cvt")
    if body == "cvtpslo_pd":
        return plain("Converts the lower half of the floats to double", "Zamienia dolną połowę floatów na double", "cvt")
    if body == "cvtpd_pslo":
        return plain("Converts doubles to float into the lower half, the upper half is zero", "Zamienia double na float w dolnej połowie, górna to zera", "cvt")
    if body in ("bcstnebf16_ps", "bcstnesh_ps"):
        x = "bf16" if "bf16" in body else "fp16"
        return plain("Reads one %s from memory, converts it to float and copies to all elements" % x, "Czyta jeden %s z pamięci, zamienia na float i kopiuje do wszystkich elementów" % x)
    m = re.match(r"^insert[fi](32x4|32x8|64x2|64x4)$", body)
    if m:
        k, b = m.group(1).split("x")
        return plain("Replaces a block of %s × %s-bit elements" % (b, k), "Podmienia blok elementów %s-bitowych, sztuk: %s" % (k, b))
    m = re.match(r"^2intersect_(epi32|epi64)$", body)
    if m:
        x = TYPES[m.group(1)][1]
        return ("Two masks: which %s of each vector also occur in the other one" % x, "Dwie maski: które %s każdego wektora występują też w drugim" % x), "bits", ""
    if body in ("madd52hi_avx_epu64", "madd52lo_avx_epu64"):
        return plain(*EACH[body[:8]])
    if body == "permutevar_epi32":
        return plain("Picks int32 from anywhere in the vector by an index vector", "Wybiera elementy int32 z dowolnego miejsca wektora według wektora indeksów")
    if body == "undefined":
        return plain("A vector with no particular value", "Wektor o nieokreślonej wartości")
    return None


def vector(name):
    """The _mm, _mm256 and _mm512 names."""
    m = re.match(r"^_mm(256|512)?_(maskz_|mask3_|mask2_|mask_|mmask_)?(.+)$", name)
    if not m:
        return None
    w, mask, body = int(m.group(1) or 128), m.group(2) or "", m.group(3)
    rounding = False
    if not re.match(r"round(_|scale_(?!round))", body):
        body, n = re.subn(r"_round(?=_|ps|pd|ph|ss|sd|sh|si\d|i\d|u\d|ep)", "", body)
        rounding = bool(n)
    bitresult = body.endswith("_mask") and not body.startswith(("cvt", "load", "store"))
    if bitresult:
        body = body[:-5]
    got = alike(body, w) or family(body, w, mask, bitresult)
    if not got:
        return None
    text, kind, op = got
    extra = []
    if op in IN_LANE and w > 128:
        extra.append(("separately in each 128-bit part", "osobno w każdej 128-bitowej części"))
    if mask and kind == "plain":
        extra.append(MASKED["maskz_" if mask == "maskz_" else "other"])
    elif mask and kind == "bits":
        extra.append(("elements masked out give 0", "elementy wyłączone maską dają 0"))
    elif mask and kind == "store":
        extra.append(("only where the mask bit is 1, other memory is left as it was", "tylko gdzie bit maski to 1, reszta pamięci bez zmian"))
    elif mask and kind != "own":
        return None
    if rounding:
        extra.append(ROUNDING)
    return notes(text, *extra)


def family(body, w, mask, bitresult):
    """((English, Polish), kind of masking, operation) of the part of a name after width and mask."""
    head, _, t = body.rpartition("_")
    if body in NARROW:
        en, pl, kind = NARROW[body]
        return (en, pl), kind, "narrow"
    if body in ("bslli_si128", "bslli_epi128", "slli_si128", "slli_si256"):
        return ("Shifts each 128-bit value left by whole bytes", "Przesuwa każdą 128-bitową wartość w lewo o całe bajty"), "plain", "bytes"
    if body in ("bsrli_si128", "bsrli_epi128", "srli_si128", "srli_si256"):
        return ("Shifts each 128-bit value right by whole bytes", "Przesuwa każdą 128-bitową wartość w prawo o całe bajty"), "plain", "bytes"
    # ---- one operation on each element (or on the lowest one) ----
    if head in EACH:
        en, pl = EACH[head]
        if t in ALLBITS:
            e, p = bits_text(int(t[2:]))
            return ("%s: %s" % (en, e), "%s: %s" % (pl, p)), "plain", head
        if t in SCALARS and t != "sch":
            src = "third" if mask == "mask3_" else "first"
            psrc = "trzeciego" if mask == "mask3_" else "pierwszego"
            return ("%s: only the lowest %s, the other elements come from the %s argument" % (en, TYPES[t][1], src),
                    "%s: tylko najniższy %s, reszta elementów z %s argumentu" % (pl, TYPES[t][1], psrc)), "plain", head
        if t in TYPES and t not in ("pch", "sch"):
            bits, tname = TYPES[t]
            n = (64 if t.startswith(("pi", "pu")) else w) // bits
            if head == "mul" and t in ("epi32", "epu32", "su32"):
                n = (64 if t == "su32" else w) // 64
                return ("Multiplies the even-numbered %ss (0, 2, …) into %s 64-bit product%s" % (tname, n, "" if n == 1 else "s"),
                        "Mnoży parzyste elementy %s (0, 2, …), wyniki 64-bitowe: %d" % (tname, n)), "plain", head
            return ("%s: %s" % (en, count(n, tname)), "%s: %s" % (pl, count(n, tname))), "plain", head
    # ---- comparisons ----
    m = re.match(r"^cmp(eq|neq|lt|le|gt|ge|nlt|nle|ngt|nge|ord|unord)?$", head)
    if m and t in TYPES:
        bits, tname = TYPES[t]
        n = (64 if t.startswith("pi") else w) // bits
        cond = CMP[m.group(1)] if m.group(1) else ("as the constant says", "warunek podany stałą")
        if t in SCALARS:
            if bitresult:
                return ("Compares the lowest %s (%s), result in one mask bit" % (tname, cond[0]),
                        "Porównuje najniższy %s (%s), wynik w jednym bicie maski" % (tname, cond[1])), "bits", "cmp"
            return ("Compares the lowest %s (%s): all ones or all zeros there, the rest from the first argument" % (tname, cond[0]),
                    "Porównuje najniższy %s (%s): same jedynki lub same zera, reszta z pierwszego argumentu" % (tname, cond[1])), "bits", "cmp"
        if bitresult:
            return ("Compares %s (%s), one result bit per element" % (count(n, tname), cond[0]),
                    "Porównuje %s (%s), po jednym bicie wyniku na element" % (count(n, tname), cond[1])), "bits", "cmp"
        return ("Compares %s (%s): all ones where true, else all zeros" % (count(n, tname), cond[0]),
                "Porównuje %s (%s): gdzie prawda same jedynki, inaczej zera" % (count(n, tname), cond[1])), "plain", "cmp"
    m = re.match(r"^(u?)comi(eq|neq|lt|le|gt|ge)?$", head)
    if m and t in SCALARS:
        cond = CMP[m.group(2)] if m.group(2) else ("as the constant says", "warunek podany stałą")
        quiet = ("; no exception for quiet NaN", "; cichy NaN nie zgłasza wyjątku") if m.group(1) else ("", "")
        return ("Compares the lowest %s (%s) and returns 0 or 1%s" % (TYPES[t][1], cond[0], quiet[0]),
                "Porównuje najniższy %s (%s) i zwraca 0 lub 1%s" % (TYPES[t][1], cond[1], quiet[1])), "bits", "comi"
    # ---- converting ----
    if body.startswith("cvt"):
        got = convert(body, w, mask)
        return got and (got[0], got[1], "cvt")
    return other(body, head, t, w, mask, bitresult)


def convert(body, w, mask):
    if body in CVT_EXACT:
        return CVT_EXACT[body], "plain"
    el = r"epi\d+|epu\d+|ps|pd|ph|ss|sd|sh|si\d+|i32|i64|u32|u64"
    m = re.match(r"^cvt(t?)(x?)(s|us)?(%s)(_storeu)?_(%s)$" % (el, el), body)
    if not m:
        return None
    trunc, _, sat, src, store, dst = m.groups()
    if src not in TYPES or dst not in TYPES:
        return None
    (sb, sn), (db, dn) = TYPES[src], TYPES[dst]
    sfloat, dfloat = sn in ("float", "double", "fp16"), dn in ("float", "double", "fp16")
    how = ("", "")
    if sat == "s":
        how = (", with signed saturation", ", z nasyceniem ze znakiem")
    elif sat == "us":
        how = (", with unsigned saturation", ", z nasyceniem bez znaku")
    elif trunc:
        how = (", rounding toward zero", ", zaokrąglając w stronę zera")
    elif sfloat and not dfloat:
        how = (", rounding by the current mode", ", zaokrąglając według bieżącego trybu")
    elif not sfloat and not dfloat:
        if sb > db:
            how = (", keeping the low bits", ", zostawiając młodsze bity")
        elif sb < db:
            how = (", extending with zeros", ", uzupełniając zerami") if sn.startswith("u") else (", extending the sign", ", powielając bit znaku")
    if store:
        n = w // sb
        return (("Converts %d × %s to %s%s and writes them to memory" % (n, sn, dn, how[0]),
                 "Zamienia %d × %s na %s%s%s i zapisuje w pamięci" % (n, sn, dn, how[1], "," if how[1] else "")), "store")
    if src in SCALARS and dst in SCALARS:
        return (("Converts the lowest %s of the second argument to %s; the other elements come from the first" % (sn, dn),
                 "Zamienia najniższy %s z drugiego argumentu na %s; reszta elementów z pierwszego" % (sn, dn)), "plain")
    if src in SCALARS:
        return (("Converts the lowest %s to %s%s%s and returns it as a number" % (sn, dn, how[0], "," if how[0] else ""),
                 "Zamienia najniższy %s na %s%s%s i zwraca jako liczbę" % (sn, dn, how[1], "," if how[1] else "")), "plain")
    if dst in SCALARS:
        return (("Converts %s to %s in the lowest element; the other elements come from the first argument" % (sn, dn),
                 "Zamienia %s na %s w najniższym elemencie; reszta elementów z pierwszego argumentu" % (sn, dn)), "plain")
    if src.startswith(("si", "i", "u")) or dst.startswith(("si", "i", "u")):
        return None
    n = w // max(sb, db)
    return (("Converts %d × %s to %s%s" % (n, sn, dn, how[0]), "Zamienia %d × %s na %s%s" % (n, sn, dn, how[1])), "plain")


CVT_EXACT = {
    "cvtss_f32": ("Returns the lowest float", "Zwraca najniższy float"),
    "cvtsd_f64": ("Returns the lowest double", "Zwraca najniższy double"),
    "cvtsh_h": ("Returns the lowest fp16", "Zwraca najniższy fp16"),
    "cvtsi128_si16": ("Returns the lowest 16 bits as an integer", "Zwraca najniższe 16 bitów jako liczbę"),
    "cvtsi128_si32": ("Returns the lowest int32", "Zwraca najniższy int32"),
    "cvtsi128_si64": ("Returns the lowest int64", "Zwraca najniższy int64"),
    "cvtsi128_si64x": ("Returns the lowest int64", "Zwraca najniższy int64"),
    "cvtsi256_si32": ("Returns the lowest int32", "Zwraca najniższy int32"),
    "cvtsi512_si32": ("Returns the lowest int32", "Zwraca najniższy int32"),
    "cvtsi16_si128": ("Puts a 16-bit integer in the lowest element, zeroes the rest", "Wstawia liczbę 16-bitową na najniższe miejsce, resztę zeruje"),
    "cvtsi32_si128": ("Puts an int32 in the lowest element, zeroes the rest", "Wstawia int32 na najniższe miejsce, resztę zeruje"),
    "cvtsi64_si128": ("Puts an int64 in the lowest element, zeroes the rest", "Wstawia int64 na najniższe miejsce, resztę zeruje"),
    "cvtsi64x_si128": ("Puts an int64 in the lowest element, zeroes the rest", "Wstawia int64 na najniższe miejsce, resztę zeruje"),
    "cvtsi32_si64": ("Puts an int32 in the low half of an MMX value, zeroes the rest", "Wstawia int32 do dolnej połowy wartości MMX, resztę zeruje"),
    "cvtsi64_si32": ("Returns the low 32 bits of an MMX value", "Zwraca dolne 32 bity wartości MMX"),
    "cvtm64_si64": ("Returns an MMX value as int64", "Zwraca wartość MMX jako int64"),
    "cvtsi64_m64": ("Returns an int64 as an MMX value", "Zwraca int64 jako wartość MMX"),
    "cvtsi64x_sd": ("Converts int64 to double in the lowest element; the other one comes from the first argument", "Zamienia int64 na double w najniższym elemencie; drugi element z pierwszego argumentu"),
    "cvtsd_si64x": ("Converts the lowest double to int64, rounding by the current mode", "Zamienia najniższy double na int64, zaokrąglając według bieżącego trybu"),
    "cvttsd_si64x": ("Converts the lowest double to int64, rounding toward zero", "Zamienia najniższy double na int64, zaokrąglając w stronę zera"),
    "cvt_si2ss": ("Converts int32 to float in the lowest element; the others come from the first argument", "Zamienia int32 na float w najniższym elemencie; reszta z pierwszego argumentu"),
    "cvt_ss2si": ("Converts the lowest float to int32, rounding by the current mode", "Zamienia najniższy float na int32, zaokrąglając według bieżącego trybu"),
    "cvtt_ss2si": ("Converts the lowest float to int32, rounding toward zero", "Zamienia najniższy float na int32, zaokrąglając w stronę zera"),
    "cvt_pi2ps": ("Converts 2 × int32 to float into the lower half; the upper half comes from the first argument", "Zamienia 2 × int32 na float w dolnej połowie; górna połowa z pierwszego argumentu"),
    "cvtpi32_ps": ("Converts 2 × int32 to float into the lower half; the upper half comes from the first argument", "Zamienia 2 × int32 na float w dolnej połowie; górna połowa z pierwszego argumentu"),
    "cvtpi32x2_ps": ("Converts two pairs of int32 to 4 × float", "Zamienia dwie pary int32 na 4 × float"),
    "cvtpi16_ps": ("Converts 4 × int16 to float", "Zamienia 4 × int16 na float"),
    "cvtpu16_ps": ("Converts 4 × uint16 to float", "Zamienia 4 × uint16 na float"),
    "cvtpi8_ps": ("Converts the low 4 × int8 to float", "Zamienia dolne 4 × int8 na float"),
    "cvtpu8_ps": ("Converts the low 4 × uint8 to float", "Zamienia dolne 4 × uint8 na float"),
    "cvtps_pi16": ("Converts 4 × float to int16", "Zamienia 4 × float na int16"),
    "cvtps_pi8": ("Converts 4 × float to int8 in the lower half", "Zamienia 4 × float na int8 w dolnej połowie"),
    "cvt_ps2pi": ("Converts the low 2 × float to int32, rounding by the current mode", "Zamienia dolne 2 × float na int32, zaokrąglając według bieżącego trybu"),
    "cvtps_pi32": ("Converts the low 2 × float to int32, rounding by the current mode", "Zamienia dolne 2 × float na int32, zaokrąglając według bieżącego trybu"),
    "cvtt_ps2pi": ("Converts the low 2 × float to int32, rounding toward zero", "Zamienia dolne 2 × float na int32, zaokrąglając w stronę zera"),
    "cvttps_pi32": ("Converts the low 2 × float to int32, rounding toward zero", "Zamienia dolne 2 × float na int32, zaokrąglając w stronę zera"),
    "cvtpd_pi32": ("Converts 2 × double to int32, rounding by the current mode", "Zamienia 2 × double na int32, zaokrąglając według bieżącego trybu"),
    "cvttpd_pi32": ("Converts 2 × double to int32, rounding toward zero", "Zamienia 2 × double na int32, zaokrąglając w stronę zera"),
    "cvtpi32_pd": ("Converts 2 × int32 to double", "Zamienia 2 × int32 na double"),
    "cvtness_sbh": ("Converts one float to bf16, rounding to nearest even", "Zamienia jeden float na bf16, zaokrąglając do najbliższej parzystej"),
    "cvtsbh_ss": ("Converts one bf16 to float", "Zamienia jeden bf16 na float"),
    "cvtneebf16_ps": ("Reads bf16 values from memory and converts the even-numbered ones to float", "Czyta z pamięci liczby bf16 i zamienia te z parzystych pozycji na float"),
    "cvtneobf16_ps": ("Reads bf16 values from memory and converts the odd-numbered ones to float", "Czyta z pamięci liczby bf16 i zamienia te z nieparzystych pozycji na float"),
    "cvtneeph_ps": ("Reads fp16 values from memory and converts the even-numbered ones to float", "Czyta z pamięci liczby fp16 i zamienia te z parzystych pozycji na float"),
    "cvtneoph_ps": ("Reads fp16 values from memory and converts the odd-numbered ones to float", "Czyta z pamięci liczby fp16 i zamienia te z nieparzystych pozycji na float"),
}


def _narrow():
    out = {}
    for n, b, pb in (("loadu_si16", 16, "16 bitów"), ("loadu_si32", 32, "32 bity"), ("loadu_si64", 64, "64 bity"), ("loadl_epi64", 64, "64 bity")):
        out[n] = ("Reads %d bits from memory into the lowest element, zeroes the rest" % b, "Czyta %s z pamięci na najniższe miejsce, resztę zeruje" % pb, "plain")
    for n, pb, b in (("storeu_si16", "16 bitów", 16), ("storeu_si32", "32 bity", 32), ("storeu_si64", "64 bity", 64), ("storel_epi64", "64 bity", 64)):
        out[n] = ("Writes the lowest %d bits to memory" % b, "Zapisuje w pamięci najniższe %s" % pb, "store")
    out["stream_si32"] = ("Writes an int32 to memory with a hint to bypass the cache", "Zapisuje int32 w pamięci ze wskazówką, by ominąć pamięć podręczną", "store")
    for n in ("stream_si64", "stream_pi"):
        out[n] = ("Writes 64 bits to memory with a hint to bypass the cache", "Zapisuje 64 bity w pamięci ze wskazówką, by ominąć pamięć podręczną", "store")
    return out


NARROW = _narrow()


def other(body, head, t, w, mask, bitresult):
    """Everything that is not one plain operation per element."""
    plain = lambda en, pl, op=head: ((en, pl), "plain", op)
    own = lambda en, pl, op=head: ((en, pl), "own", op)
    bits, tname = TYPES.get(t, (0, ""))
    mmx = t.startswith(("pi", "pu")) or t == "si64"
    n = (64 if mmx else w) // bits if bits else 0
    some = count(n, tname) if n else ""
    part = {"ss": "float", "sd": "double", "sh": "fp16"}.get(t)

    # ---- masks chosen per element ----
    if head == "blend" and t in TYPES:
        if mask == "mask_":
            return own("Takes %s from the second argument where the mask bit is 1, else from the first" % some,
                       "Bierze %s z drugiego argumentu, gdzie bit maski to 1, inaczej z pierwszego" % some)
        if not mask:
            return plain("Takes %s from one of two arguments, chosen by a constant" % some,
                         "Bierze %s z jednego z dwóch argumentów, wybór stałą" % some)
    if head == "blendv" and t in TYPES:
        return plain("Takes %s from one of two arguments, chosen by the top bit of the third" % some,
                     "Bierze %s z jednego z dwóch argumentów, wybór najstarszym bitem trzeciego" % some)
    # ---- reducing a whole vector ----
    m = re.match(r"^reduce_(add|mul|min|max|and|or)$", head)
    if m and bits:
        what = {"add": ("Sum", "Suma"), "mul": ("Product", "Iloczyn"), "min": ("Smallest", "Najmniejsza wartość"),
                "max": ("Largest", "Największa wartość"), "and": ("Bitwise AND", "AND bit po bicie"),
                "or": ("Bitwise OR", "OR bit po bicie")}[m.group(1)]
        sel = (" selected by the mask", " wybranych maską") if mask else ("", "")
        return own("%s of all %s%s, as one number" % (what[0], some, sel[0]), "%s: wszystkie %s%s, wynik to jedna liczba" % (what[1], some, sel[1]), "reduce")
    # ---- loading, storing ----
    if head in ("load", "loadu", "lddqu", "stream_load") and (t in ALLBITS or bits):
        what = some if bits and t not in SCALARS else bits_text(int(t[2:]))[0] if t in ALLBITS else ""
        pwhat = some if bits and t not in SCALARS else bits_text(int(t[2:]))[1] if t in ALLBITS else ""
        if t in SCALARS:
            return plain("Reads one %s from memory into the lowest element, zeroes the rest" % part,
                         "Czyta jeden %s z pamięci na najniższe miejsce, resztę zeruje" % part, "load")
        hint = {"load": ("aligned address", "adres wyrównany"), "loadu": ("any address", "dowolny adres"),
                "lddqu": ("any address", "dowolny adres"),
                "stream_load": ("aligned address, a hint to bypass the cache", "adres wyrównany, wskazówka, by ominąć pamięć podręczną")}[head]
        return plain("Reads %s from memory (%s)" % (what, hint[0]), "Czyta %s z pamięci (%s)" % (pwhat, hint[1]), "load")
    if head in ("store", "storeu", "stream") and (t in ALLBITS or bits):
        if t in SCALARS:
            return ("Writes the lowest %s to memory" % part, "Zapisuje najniższy %s w pamięci" % part), "store", "store"
        what = (some, some) if bits else bits_text(int(t[2:]))
        hint = {"store": ("aligned address", "adres wyrównany"), "storeu": ("any address", "dowolny adres"),
                "stream": ("a hint to bypass the cache", "wskazówka, by ominąć pamięć podręczną")}[head]
        return ("Writes %s to memory (%s)" % (what[0], hint[0]), "Zapisuje %s w pamięci (%s)" % (what[1], hint[1])), "store", "store"
    if head == "maskload" and bits:
        return plain("Reads %s from memory where the top bit of the mask element is 1, else zero" % some,
                     "Czyta %s z pamięci, gdzie najstarszy bit elementu maski to 1, inaczej zero" % some)
    if head == "maskstore" and bits:
        return ("Writes %s to memory only where the top bit of the mask element is 1" % some,
                "Zapisuje %s w pamięci tylko tam, gdzie najstarszy bit elementu maski to 1" % some), "store", head
    if head == "compress" and mask and bits:
        return own("Gathers the elements (%s) selected by the mask at the low end, the rest %s" % (tname, "is zero" if mask == "maskz_" else "comes from the argument before the mask"),
                   "Zsuwa na początek elementy (%s) wybrane maską, reszta %s" % (tname, "to zera" if mask == "maskz_" else "z argumentu przed maską"))
    if head == "expand" and mask and bits:
        return own("Spreads consecutive elements (%s) over the positions selected by the mask, others %s" % (tname, "are zero" if mask == "maskz_" else "come from the argument before the mask"),
                   "Rozkłada kolejne elementy (%s) na pozycje wybrane maską, pozostałe %s" % (tname, "to zera" if mask == "maskz_" else "z argumentu przed maską"))
    if head == "compressstoreu" and mask and bits:
        return own("Writes the elements (%s) selected by the mask to memory, next to each other" % tname,
                   "Zapisuje w pamięci, jeden za drugim, elementy (%s) wybrane maską" % tname)
    if head == "expandloadu" and mask and bits:
        return own("Reads consecutive elements (%s) from memory into the positions selected by the mask, others %s" % (tname, "are zero" if mask == "maskz_" else "come from the argument before the mask"),
                   "Czyta z pamięci kolejne elementy (%s) na pozycje wybrane maską, pozostałe %s" % (tname, "to zera" if mask == "maskz_" else "z argumentu przed maską"))
    m = re.match(r"^i(32|64)(lo)?(gather|scatter)$", head)
    if m and bits:
        ib, lo, what = m.groups()
        low = (", using the lower half of the indexes", ", z użyciem dolnej połowy indeksów") if lo else ("", "")
        cond = (" where the mask allows", " tam, gdzie pozwala maska") if mask else ("", "")
        if what == "gather":
            return own("Reads %s values from scattered addresses (int%s indexes)%s%s" % (tname, ib, cond[0], low[0]),
                       "Czyta wartości %s z rozrzuconych adresów (indeksy int%s)%s%s" % (tname, ib, cond[1], low[1]), "gather")
        return own("Writes %s values to scattered addresses (int%s indexes)%s%s" % (tname, ib, cond[0], low[0]),
                   "Zapisuje wartości %s pod rozrzucone adresy (indeksy int%s)%s%s" % (tname, ib, cond[1], low[1]), "scatter")
    # ---- filling ----
    if body == "setzero" or head == "setzero":
        return plain("A vector of zeros", "Wektor samych zer", "setzero")
    if head == "undefined":
        return plain("A vector with no particular value", "Wektor o nieokreślonej wartości", "undefined")
    if head == "set1" and bits and t != "pch":
        return plain("Fills all %d elements with one %s value" % (n, tname), "Wypełnia wszystkie elementy (%d) jedną wartością %s" % (n, tname))
    if head in ("set", "setr") and bits:
        if t in SCALARS:
            return plain("Puts one %s in the lowest element, zeroes the rest" % part, "Wstawia jeden %s na najniższe miejsce, resztę zeruje" % part)
        order = (", listed from the lowest", ", podanych od najniższego") if head == "setr" else (", listed from the highest", ", podanych od najwyższego")
        return plain("Builds a vector of %s from separate values%s" % (some, order[0]), "Buduje wektor %s z osobnych wartości%s" % (some, order[1]))
    if head in ("set4", "setr4") and bits:
        return plain("Repeats a group of four %s values over the vector" % tname, "Powtarza czwórkę wartości %s na cały wektor" % tname)
    # ---- permuting ----
    if head == "unpackhi" and bits:
        return plain("Interleaves the upper halves of two vectors (%s)" % tname, "Przeplata górne połowy dwóch wektorów (%s)" % tname)
    if head == "unpacklo" and bits:
        return plain("Interleaves the lower halves of two vectors (%s)" % tname, "Przeplata dolne połowy dwóch wektorów (%s)" % tname)
    if head in ("packs", "packus") and bits:
        to = "int%d" % (bits // 2) if head == "packs" else "uint%d" % (bits // 2)
        return plain("Narrows %s from two vectors to %s with saturation" % (tname, to), "Zwęża %s z dwóch wektorów do %s z nasyceniem" % (tname, to))
    if head in ("hadd", "hsub", "hadds", "hsubs") and bits:
        sub = head.startswith("hsub")
        sat = head.endswith("s")
        return plain("%s neighbouring pairs of %s from two vectors%s" % ("Subtracts" if sub else "Adds", tname, ", with saturation" if sat else ""),
                     "%s sąsiednie pary %s z dwóch wektorów%s" % ("Odejmuje" if sub else "Dodaje", tname, ", z nasyceniem" if sat else ""))
    if head == "shuffle" and t in ("epi32", "ps", "pd", "pi16"):
        return plain("Rearranges %s, the order given by a constant" % tname, "Przestawia elementy %s w kolejności podanej stałą" % tname)
    if body in ("shuffle_epi8", "shuffle_pi8"):
        return plain("Picks bytes by the indexes in the second vector (a set top bit gives zero)", "Wybiera bajty według indeksów z drugiego wektora (ustawiony najstarszy bit daje zero)", "shuffle")
    if head in ("shufflehi", "shufflelo") and t == "epi16":
        hi = head == "shufflehi"
        return plain("Rearranges the int16 elements of the %s 64 bits of each 128-bit part, copies the rest" % ("upper" if hi else "lower"),
                     "Przestawia elementy int16 w %s 64 bitach każdej 128-bitowej części, resztę kopiuje" % ("górnych" if hi else "dolnych"), "shufflehi_")
    m = re.match(r"^shuffle_([fi])(32x4|64x2)$", body)
    if m:
        return plain("Picks 128-bit blocks from two vectors by a constant", "Wybiera 128-bitowe bloki z dwóch wektorów według stałej", "blocks")
    if head == "permute" and t in ("ps", "pd"):
        return plain("Rearranges %s by a constant" % tname, "Przestawia elementy %s według stałej" % tname)
    if head == "permutevar" and t in ("ps", "pd"):
        return plain("Rearranges %s by the indexes in a second vector" % tname, "Przestawia elementy %s według indeksów z drugiego wektora" % tname)
    if head == "permutexvar" and bits:
        return plain("Picks %s from anywhere in the vector by an index vector" % tname, "Wybiera elementy %s z dowolnego miejsca wektora według wektora indeksów" % tname)
    if head == "permutex2var" and bits:
        return ("Picks %s from two vectors by an index vector" % tname, "Wybiera elementy %s z dwóch wektorów według wektora indeksów" % tname), "plain", head
    if head == "permutex" and t in ("epi64", "pd"):
        return plain("Rearranges %s by a constant, within each 256-bit part" % tname, "Przestawia elementy %s według stałej, w obrębie każdej 256-bitowej części" % tname)
    if head == "permute4x64":
        return plain("Rearranges four 64-bit %s elements by a constant" % tname, "Przestawia cztery 64-bitowe elementy %s według stałej" % tname)
    if head == "permutevar8x32":
        return plain("Picks 32-bit %s elements from anywhere in the vector by an index vector" % tname, "Wybiera 32-bitowe elementy %s z dowolnego miejsca według wektora indeksów" % tname)
    if body.startswith(("permute2f128_", "permute2x128_")):
        return plain("Picks 128-bit halves from two vectors (or zero) by a constant", "Wybiera 128-bitowe połówki z dwóch wektorów (albo zero) według stałej", "blocks")
    m = re.match(r"^alignr_(epi8|pi8|epi32|epi64)$", body)
    if m:
        unit = {"epi8": ("bytes", "bajtów"), "pi8": ("bytes", "bajtów"), "epi32": ("int32 elements", "elementów int32"), "epi64": ("int64 elements", "elementów int64")}[m.group(1)]
        op = "alignr" if m.group(1) == "epi8" else "alignw"
        return plain("Joins two vectors and shifts right by a number of %s" % unit[0], "Łączy dwa wektory i przesuwa w prawo o zadaną liczbę %s" % unit[1], op)
    # ---- moving single parts ----
    m = re.match(r"^broadcast([bwdq])_epi(8|16|32|64)$", body)
    if m:
        return plain("Copies the lowest int%s into all elements" % m.group(2), "Kopiuje najniższy int%s do wszystkich elementów" % m.group(2), "broadcast")
    if body in ("broadcastss_ps", "broadcastsd_pd", "broadcastsh_ph"):
        x = TYPES[t][1]
        return plain("Copies the lowest %s into all elements" % x, "Kopiuje najniższy %s do wszystkich elementów" % x, "broadcast")
    m = re.match(r"^broadcast_(f|i)(32x2|32x4|32x8|64x2|64x4)$", body)
    if m:
        k, b = m.group(2).split("x")
        x = {("f", "32"): "float", ("i", "32"): "int32", ("f", "64"): "double", ("i", "64"): "int64"}[(m.group(1), k)]
        return plain("Repeats a block of %s × %s over the vector" % (b, x), "Powtarza blok %s × %s na cały wektor" % (b, x), "broadcast")
    if body in ("broadcast_ss", "broadcast_sd"):
        return plain("Reads one %s from memory into all elements" % TYPES[t][1], "Czyta jeden %s z pamięci do wszystkich elementów" % TYPES[t][1], "broadcast")
    if body in ("broadcast_ps", "broadcast_pd", "broadcastsi128_si256"):
        return plain("Copies a 128-bit block into both halves", "Kopiuje 128-bitowy blok do obu połówek", "broadcast")
    if body in ("broadcastmb_epi64", "broadcastmw_epi32"):
        return plain("Copies the value of a mask into all elements", "Kopiuje wartość maski do wszystkich elementów", "broadcast")
    m = re.match(r"^cast(ps|pd|ph|si)(128|256|512)?_(ps|pd|ph|si)(128|256|512)?$", body)
    if m:
        a, aw, b, bw = m.groups()
        if a == b or (aw and bw and aw != bw):
            aw, bw = int(aw), int(bw)
            if bw > aw:
                return plain("Widens %d bits to %d, the upper part is undefined" % (aw, bw), "Poszerza z %d do %d bitów, górna część nieokreślona" % (aw, bw), "cast")
            return plain("Takes the low %d bits of a %d-bit vector" % (bw, aw), "Bierze dolne %d bitów wektora %d-bitowego" % (bw, aw), "cast")
        return plain("Treats the same bits as another type, no instruction", "Traktuje te same bity jako inny typ, bez instrukcji", "cast")
    m = re.match(r"^zext(?:ps|pd|ph|si)(128|256)_(?:ps|pd|ph|si)(256|512)$", body)
    if m:
        a, b = m.groups()
        return plain("Widens %s bits to %s, the upper part is zero" % (a, b), "Poszerza z %s do %s bitów, górna część to zera" % (a, b), "zext")
    m = re.match(r"^extract([fi])(128|32x4|32x8|64x2|64x4|128_si256)?(?:_(\w+))?$", body)
    if m and m.group(2):
        size = m.group(2)
        if size.startswith("128"):
            return plain("Returns one 128-bit half", "Zwraca jedną 128-bitową połowę", "extract")
        if "x" in size:
            k, b = size.split("x")
            return plain("Returns a block of %s × %s-bit elements" % (b, k), "Zwraca blok elementów %s-bitowych, sztuk: %s" % (k, b), "extract")
    if head == "extract" and t in ("epi8", "epi16", "epi32", "epi64", "ps", "pi16"):
        return plain("Returns one %s element chosen by a constant" % tname, "Zwraca jeden element %s wybrany stałą" % tname)
    m = re.match(r"^insert([fi])(128|32x4|32x8|64x2|64x4)_(\w+)$", body)
    if m:
        size = m.group(2)
        if size == "128":
            return plain("Replaces one 128-bit half", "Podmienia jedną 128-bitową połowę", "insert")
        k, b = size.split("x")
        return plain("Replaces a block of %s × %s-bit elements" % (b, k), "Podmienia blok elementów %s-bitowych, sztuk: %s" % (k, b), "insert")
    if head == "insert" and t in ("epi8", "epi16", "epi32", "epi64", "pi16"):
        return plain("Replaces one %s element chosen by a constant" % tname, "Podmienia jeden element %s wybrany stałą" % tname)
    if body == "insert_ps":
        return plain("Copies one float into a chosen position and can zero others", "Kopiuje jeden float na wybraną pozycję i może wyzerować inne", "insert")
    if body in MOVES:
        return MOVES[body], "plain", "move"
    # ---- bits of each element ----
    if body in ("movemask_epi8", "movemask_ps", "movemask_pd", "movemask_pi8"):
        return own("Collects the top bit of every %s element into an integer" % tname, "Zbiera najstarszy bit każdego elementu %s do liczby całkowitej" % tname, "movemask")
    m = re.match(r"^movepi(8|16|32|64)$", body)
    if m and bitresult:
        return own("Makes a mask of the top bit of every int%s element" % m.group(1), "Tworzy maskę z najstarszych bitów elementów int%s" % m.group(1), "movemask")
    if head == "movm" and bits:
        return own("Turns each mask bit into an element of all ones or all zeros (%s)" % some, "Zamienia każdy bit maski w element z samych jedynek lub zer (%s)" % some)
    if head in ("test", "testn") and bits and bitresult:
        zero = head == "testn"
        return ("One bit per %s element: set when the AND of the two is %s" % (tname, "zero" if zero else "not zero"),
                "Po bicie na element %s: ustawiony, gdy AND obu jest %s" % (tname, "zerem" if zero else "niezerowy")), "bits", head
    if head in ("testz", "testc", "testnzc"):
        signs = (" (only the sign bits count)", " (liczą się tylko bity znaku)") if t in ("ps", "pd") else ("", "")
        cond = {"testz": ("a AND b is all zeros", "a AND b to same zera"),
                "testc": ("(NOT a) AND b is all zeros", "(NOT a) AND b to same zera"),
                "testnzc": ("neither a AND b nor (NOT a) AND b is all zeros", "ani a AND b, ani (NOT a) AND b nie są samymi zerami")}[head]
        return own("Returns 1 if %s%s" % (cond[0], signs[0]), "Zwraca 1, gdy %s%s" % (cond[1], signs[1]))
    if body == "test_all_zeros":
        return own("Returns 1 if a AND b is all zeros", "Zwraca 1, gdy a AND b to same zera", "testz")
    if body == "test_all_ones":
        return own("Returns 1 if all bits are 1", "Zwraca 1, gdy wszystkie bity to jedynki", "testc")
    if body == "test_mix_ones_zeros":
        return own("Returns 1 if the bits picked by the mask are partly ones, partly zeros", "Zwraca 1, gdy bity wskazane maską to częściowo jedynki, częściowo zera", "testnzc")
    if head == "fpclass" and bits:
        if t in SCALARS:
            return ("Tests whether the lowest %s is of a chosen class (NaN, zero, infinity…)" % part,
                    "Sprawdza, czy najniższy %s należy do wybranej klasy (NaN, zero, nieskończoność…)" % part), "bits", head
        return ("One bit per %s element: is it of a chosen class (NaN, zero, infinity…)" % tname,
                "Po bicie na element %s: czy należy do wybranej klasy (NaN, zero, nieskończoność…)" % tname), "bits", head
    if body == "bitshuffle_epi64" and bitresult:
        return ("Picks bits out of 64-bit words into a mask, positions given by bytes", "Wybiera bity z 64-bitowych słów do maski, pozycje podane bajtami"), "bits", head
    # ---- sums of products and differences ----
    if body in SUMS:
        return SUMS[body], "plain", "dp" if body in ("dp_ps", "mpsadbw_epu8") else "sum"
    m = re.match(r"^(dpbusd|dpbusds|dpwssd|dpwssds|dpbssd|dpbssds|dpbsud|dpbsuds|dpbuud|dpbuuds|dpwsud|dpwsuds|dpwusd|dpwusds|dpwuud|dpwuuds)(_avx)?_epi32$", body)
    if m:
        k = m.group(1)
        byte = k[2] == "b"
        kinds = {"b": {"us": ("uint8", "int8"), "ss": ("int8", "int8"), "su": ("int8", "uint8"), "uu": ("uint8", "uint8")},
                 "w": {"ss": ("int16", "int16"), "su": ("int16", "uint16"), "us": ("uint16", "int16"), "uu": ("uint16", "uint16")}}
        a, b = kinds[k[2]][k[3:5]]
        sat = k.endswith("ds")
        more = (", with saturation", ", z nasyceniem") if sat else ("", "")
        return plain("Multiplies %s by %s, adds %d products into each int32 of the first argument%s" % (a, b, 4 if byte else 2, more[0]),
                     "Mnoży %s przez %s, po %d iloczyny dodaje do każdego int32 pierwszego argumentu%s" % (a, b, 4 if byte else 2, more[1]), "dotsum")
    if body == "dpbf16_ps":
        return plain("Multiplies pairs of bf16 and adds them to each float of the first argument", "Mnoży pary bf16 i dodaje do każdego floata pierwszego argumentu", "dotsum")
    # ---- complex numbers in fp16 ----
    m = re.match(r"^(f?c?mul|fc?madd|conj)_(pch|sch)$", body)
    if m:
        k, form = m.groups()
        what = {"mul": ("Multiplies complex numbers", "Mnoży liczby zespolone"), "fmul": ("Multiplies complex numbers", "Mnoży liczby zespolone"),
                "cmul": ("Multiplies by the complex conjugate", "Mnoży przez sprzężenie liczby zespolonej"),
                "fcmul": ("Multiplies by the complex conjugate", "Mnoży przez sprzężenie liczby zespolonej"),
                "fmadd": ("Complex a×b+c", "Zespolone a×b+c"), "fcmadd": ("Complex a×conj(b)+c", "Zespolone a×sprzężenie(b)+c"),
                "conj": ("Complex conjugate", "Sprzężenie liczb zespolonych")}[k]
        if form == "sch":
            return plain("%s: only the lowest pair of fp16" % what[0], "%s: tylko najniższa para fp16" % what[1], "complex")
        return plain("%s (pairs of fp16): %d" % (what[0], w // 32), "%s (pary fp16): %d" % (what[1], w // 32), "complex")
    if body == "set1_pch":
        return plain("Fills the vector with one complex number (two fp16)", "Wypełnia wektor jedną liczbą zespoloną (dwa fp16)", "set1")
    if body in EXACT_MM:
        return EXACT_MM[body], "own" if body.startswith(("cmpestr", "cmpistr")) else "plain", "exact"
    return None


MOVES = {
    "move_ss": ("Takes the lowest float from the second argument, the rest from the first", "Najniższy float z drugiego argumentu, reszta z pierwszego"),
    "move_sd": ("Takes the lowest double from the second argument, the other from the first", "Najniższy double z drugiego argumentu, drugi z pierwszego"),
    "move_sh": ("Takes the lowest fp16 from the second argument, the rest from the first", "Najniższy fp16 z drugiego argumentu, reszta z pierwszego"),
    "move_epi64": ("Keeps the low 64 bits, zeroes the upper ones", "Zostawia dolne 64 bity, górne zeruje"),
    "movehl_ps": ("Puts the upper two floats of the second argument into the lower half of the first", "Przenosi górne dwa floaty drugiego argumentu do dolnej połowy pierwszego"),
    "movelh_ps": ("Puts the lower two floats of the second argument into the upper half of the first", "Przenosi dolne dwa floaty drugiego argumentu do górnej połowy pierwszego"),
    "movedup_pd": ("Duplicates every even-numbered double", "Powiela każdy double z pozycji parzystej"),
    "movehdup_ps": ("Duplicates every odd-numbered float", "Powiela każdy float z pozycji nieparzystej"),
    "moveldup_ps": ("Duplicates every even-numbered float", "Powiela każdy float z pozycji parzystej"),
    "movpi64_epi64": ("Widens an MMX value to 128 bits, upper part zero", "Poszerza wartość MMX do 128 bitów, górna część to zera"),
    "movepi64_pi64": ("Returns the low 64 bits as an MMX value", "Zwraca dolne 64 bity jako wartość MMX"),
}
SUMS = {
    "madd_epi16": ("Multiplies int16 values and adds neighbouring pairs into int32", "Mnoży wartości int16 i dodaje sąsiednie pary do int32"),
    "madd_pi16": ("Multiplies int16 values and adds neighbouring pairs into int32", "Mnoży wartości int16 i dodaje sąsiednie pary do int32"),
    "maddubs_epi16": ("Multiplies uint8 by int8 and adds neighbouring pairs into int16 with saturation", "Mnoży uint8 przez int8 i dodaje sąsiednie pary do int16 z nasyceniem"),
    "maddubs_pi16": ("Multiplies uint8 by int8 and adds neighbouring pairs into int16 with saturation", "Mnoży uint8 przez int8 i dodaje sąsiednie pary do int16 z nasyceniem"),
    "sad_epu8": ("Sums of absolute differences of groups of 8 bytes", "Sumy wartości bezwzględnych różnic w grupach po 8 bajtów"),
    "sad_pu8": ("Sum of absolute differences of 8 bytes", "Suma wartości bezwzględnych różnic 8 bajtów"),
    "dbsad_epu8": ("Sums of absolute differences of 4-byte blocks, blocks chosen by a constant", "Sumy wartości bezwzględnych różnic bloków po 4 bajty, bloki wybrane stałą"),
    "mpsadbw_epu8": ("Sums of absolute differences of one 4-byte block against blocks at successive positions", "Sumy różnic (wartości bezwzględne) jednego bloku 4 bajtów z blokami z kolejnych pozycji"),
    "dp_ps": ("Dot product of floats, a constant chooses the elements", "Iloczyn skalarny floatów, stała wybiera elementy"),
    "dp_pd": ("Dot product of doubles, a constant chooses the elements", "Iloczyn skalarny double'ów, stała wybiera elementy"),
    "minpos_epu16": ("Smallest uint16 and its position", "Najmniejsza wartość uint16 i jej pozycja"),
}


def _strings():
    out = {}
    for kind, en, pl in (("e", "with given lengths", "o podanych długościach"), ("i", "ended by zero", "zakończonych zerem")):
        base = "Compares two strings %s" % en
        pbase = "Porównuje dwa napisy %s" % pl
        for tail, e, p in (("i", "returns the index of the match", "zwraca indeks trafienia"),
                           ("m", "returns a mask of the matches", "zwraca maskę trafień"),
                           ("c", "returns 1 if there is any match", "zwraca 1, gdy jest jakiekolwiek trafienie"),
                           ("o", "returns bit 0 of the match result", "zwraca bit 0 wyniku porównania"),
                           ("s", "returns 1 if the first string ends within the block", "zwraca 1, gdy pierwszy napis kończy się w tym bloku"),
                           ("z", "returns 1 if the second string ends within the block", "zwraca 1, gdy drugi napis kończy się w tym bloku"),
                           ("a", "returns 1 if nothing matched and the second string goes on", "zwraca 1, gdy nic nie pasuje, a drugi napis trwa dalej")):
            out["cmp%sstr%s" % (kind, tail)] = ("%s, %s" % (base, e), "%s, %s" % (pbase, p))
    return out


def _more():
    out = {}
    for bits in ("128", "256"):
        for op, en, pl in (("enc", "encryption", "szyfrowanie"), ("dec", "decryption", "deszyfrowanie")):
            out["aes%s%skl_u8" % (op, bits)] = ("AES-%s %s of one block with a key handle (Key Locker)" % (bits, en), "%s AES-%s jednego bloku z uchwytem klucza (Key Locker)" % (pl.capitalize(), bits))
            out["aes%swide%skl_u8" % (op, bits)] = ("AES-%s %s of eight blocks with a key handle (Key Locker)" % (bits, en), "%s AES-%s ośmiu bloków z uchwytem klucza (Key Locker)" % (pl.capitalize(), bits))
        out["encodekey%s_u32" % bits] = ("Turns an AES-%s key into a key handle (Key Locker)" % bits, "Zamienia klucz AES-%s w uchwyt klucza (Key Locker)" % bits)
    for n in ("haddw_epi8", "haddw_epu8", "haddd_epi8", "haddd_epu8", "haddd_epi16", "haddd_epu16", "haddq_epi8", "haddq_epu8",
              "haddq_epi16", "haddq_epu16", "haddq_epi32", "haddq_epu32", "hsubw_epi8", "hsubd_epi16", "hsubq_epi32"):
        op, t = n.split("_")
        src = TYPES[t][1]
        dst = ("uint" if t.startswith("epu") else "int") + {"w": "16", "d": "32", "q": "64"}[op[-1]]
        sub = op.startswith("hsub")
        out[n] = ("%s neighbouring %s values into %s" % ("Subtracts" if sub else "Adds", src, dst), "%s sąsiednie wartości %s do %s" % ("Odejmuje" if sub else "Dodaje", src, dst))
    for t in ("epi8", "epi16", "epi32", "epi64", "epu8", "epu16", "epu32", "epu64"):
        x = TYPES[t][1]
        out["com_" + t] = ("Compares %s values, the condition given by a constant" % x, "Porównuje wartości %s, warunek podany stałą" % x)
        for c in ("eq", "neq", "lt", "le", "gt", "ge"):
            out["com%s_%s" % (c, t)] = ("Compares %s (%s): all ones where true, else zeros" % (x, CMP[c][0]), "Porównuje %s (%s): gdzie prawda same jedynki, inaczej zera" % (x, CMP[c][1]))
        out["comtrue_" + t] = ("Gives all ones", "Daje same jedynki")
        out["comfalse_" + t] = ("Gives all zeros", "Daje same zera")
    for t in ("epi8", "epi16", "epi32", "epi64"):
        x = TYPES[t][1]
        out["rot_" + t] = ("Rotates %s by per-element counts (negative: to the right)" % x, "Obraca elementy %s o osobne liczby bitów (ujemne: w prawo)" % x)
        out["roti_" + t] = ("Rotates %s by a constant" % x, "Obraca elementy %s o stałą" % x)
        out["sha_" + t] = ("Shifts %s by per-element counts, keeping the sign (negative: to the right)" % x, "Przesuwa %s o osobne liczby bitów, z zachowaniem znaku (ujemne: w prawo)" % x)
        out["shl_" + t] = ("Shifts %s by per-element counts, filling with zeros (negative: to the right)" % x, "Przesuwa %s o osobne liczby bitów, dopełniając zerami (ujemne: w prawo)" % x)
    for op, en, pl in (("macc", "a×b+c", "a×b+c"), ("msub", "a×b−c", "a×b−c"), ("nmacc", "−(a×b)+c", "−(a×b)+c"), ("nmsub", "−(a×b)−c", "−(a×b)−c"),
                       ("maddsub", "a×b−c in even positions, a×b+c in odd ones", "a×b−c na pozycjach parzystych, a×b+c na nieparzystych"),
                       ("msubadd", "a×b+c in even positions, a×b−c in odd ones", "a×b+c na pozycjach parzystych, a×b−c na nieparzystych")):
        for t in ("ps", "pd", "ss", "sd"):
            if t in ("ss", "sd"):
                out["%s_%s" % (op, t)] = ("%s on the lowest %s only" % (en, TYPES[t][1]), "%s tylko na najniższym %s" % (pl, TYPES[t][1]))
            else:
                out["%s_%s" % (op, t)] = ("%s, each %s" % (en, TYPES[t][1]), "%s, dla każdego %s" % (pl, TYPES[t][1]))
    for n, a, sat in (("macc_epi16", "int16", 0), ("maccs_epi16", "int16", 1), ("macc_epi32", "int32", 0), ("maccs_epi32", "int32", 1)):
        out[n] = ("Multiplies %s values and adds the third argument%s" % (a, ", with saturation" if sat else ""), "Mnoży wartości %s i dodaje trzeci argument%s" % (a, ", z nasyceniem" if sat else ""))
    for n, sat in (("maccd_epi16", 0), ("maccsd_epi16", 1)):
        out[n] = ("Multiplies int16 values, adds them to the int32 values of the third argument%s" % (", with saturation" if sat else ""), "Mnoży wartości int16 i dodaje do int32 z trzeciego argumentu%s" % (", z nasyceniem" if sat else ""))
    for n, sat in (("maddd_epi16", 0), ("maddsd_epi16", 1)):
        out[n] = ("Multiplies int16 values, adds neighbouring products and the third argument into int32%s" % (", with saturation" if sat else ""), "Mnoży wartości int16, sąsiednie iloczyny i trzeci argument dodaje do int32%s" % (", z nasyceniem" if sat else ""))
    for n, odd, sat in (("macclo_epi32", 0, 0), ("macchi_epi32", 1, 0), ("maccslo_epi32", 0, 1), ("maccshi_epi32", 1, 1)):
        out[n] = ("Multiplies the %s-numbered int32 values, adds to int64 values%s" % ("odd" if odd else "even", ", with saturation" if sat else ""),
                  "Mnoży int32 z %s pozycji i dodaje do int64%s" % ("nieparzystych" if odd else "parzystych", ", z nasyceniem" if sat else ""))
    for t, x in (("ps", "float"), ("pd", "double")):
        out["frcz_" + t] = ("Takes the fraction part of each %s" % x, "Bierze część ułamkową każdego %s" % x)
        out["permute2_" + t] = ("Picks %s from two vectors (or zero) by a selector" % x, "Wybiera %s z dwóch wektorów (albo zero) według selektora" % x)
    for t, x in (("ss", "float"), ("sd", "double")):
        out["frcz_" + t] = ("Takes the fraction part of the lowest %s" % x, "Bierze część ułamkową najniższego %s" % x)
    out["perm_epi8"] = ("Picks bytes from two vectors by a selector, which can also change them", "Wybiera bajty z dwóch wektorów według selektora, który może je też zmienić")
    out["cmov_si128"] = out["cmov_si256"] = ("Takes each bit from one of two arguments, chosen by the third", "Bierze każdy bit z jednego z dwóch argumentów, wybór trzecim")
    out["extracti_si64"] = out["extract_si64"] = ("Cuts a field of bits out of the low 64 bits", "Wycina pole bitów z dolnych 64 bitów")
    out["insert_si64"] = out["inserti_si64"] = ("Puts a field of bits into the low 64 bits", "Wstawia pole bitów do dolnych 64 bitów")
    out["loadiwkey"] = ("Loads the internal wrapping key of Key Locker", "Ładuje wewnętrzny klucz opakowujący Key Locker")
    out["set_ps1"] = ("Fills all floats with one value", "Wypełnia wszystkie floaty jedną wartością")
    out["set_pd1"] = ("Fills both doubles with one value", "Wypełnia obie liczby double jedną wartością")
    return out


EXACT_MM = dict(_more(), **_strings(), **{
    "aesenc_si128": ("One round of AES encryption", "Jedna runda szyfrowania AES"),
    "aesenclast_si128": ("The last round of AES encryption", "Ostatnia runda szyfrowania AES"),
    "aesdec_si128": ("One round of AES decryption", "Jedna runda deszyfrowania AES"),
    "aesdeclast_si128": ("The last round of AES decryption", "Ostatnia runda deszyfrowania AES"),
    "aesenc_epi128": ("One round of AES encryption on every 128-bit block", "Jedna runda szyfrowania AES w każdym bloku 128-bitowym"),
    "aesenclast_epi128": ("The last round of AES encryption on every 128-bit block", "Ostatnia runda szyfrowania AES w każdym bloku 128-bitowym"),
    "aesdec_epi128": ("One round of AES decryption on every 128-bit block", "Jedna runda deszyfrowania AES w każdym bloku 128-bitowym"),
    "aesdeclast_epi128": ("The last round of AES decryption on every 128-bit block", "Ostatnia runda deszyfrowania AES w każdym bloku 128-bitowym"),
    "aesimc_si128": ("Prepares an AES round key for decryption (inverse MixColumns)", "Przygotowuje klucz rundy AES do deszyfrowania (odwrotne MixColumns)"),
    "aeskeygenassist_si128": ("A helper step for making AES round keys", "Krok pomocniczy przy wyliczaniu kluczy rund AES"),
    "clmulepi64_si128": ("Carry-less multiplication of two chosen 64-bit halves", "Mnożenie bez przeniesień dwóch wybranych 64-bitowych połówek"),
    "clmulepi64_epi128": ("Carry-less multiplication of chosen 64-bit halves, in every 128-bit block", "Mnożenie bez przeniesień wybranych 64-bitowych połówek w każdym bloku 128-bitowym"),
    "sha1msg1_epu32": ("SHA-1: first step of preparing the next message words", "SHA-1: pierwszy krok przygotowania kolejnych słów wiadomości"),
    "sha1msg2_epu32": ("SHA-1: second step of preparing the next message words", "SHA-1: drugi krok przygotowania kolejnych słów wiadomości"),
    "sha1nexte_epu32": ("SHA-1: computes the state variable E for the next rounds", "SHA-1: wylicza zmienną stanu E dla kolejnych rund"),
    "sha1rnds4_epu32": ("SHA-1: four rounds", "SHA-1: cztery rundy"),
    "sha256msg1_epu32": ("SHA-256: first step of preparing the next message words", "SHA-256: pierwszy krok przygotowania kolejnych słów wiadomości"),
    "sha256msg2_epu32": ("SHA-256: second step of preparing the next message words", "SHA-256: drugi krok przygotowania kolejnych słów wiadomości"),
    "sha256rnds2_epu32": ("SHA-256: two rounds", "SHA-256: dwie rundy"),
    "sha512msg1_epi64": ("SHA-512: first step of preparing the next message words", "SHA-512: pierwszy krok przygotowania kolejnych słów wiadomości"),
    "sha512msg2_epi64": ("SHA-512: second step of preparing the next message words", "SHA-512: drugi krok przygotowania kolejnych słów wiadomości"),
    "sha512rnds2_epi64": ("SHA-512: two rounds", "SHA-512: dwie rundy"),
    "sm3msg1_epi32": ("SM3: first step of preparing message words", "SM3: pierwszy krok przygotowania słów wiadomości"),
    "sm3msg2_epi32": ("SM3: second step of preparing message words", "SM3: drugi krok przygotowania słów wiadomości"),
    "sm3rnds2_epi32": ("SM3: two rounds", "SM3: dwie rundy"),
    "sm4key4_epi32": ("SM4: four rounds of making round keys", "SM4: cztery rundy wyliczania kluczy rund"),
    "sm4rnds4_epi32": ("SM4: four rounds of encryption", "SM4: cztery rundy szyfrowania"),
    "crc32_u8": ("Adds 8 bits to a CRC-32C checksum", "Dolicza 8 bitów do sumy kontrolnej CRC-32C"),
    "crc32_u16": ("Adds 16 bits to a CRC-32C checksum", "Dolicza 16 bitów do sumy kontrolnej CRC-32C"),
    "crc32_u32": ("Adds 32 bits to a CRC-32C checksum", "Dolicza 32 bity do sumy kontrolnej CRC-32C"),
    "crc32_u64": ("Adds 64 bits to a CRC-32C checksum", "Dolicza 64 bity do sumy kontrolnej CRC-32C"),
    "empty": ("Ends the use of MMX registers (needed before floating-point code)", "Kończy używanie rejestrów MMX (potrzebne przed kodem zmiennoprzecinkowym)"),
    "pause": ("Hint that the program is waiting in a loop", "Wskazówka, że program czeka w pętli"),
    "lfence": ("Barrier: later loads wait for earlier ones", "Bariera: późniejsze odczyty czekają na wcześniejsze"),
    "sfence": ("Barrier for writes to memory", "Bariera dla zapisów do pamięci"),
    "mfence": ("Barrier for reads and writes of memory", "Bariera dla odczytów i zapisów pamięci"),
    "clflush": ("Removes a cache line from the caches", "Usuwa linię z pamięci podręcznej"),
    "clflushopt": ("Removes a cache line from the caches, with weaker ordering", "Usuwa linię z pamięci podręcznej, ze słabszą kolejnością"),
    "clwb": ("Writes a cache line back to memory", "Zapisuje linię pamięci podręcznej do pamięci"),
    "cldemote": ("Hint to move a cache line to a farther cache", "Wskazówka, by przenieść linię do dalszej pamięci podręcznej"),
    "prefetch": ("Hint to fetch data into the cache early", "Wskazówka, by wcześniej pobrać dane do pamięci podręcznej"),
    "monitor": ("Sets an address for MWAIT to watch", "Wskazuje adres, który ma obserwować MWAIT"),
    "mwait": ("Waits for a write to the watched address", "Czeka na zapis pod obserwowany adres"),
    "getcsr": ("Reads the control register of floating-point operations (MXCSR)", "Czyta rejestr sterujący obliczeń zmiennoprzecinkowych (MXCSR)"),
    "setcsr": ("Writes the control register of floating-point operations (MXCSR)", "Zapisuje rejestr sterujący obliczeń zmiennoprzecinkowych (MXCSR)"),
    "zeroall": ("Zeroes all vector registers", "Zeruje wszystkie rejestry wektorowe"),
    "zeroupper": ("Zeroes the upper parts of the vector registers", "Zeruje górne części rejestrów wektorowych"),
    "loadh_pd": ("Reads a double from memory into the upper half, keeps the lower one", "Czyta double z pamięci do górnej połowy, dolną zostawia"),
    "loadl_pd": ("Reads a double from memory into the lower half, keeps the upper one", "Czyta double z pamięci do dolnej połowy, górną zostawia"),
    "loadh_pi": ("Reads two floats from memory into the upper half, keeps the lower one", "Czyta dwa floaty z pamięci do górnej połowy, dolną zostawia"),
    "loadl_pi": ("Reads two floats from memory into the lower half, keeps the upper one", "Czyta dwa floaty z pamięci do dolnej połowy, górną zostawia"),
    "storeh_pd": ("Writes the upper double to memory", "Zapisuje górny double w pamięci"),
    "storel_pd": ("Writes the lower double to memory", "Zapisuje dolny double w pamięci"),
    "storeh_pi": ("Writes the upper two floats to memory", "Zapisuje górne dwa floaty w pamięci"),
    "storel_pi": ("Writes the lower two floats to memory", "Zapisuje dolne dwa floaty w pamięci"),
    "load1_ps": ("Reads one float from memory into all elements", "Czyta jeden float z pamięci do wszystkich elementów"),
    "load_ps1": ("Reads one float from memory into all elements", "Czyta jeden float z pamięci do wszystkich elementów"),
    "load1_pd": ("Reads one double from memory into all elements", "Czyta jeden double z pamięci do wszystkich elementów"),
    "load_pd1": ("Reads one double from memory into all elements", "Czyta jeden double z pamięci do wszystkich elementów"),
    "loaddup_pd": ("Reads one double from memory into all elements", "Czyta jeden double z pamięci do wszystkich elementów"),
    "store1_ps": ("Writes the lowest float to memory four times", "Zapisuje najniższy float w pamięci cztery razy"),
    "store_ps1": ("Writes the lowest float to memory four times", "Zapisuje najniższy float w pamięci cztery razy"),
    "store1_pd": ("Writes the lowest double to memory twice", "Zapisuje najniższy double w pamięci dwa razy"),
    "store_pd1": ("Writes the lowest double to memory twice", "Zapisuje najniższy double w pamięci dwa razy"),
    "loadr_ps": ("Reads 4 floats from memory in reverse order", "Czyta 4 floaty z pamięci w odwrotnej kolejności"),
    "loadr_pd": ("Reads 2 doubles from memory in reverse order", "Czyta 2 liczby double z pamięci w odwrotnej kolejności"),
    "storer_ps": ("Writes 4 floats to memory in reverse order", "Zapisuje 4 floaty w pamięci w odwrotnej kolejności"),
    "storer_pd": ("Writes 2 doubles to memory in reverse order", "Zapisuje 2 liczby double w pamięci w odwrotnej kolejności"),
    "set_m128": ("Joins two 128-bit values, the first argument goes on top", "Łączy dwie wartości 128-bitowe, pierwszy argument trafia na górę"),
    "set_m128d": ("Joins two 128-bit values, the first argument goes on top", "Łączy dwie wartości 128-bitowe, pierwszy argument trafia na górę"),
    "set_m128i": ("Joins two 128-bit values, the first argument goes on top", "Łączy dwie wartości 128-bitowe, pierwszy argument trafia na górę"),
    "setr_m128": ("Joins two 128-bit values, the first argument goes at the bottom", "Łączy dwie wartości 128-bitowe, pierwszy argument trafia na dół"),
    "setr_m128d": ("Joins two 128-bit values, the first argument goes at the bottom", "Łączy dwie wartości 128-bitowe, pierwszy argument trafia na dół"),
    "setr_m128i": ("Joins two 128-bit values, the first argument goes at the bottom", "Łączy dwie wartości 128-bitowe, pierwszy argument trafia na dół"),
    "loadu2_m128": ("Reads two 128-bit halves from two addresses", "Czyta dwie 128-bitowe połówki spod dwóch adresów"),
    "loadu2_m128d": ("Reads two 128-bit halves from two addresses", "Czyta dwie 128-bitowe połówki spod dwóch adresów"),
    "loadu2_m128i": ("Reads two 128-bit halves from two addresses", "Czyta dwie 128-bitowe połówki spod dwóch adresów"),
    "storeu2_m128": ("Writes the two 128-bit halves to two addresses", "Zapisuje dwie 128-bitowe połówki pod dwa adresy"),
    "storeu2_m128d": ("Writes the two 128-bit halves to two addresses", "Zapisuje dwie 128-bitowe połówki pod dwa adresy"),
    "storeu2_m128i": ("Writes the two 128-bit halves to two addresses", "Zapisuje dwie 128-bitowe połówki pod dwa adresy"),
    "maskmoveu_si128": ("Writes to memory the bytes whose mask byte has the top bit set", "Zapisuje w pamięci bajty, których bajt maski ma ustawiony najstarszy bit"),
    "maskmove_si64": ("Writes to memory the bytes whose mask byte has the top bit set", "Zapisuje w pamięci bajty, których bajt maski ma ustawiony najstarszy bit"),
})


# old MMX names that mean the same as a newer one
_M = {"packssdw": "_mm_packs_pi32", "packsswb": "_mm_packs_pi16", "packuswb": "_mm_packs_pu16",
      "paddb": "_mm_add_pi8", "paddw": "_mm_add_pi16", "paddd": "_mm_add_pi32", "paddsb": "_mm_adds_pi8",
      "paddsw": "_mm_adds_pi16", "paddusb": "_mm_adds_pu8", "paddusw": "_mm_adds_pu16", "psubb": "_mm_sub_pi8",
      "psubw": "_mm_sub_pi16", "psubd": "_mm_sub_pi32", "psubsb": "_mm_subs_pi8", "psubsw": "_mm_subs_pi16",
      "psubusb": "_mm_subs_pu8", "psubusw": "_mm_subs_pu16", "pand": "_mm_and_si64", "pandn": "_mm_andnot_si64",
      "por": "_mm_or_si64", "pxor": "_mm_xor_si64", "pavgb": "_mm_avg_pu8", "pavgw": "_mm_avg_pu16",
      "pcmpeqb": "_mm_cmpeq_pi8", "pcmpeqw": "_mm_cmpeq_pi16", "pcmpeqd": "_mm_cmpeq_pi32",
      "pcmpgtb": "_mm_cmpgt_pi8", "pcmpgtw": "_mm_cmpgt_pi16", "pcmpgtd": "_mm_cmpgt_pi32",
      "pextrw": "_mm_extract_pi16", "pinsrw": "_mm_insert_pi16", "pmaddwd": "_mm_madd_pi16",
      "pmaxsw": "_mm_max_pi16", "pmaxub": "_mm_max_pu8", "pminsw": "_mm_min_pi16", "pminub": "_mm_min_pu8",
      "pmovmskb": "_mm_movemask_pi8", "pmulhuw": "_mm_mulhi_pu16", "pmulhw": "_mm_mulhi_pi16",
      "pmullw": "_mm_mullo_pi16", "psadbw": "_mm_sad_pu8", "pshufw": "_mm_shuffle_pi16",
      "pslld": "_mm_sll_pi32", "pslldi": "_mm_slli_pi32", "psllq": "_mm_sll_si64", "psllqi": "_mm_slli_si64",
      "psllw": "_mm_sll_pi16", "psllwi": "_mm_slli_pi16", "psrad": "_mm_sra_pi32", "psradi": "_mm_srai_pi32",
      "psraw": "_mm_sra_pi16", "psrawi": "_mm_srai_pi16", "psrld": "_mm_srl_pi32", "psrldi": "_mm_srli_pi32",
      "psrlq": "_mm_srl_si64", "psrlqi": "_mm_srli_si64", "psrlw": "_mm_srl_pi16", "psrlwi": "_mm_srli_pi16",
      "punpckhbw": "_mm_unpackhi_pi8", "punpckhwd": "_mm_unpackhi_pi16", "punpckhdq": "_mm_unpackhi_pi32",
      "punpcklbw": "_mm_unpacklo_pi8", "punpcklwd": "_mm_unpacklo_pi16", "punpckldq": "_mm_unpacklo_pi32",
      "maskmovq": "_mm_maskmove_si64", "empty": "_mm_empty", "from_int": "_mm_cvtsi32_si64",
      "from_int64": "_mm_cvtsi64_m64", "to_int": "_mm_cvtsi64_si32", "to_int64": "_mm_cvtm64_si64"}

MASKOPS = {"add": ("Adds two %s-bit masks as numbers", "Dodaje dwie maski %s-bitowe jak liczby"),
           "and": ("Bitwise AND of two %s-bit masks", "AND dwóch masek %s-bitowych"),
           "andn": ("Bitwise AND of the second %s-bit mask with the negated first", "AND drugiej maski %s-bitowej z zanegowaną pierwszą"),
           "or": ("Bitwise OR of two %s-bit masks", "OR dwóch masek %s-bitowych"),
           "xor": ("Bitwise XOR of two %s-bit masks", "XOR dwóch masek %s-bitowych"),
           "xnor": ("Negated XOR of two %s-bit masks", "Zanegowany XOR dwóch masek %s-bitowych"),
           "not": ("Negates a %s-bit mask", "Neguje maskę %s-bitową"),
           "shiftli": ("Shifts a %s-bit mask left", "Przesuwa maskę %s-bitową w lewo"),
           "shiftri": ("Shifts a %s-bit mask right", "Przesuwa maskę %s-bitową w prawo")}
TESTOPS = {"ortestz": ("Returns 1 if the OR of two %s-bit masks is all zeros", "Zwraca 1, gdy OR dwóch masek %s-bitowych to same zera"),
           "ortestc": ("Returns 1 if the OR of two %s-bit masks is all ones", "Zwraca 1, gdy OR dwóch masek %s-bitowych to same jedynki"),
           "testz": ("Returns 1 if the AND of two %s-bit masks is all zeros", "Zwraca 1, gdy AND dwóch masek %s-bitowych to same zera"),
           "testc": ("Returns 1 if (NOT first) AND second is all zeros (%s-bit masks)", "Zwraca 1, gdy (NOT pierwsza) AND druga to same zera (maski %s-bitowe)")}


def _exact():
    x = {}

    def put(names, en, pl):
        for n in names.split():
            x[n] = (en, pl)

    for bits in ("8", "16", "32", "64"):
        for op, (en, pl) in MASKOPS.items():
            put("_k%s_mask%s" % (op, bits), en % bits, pl % bits)
        for op, (en, pl) in TESTOPS.items():
            put("_k%s_mask%s_u8" % (op, bits), en % bits, pl % bits)
        put("_cvtmask%s_u32 _cvtmask%s_u64" % (bits, bits), "Returns a %s-bit mask as an integer" % bits, "Zwraca maskę %s-bitową jako liczbę" % bits)
        put("_cvtu32_mask%s _cvtu64_mask%s" % (bits, bits), "Makes a %s-bit mask from an integer" % bits, "Tworzy maskę %s-bitową z liczby" % bits)
        put("_load_mask%s" % bits, "Reads a %s-bit mask from memory" % bits, "Czyta maskę %s-bitową z pamięci" % bits)
        put("_store_mask%s" % bits, "Writes a %s-bit mask to memory" % bits, "Zapisuje maskę %s-bitową w pamięci" % bits)
    for op in ("and", "andn", "or", "xor", "xnor", "not"):
        en, pl = MASKOPS[op]
        put("_mm512_k%s" % op, en % "16", pl % "16")
    put("_mm512_kmov", "Copies a 16-bit mask", "Kopiuje maskę 16-bitową")
    put("_mm512_kortestz", "Returns 1 if the OR of two 16-bit masks is all zeros", "Zwraca 1, gdy OR dwóch masek 16-bitowych to same zera")
    put("_mm512_kortestc", "Returns 1 if the OR of two 16-bit masks is all ones", "Zwraca 1, gdy OR dwóch masek 16-bitowych to same jedynki")
    for name, b in (("_mm512_kunpackb", 8), ("_mm512_kunpackw", 16), ("_mm512_kunpackd", 32)):
        put(name, "Joins the low %d bits of two masks" % b, "Łączy dolne %d bity dwóch masek" % b if b == 32 else "Łączy dolne %d bitów dwóch masek" % b)
    put("_mm512_int2mask", "Makes a 16-bit mask from an integer", "Tworzy maskę 16-bitową z liczby")
    put("_mm512_mask2int", "Returns a 16-bit mask as an integer", "Zwraca maskę 16-bitową jako liczbę")

    put("_cvtsh_ss", "Converts one fp16 to float", "Zamienia jeden fp16 na float")
    put("_cvtss_sh", "Converts one float to fp16", "Zamienia jeden float na fp16")
    for n, a, b in (("_castf32_u32", "float", "uint32"), ("_castu32_f32", "uint32", "float"),
                    ("_castf64_u64", "double", "uint64"), ("_castu64_f64", "uint64", "double")):
        put(n, "The bits of a %s as a %s, unchanged" % (a, b), "Bity liczby %s jako %s, bez zmian" % (a, b))

    for b in ("16", "32", "64"):
        put("__lzcnt%s" % b, "Counts the leading zero bits of a %s-bit integer" % b, "Liczy zera od najstarszego bitu liczby %s-bitowej" % b)
    put("_lzcnt_u32", "Counts the leading zero bits of a 32-bit integer", "Liczy zera od najstarszego bitu liczby 32-bitowej")
    put("_lzcnt_u64", "Counts the leading zero bits of a 64-bit integer", "Liczy zera od najstarszego bitu liczby 64-bitowej")
    for names, b in (("_tzcnt_u16 __tzcnt_u16", 16), ("_tzcnt_u32 __tzcnt_u32 _mm_tzcnt_32", 32), ("_tzcnt_u64 __tzcnt_u64 _mm_tzcnt_64", 64)):
        put(names, "Counts the trailing zero bits of a %d-bit integer" % b, "Liczy zera od najmłodszego bitu liczby %d-bitowej" % b)
    put("_popcnt32 __popcntd", "Counts the bits set to 1 in a 32-bit integer", "Liczy jedynki w liczbie 32-bitowej")
    put("_popcnt64 __popcntq", "Counts the bits set to 1 in a 64-bit integer", "Liczy jedynki w liczbie 64-bitowej")
    put("_mm_popcnt_u32", "Counts the bits set to 1 in a 32-bit integer", "Liczy jedynki w liczbie 32-bitowej")
    put("_mm_popcnt_u64", "Counts the bits set to 1 in a 64-bit integer", "Liczy jedynki w liczbie 64-bitowej")
    put("_bit_scan_forward __bsfd", "Position of the lowest set bit (32-bit)", "Pozycja najmłodszej jedynki (32 bity)")
    put("_bit_scan_reverse __bsrd", "Position of the highest set bit (32-bit)", "Pozycja najstarszej jedynki (32 bity)")
    put("__bsfq", "Position of the lowest set bit (64-bit)", "Pozycja najmłodszej jedynki (64 bity)")
    put("__bsrq", "Position of the highest set bit (64-bit)", "Pozycja najstarszej jedynki (64 bity)")
    put("_bswap __bswapd", "Reverses the order of the bytes (32-bit)", "Odwraca kolejność bajtów (32 bity)")
    put("_bswap64 __bswapq", "Reverses the order of the bytes (64-bit)", "Odwraca kolejność bajtów (64 bity)")
    for w in ("32", "64"):
        bit = "bity"
        put("__andn_u%s _andn_u%s" % (w, w), "(NOT a) AND b on %s-bit integers" % w, "(NOT a) AND b na liczbach %s-bitowych" % w)
        put("__bextr_u%s _bextr_u%s" % (w, w) , "Cuts a field of bits out of a %s-bit integer" % w, "Wycina pole bitów z liczby %s-bitowej" % w)
        put("_bextr2_u%s" % w, "Cuts a field of bits out of a %s-bit integer (start and length in one argument)" % w, "Wycina pole bitów z liczby %s-bitowej (początek i długość w jednym argumencie)" % w)
        put("_bextri_u%s __bextri_u%s" % (w, w), "Cuts a field of bits, given by a constant, out of a %s-bit integer" % w, "Wycina z liczby %s-bitowej pole bitów podane stałą" % w)
        put("__blsi_u%s _blsi_u%s" % (w, w), "Leaves only the lowest set bit (%s-bit)" % w, "Zostawia tylko najmłodszą jedynkę (%s %s)" % (w, bit))
        put("__blsr_u%s _blsr_u%s" % (w, w), "Clears the lowest set bit (%s-bit)" % w, "Kasuje najmłodszą jedynkę (%s %s)" % (w, bit))
        put("__blsmsk_u%s _blsmsk_u%s" % (w, w), "Ones up to and including the lowest set bit (%s-bit)" % w, "Jedynki aż do najmłodszej jedynki włącznie (%s %s)" % (w, bit))
        put("_bzhi_u%s" % w, "Clears the bits from a given position up (%s-bit)" % w, "Zeruje bity od podanej pozycji w górę (%s %s)" % (w, bit))
        put("_pdep_u%s" % w, "Spreads the low bits over the positions set in a mask (%s-bit)" % w, "Rozkłada młodsze bity na pozycje wskazane maską (%s %s)" % (w, bit))
        put("_pext_u%s" % w, "Collects the bits selected by a mask into the low end (%s-bit)" % w, "Zbiera bity wskazane maską na młodszy koniec (%s %s)" % (w, bit))
        put("_mulx_u%s" % w, "Unsigned multiplication giving both halves of the product (%s-bit)" % w, "Mnożenie bez znaku, obie połowy iloczynu (%s %s)" % (w, bit))
        put("__blcfill_u%s _blcfill_u%s" % (w, w), "x AND (x+1) (%s-bit)" % w, "x AND (x+1) (%s %s)" % (w, bit))
        put("__blci_u%s _blci_u%s" % (w, w), "x OR NOT (x+1) (%s-bit)" % w, "x OR NOT (x+1) (%s %s)" % (w, bit))
        put("__blcic_u%s _blcic_u%s" % (w, w), "(NOT x) AND (x+1) (%s-bit)" % w, "(NOT x) AND (x+1) (%s %s)" % (w, bit))
        put("__blcmsk_u%s _blcmsk_u%s" % (w, w), "x XOR (x+1) (%s-bit)" % w, "x XOR (x+1) (%s %s)" % (w, bit))
        put("__blcs_u%s _blcs_u%s" % (w, w), "x OR (x+1) (%s-bit)" % w, "x OR (x+1) (%s %s)" % (w, bit))
        put("__blsfill_u%s _blsfill_u%s" % (w, w), "x OR (x−1) (%s-bit)" % w, "x OR (x−1) (%s %s)" % (w, bit))
        put("__blsic_u%s _blsic_u%s" % (w, w), "(NOT x) OR (x−1) (%s-bit)" % w, "(NOT x) OR (x−1) (%s %s)" % (w, bit))
        put("__t1mskc_u%s _t1mskc_u%s" % (w, w), "(NOT x) OR (x+1) (%s-bit)" % w, "(NOT x) OR (x+1) (%s %s)" % (w, bit))
        put("__tzmsk_u%s _tzmsk_u%s" % (w, w), "(NOT x) AND (x−1) (%s-bit)" % w, "(NOT x) AND (x−1) (%s %s)" % (w, bit))
        put("_addcarry_u%s _addcarryx_u%s" % (w, w), "Adds with carry in and out (%s-bit)" % w, "Dodaje z przeniesieniem na wejściu i wyjściu (%s %s)" % (w, bit))
        put("_subborrow_u%s" % w, "Subtracts with borrow in and out (%s-bit)" % w, "Odejmuje z pożyczką na wejściu i wyjściu (%s %s)" % (w, bit))
    for suffix, b in (("", 32), ("64", 64)):
        put("_bittest%s" % suffix, "Returns a chosen bit of a number in memory", "Zwraca wybrany bit liczby w pamięci")
        put("_bittestandset%s" % suffix, "Returns a bit in memory and sets it to 1", "Zwraca bit w pamięci i ustawia go na 1")
        put("_bittestandreset%s" % suffix, "Returns a bit in memory and clears it", "Zwraca bit w pamięci i go zeruje")
        put("_bittestandcomplement%s" % suffix, "Returns a bit in memory and flips it", "Zwraca bit w pamięci i go odwraca")
    for c, b in (("b", 8), ("w", 16), ("d", 32), ("q", 64)):
        put("__rol%s" % c, "Rotates a %d-bit integer left" % b, "Obraca liczbę %d-bitową w lewo" % b)
        put("__ror%s" % c, "Rotates a %d-bit integer right" % b, "Obraca liczbę %d-bitową w prawo" % b)
        put("__crc32%s" % c, "Adds %d bits to a CRC-32C checksum" % b, "Dolicza bity (%d) do sumy kontrolnej CRC-32C" % b)
    put("_rotl", "Rotates a 32-bit integer left", "Obraca liczbę 32-bitową w lewo")
    put("_rotr", "Rotates a 32-bit integer right", "Obraca liczbę 32-bitową w prawo")
    put("_rotwl", "Rotates a 16-bit integer left", "Obraca liczbę 16-bitową w lewo")
    put("_rotwr", "Rotates a 16-bit integer right", "Obraca liczbę 16-bitową w prawo")
    for b in ("16", "32", "64"):
        put("_loadbe_i%s" % b, "Reads a %s-bit integer from memory with its bytes reversed" % b, "Czyta z pamięci liczbę %s-bitową z odwróconą kolejnością bajtów" % b)
        put("_storebe_i%s" % b, "Writes a %s-bit integer to memory with its bytes reversed" % b, "Zapisuje w pamięci liczbę %s-bitową z odwróconą kolejnością bajtów" % b)
        put("_rdrand%s_step" % b, "A random %s-bit number from the processor; returns 0 if none was ready" % b, "Losowa liczba %s-bitowa z procesora; zwraca 0, gdy nie była gotowa" % b)
        put("_rdseed%s_step" % b, "A %s-bit seed from the processor's entropy source; returns 0 if none was ready" % b, "Ziarno %s-bitowe ze źródła entropii procesora; zwraca 0, gdy nie było gotowe" % b)
    put("_rdtsc", "Reads the processor's time-stamp counter", "Czyta licznik taktów procesora")
    put("__rdtscp", "Reads the time-stamp counter and the processor number", "Czyta licznik taktów i numer procesora")
    put("__rdpmc _rdpmc", "Reads a performance counter", "Czyta licznik wydajności")
    put("__aperf", "Reads the counter of actual clock cycles (APERF)", "Czyta licznik rzeczywistych taktów (APERF)")
    put("__mperf", "Reads the counter of reference clock cycles (MPERF)", "Czyta licznik taktów odniesienia (MPERF)")
    put("__rdpru", "Reads a processor register available to programs (RDPRU)", "Czyta rejestr procesora dostępny dla programów (RDPRU)")
    put("_rdpid", "Reads the number of the current processor core", "Czyta numer bieżącego rdzenia procesora")
    put("__readeflags", "Reads the flags register", "Czyta rejestr flag")
    put("__writeeflags", "Writes the flags register", "Zapisuje rejestr flag")
    put("__cpuid __cpuid_count", "Asks the processor about itself (CPUID)", "Pyta procesor o jego cechy (CPUID)")
    put("__get_cpuid_max", "The highest CPUID leaf the processor supports", "Najwyższy numer liścia CPUID obsługiwany przez procesor")
    put("_mm_getcsr", "Reads the control register of floating-point operations (MXCSR)", "Czyta rejestr sterujący obliczeń zmiennoprzecinkowych (MXCSR)")
    for part, en, pl in (("ROUNDING_MODE", "the rounding mode", "tryb zaokrąglania"), ("EXCEPTION_MASK", "which exceptions are masked", "które wyjątki są zamaskowane"),
                         ("EXCEPTION_STATE", "the exception flags", "flagi wyjątków"), ("FLUSH_ZERO_MODE", "the flush-to-zero setting", "ustawienie zerowania małych wyników (FTZ)"),
                         ("DENORMALS_ZERO_MODE", "the denormals-are-zero setting", "ustawienie traktowania liczb zdenormalizowanych jak zera (DAZ)")):
        put("_MM_GET_" + part, "Reads %s from MXCSR" % en, "Czyta z MXCSR: %s" % pl)
        put("_MM_SET_" + part, "Sets %s in MXCSR" % en, "Ustawia w MXCSR: %s" % pl)
    put("_MM_SHUFFLE", "Builds the constant for a shuffle from four indexes", "Składa stałą dla przestawiania z czterech indeksów")
    put("_MM_TRANSPOSE4_PS", "Transposes a 4 × 4 matrix of floats", "Transponuje macierz 4 × 4 floatów")

    for n in ("_xsave", "_xsave64", "_xsavec", "_xsavec64", "_xsaveopt", "_xsaveopt64", "_xsaves", "_xsaves64"):
        put(n, "Saves the processor state to memory", "Zapisuje stan procesora w pamięci")
    for n in ("_xrstor", "_xrstor64", "_xrstors", "_xrstors64"):
        put(n, "Restores the processor state from memory", "Przywraca stan procesora z pamięci")
    put("_fxsave _fxsave64", "Saves the floating-point and SSE state to memory", "Zapisuje stan jednostki zmiennoprzecinkowej i SSE w pamięci")
    put("_fxrstor _fxrstor64", "Restores the floating-point and SSE state from memory", "Przywraca stan jednostki zmiennoprzecinkowej i SSE z pamięci")
    put("_xgetbv", "Reads an extended control register", "Czyta rozszerzony rejestr sterujący")
    put("_xsetbv", "Writes an extended control register", "Zapisuje rozszerzony rejestr sterujący")
    put("_xbegin", "Starts a hardware transaction", "Rozpoczyna transakcję sprzętową")
    put("_xend", "Commits a hardware transaction", "Zatwierdza transakcję sprzętową")
    put("_xabort", "Aborts a hardware transaction", "Przerywa transakcję sprzętową")
    put("_xtest", "Tells whether a transaction is running", "Mówi, czy trwa transakcja")
    put("_xabort_code", "Takes the abort code out of a transaction status", "Wyciąga kod przerwania ze statusu transakcji")
    for kind, reg in (("fs", "FS"), ("gs", "GS")):
        for b in ("32", "64"):
            put("_read%sbase_u%s" % (kind, b), "Reads the %s segment base (%s-bit)" % (reg, b), "Czyta adres bazowy segmentu %s (%s bity)" % (reg, b))
            put("_write%sbase_u%s" % (kind, b), "Writes the %s segment base (%s-bit)" % (reg, b), "Zapisuje adres bazowy segmentu %s (%s bity)" % (reg, b))
    put("_wbinvd", "Writes back and empties all processor caches", "Zapisuje do pamięci i opróżnia całą pamięć podręczną")
    put("_wbnoinvd", "Writes modified cache lines back to memory", "Zapisuje do pamięci zmienione linie pamięci podręcznej")
    put("_serialize", "Waits until all earlier instructions are finished", "Czeka, aż zakończą się wszystkie wcześniejsze instrukcje")
    put("_rdpkru", "Reads the protection key rights", "Czyta prawa kluczy ochrony pamięci")
    put("_wrpkru", "Writes the protection key rights", "Zapisuje prawa kluczy ochrony pamięci")
    put("_tpause", "Waits in a low-power state until a given time", "Czeka w stanie oszczędzania energii do podanej chwili")
    put("_umonitor", "Sets an address for UMWAIT to watch", "Wskazuje adres, który ma obserwować UMWAIT")
    put("_umwait", "Waits for a write to the watched address or a time limit", "Czeka na zapis pod obserwowany adres albo na upływ czasu")
    put("_mm_monitorx", "Sets an address for MWAITX to watch", "Wskazuje adres, który ma obserwować MWAITX")
    put("_mm_mwaitx", "Waits for a write to the watched address or a time limit", "Czeka na zapis pod obserwowany adres albo na upływ czasu")
    put("_mm_clzero", "Zeroes a whole cache line", "Zeruje całą linię pamięci podręcznej")
    put("_movdir64b", "Copies 64 bytes straight to memory, bypassing the cache", "Kopiuje 64 bajty prosto do pamięci, z pominięciem pamięci podręcznej")
    put("_directstoreu_u32 _directstoreu_u64", "Writes a number straight to memory, bypassing the cache", "Zapisuje liczbę prosto do pamięci, z pominięciem pamięci podręcznej")
    put("_encls", "Calls an SGX enclave management function (ENCLS)", "Wywołuje funkcję zarządzania enklawą SGX (ENCLS)")
    put("_enclu", "Calls an SGX enclave function from a program (ENCLU)", "Wywołuje funkcję enklawy SGX z programu (ENCLU)")
    put("_enclv", "Calls an SGX function for virtual machine monitors (ENCLV)", "Wywołuje funkcję SGX dla nadzorcy maszyn wirtualnych (ENCLV)")
    put("_clui", "Turns user-level interrupts off", "Wyłącza przerwania na poziomie programu")
    put("_stui", "Turns user-level interrupts on", "Włącza przerwania na poziomie programu")
    put("_testui", "Tells whether user-level interrupts are on", "Mówi, czy przerwania na poziomie programu są włączone")
    put("_senduipi", "Sends a user-level interrupt to another processor", "Wysyła przerwanie na poziomie programu do innego procesora")
    put("_ptwrite32 _ptwrite64", "Writes a value into the processor trace", "Zapisuje wartość w śladzie wykonania procesora")
    for op, en, pl in (("add", "Adds to", "Dodaje do"), ("and", "ANDs into", "Wykonuje AND na"), ("or", "ORs into", "Wykonuje OR na"), ("xor", "XORs into", "Wykonuje XOR na")):
        put("_a%s_i32 _a%s_i64" % (op, op), "%s a number in memory atomically, with weak ordering" % en, "%s liczbie w pamięci atomowo, ze słabą kolejnością" % pl)
    put("_cmpccxadd_epi32 _cmpccxadd_epi64", "Atomically compares a number in memory and, if the condition holds, adds to it", "Atomowo porównuje liczbę w pamięci i, gdy warunek jest spełniony, dodaje do niej")
    put("cmpxchg16b", "Atomic compare-and-swap of 16 bytes", "Atomowe porównaj i zamień na 16 bajtach")

    tiles = {
        "_tile_zero": ("Zeroes a tile (AMX matrix register)", "Zeruje kafel (rejestr macierzowy AMX)"),
        "_tile_loadd": ("Reads the rows of a tile from memory", "Czyta wiersze kafla z pamięci"),
        "_tile_stored": ("Writes the rows of a tile to memory", "Zapisuje wiersze kafla w pamięci"),
        "_tile_stream_loadd": ("Reads a tile from memory with a hint not to cache it", "Czyta kafel z pamięci ze wskazówką, by go nie trzymać w pamięci podręcznej"),
        "_tile_loadconfig": ("Sets the shapes of the tiles", "Ustawia kształty kafli"),
        "_tile_storeconfig": ("Saves the tile configuration to memory", "Zapisuje konfigurację kafli w pamięci"),
        "_tile_release": ("Gives back the tile registers", "Zwalnia rejestry kafli"),
        "_tile_dpbssd": ("Matrix multiply-add of int8 × int8 tiles into an int32 tile", "Mnożenie macierzy int8 × int8 z dodaniem do kafla int32"),
        "_tile_dpbsud": ("Matrix multiply-add of int8 × uint8 tiles into an int32 tile", "Mnożenie macierzy int8 × uint8 z dodaniem do kafla int32"),
        "_tile_dpbusd": ("Matrix multiply-add of uint8 × int8 tiles into an int32 tile", "Mnożenie macierzy uint8 × int8 z dodaniem do kafla int32"),
        "_tile_dpbuud": ("Matrix multiply-add of uint8 × uint8 tiles into an int32 tile", "Mnożenie macierzy uint8 × uint8 z dodaniem do kafla int32"),
        "_tile_dpbf16ps": ("Matrix multiply-add of bf16 tiles into a float tile", "Mnożenie macierzy bf16 z dodaniem do kafla float"),
        "_tile_dpfp16ps": ("Matrix multiply-add of fp16 tiles into a float tile", "Mnożenie macierzy fp16 z dodaniem do kafla float"),
        "_tile_cmmimfp16ps": ("Matrix multiply-add of complex fp16 tiles, imaginary part", "Mnożenie macierzy zespolonych fp16 z dodaniem, część urojona"),
        "_tile_cmmrlfp16ps": ("Matrix multiply-add of complex fp16 tiles, real part", "Mnożenie macierzy zespolonych fp16 z dodaniem, część rzeczywista"),
    }
    x.update(tiles)
    for n, v in tiles.items():
        x["_" + n] = v
    for n in ("_ktest", "_kortest"):
        for b in ("8", "16", "32", "64"):
            put("%s_mask%s_u8" % (n, b), "Tests two %s-bit masks: returns the zero flag and stores the carry flag" % b,
                "Testuje dwie maski %s-bitowe: zwraca flagę zera, a flagę przeniesienia zapisuje" % b)
    put("__llwpcb", "Starts lightweight profiling with a given control block (LWP)", "Włącza lekkie profilowanie z podanym blokiem sterującym (LWP)")
    put("__slwpcb", "Returns the address of the profiling control block (LWP)", "Zwraca adres bloku sterującego profilowaniem (LWP)")
    put("__lwpins32 __lwpins64", "Inserts an event record into the profile (LWP)", "Dodaje rekord zdarzenia do profilu (LWP)")
    put("__lwpval32 __lwpval64", "Records a value in the profile (LWP)", "Zapisuje wartość w profilu (LWP)")
    put("_cldemote", "Hint to move a cache line to a farther cache", "Wskazówka, by przenieść linię do dalszej pamięci podręcznej")
    for n in ("encls", "enclu", "enclv"):
        x["_%s_u32" % n] = x["_" + n]
    put("_enqcmd", "Sends a 64-byte command to a device queue", "Wysyła 64-bajtowe polecenie do kolejki urządzenia")
    put("_enqcmds", "Sends a 64-byte command to a device queue, from the operating system", "Wysyła 64-bajtowe polecenie do kolejki urządzenia z poziomu systemu")
    put("_hreset", "Resets selected prediction history of the processor", "Zeruje wybraną historię przewidywań procesora")
    put("_invpcid", "Drops address translation cache entries of a process", "Usuwa wpisy pamięci tłumaczeń adresów dla procesu")
    put("_lrotl", "Rotates an unsigned long left", "Obraca liczbę unsigned long w lewo")
    put("_lrotr", "Rotates an unsigned long right", "Obraca liczbę unsigned long w prawo")
    put("_m_prefetch", "Hint to fetch data into the cache early", "Wskazówka, by wcześniej pobrać dane do pamięci podręcznej")
    put("_m_prefetchw", "Hint to fetch data that will be written", "Wskazówka, by pobrać dane, które będą zapisywane")
    put("_m_prefetchit0 _m_prefetchit1", "Hint to fetch program code into the cache early", "Wskazówka, by wcześniej pobrać kod programu do pamięci podręcznej")
    put("_m_prefetchrs", "Hint to fetch data that several cores will read", "Wskazówka, by pobrać dane, które będzie czytać wiele rdzeni")
    for b in ("8", "16", "32", "64"):
        put("_movrs_i%s" % b, "Reads a %s-bit value, with a hint that several cores read it" % b, "Czyta wartość %s-bitową ze wskazówką, że czyta ją wiele rdzeni" % b)
    put("_pconfig_u32", "Configures a platform feature (PCONFIG)", "Konfiguruje funkcję platformy (PCONFIG)")
    x["_rdpid_u32"], x["_rdpkru_u32"] = x["_rdpid"], x["_rdpkru"]
    put("_get_ssp _rdsspd _rdsspd_i32 _rdsspq _rdsspq_i64", "Reads the shadow stack pointer", "Czyta wskaźnik stosu cieni (shadow stack)")
    put("_inc_ssp _incsspd _incsspq", "Moves the shadow stack pointer forward", "Przesuwa wskaźnik stosu cieni")
    put("_rstorssp", "Switches back to a saved shadow stack", "Wraca do zapisanego stosu cieni")
    put("_saveprevssp", "Saves the pointer of the previous shadow stack", "Zapisuje wskaźnik poprzedniego stosu cieni")
    put("_setssbsy", "Marks the shadow stack as busy", "Oznacza stos cieni jako zajęty")
    put("_clrssbsy", "Clears the busy mark of a shadow stack", "Zdejmuje znacznik zajętości stosu cieni")
    put("_wrssd _wrssq", "Writes a value to the shadow stack", "Zapisuje wartość na stosie cieni")
    put("_wrussd _wrussq", "Writes a value to a program's shadow stack, from the operating system", "Zapisuje z poziomu systemu wartość na stosie cieni programu")
    put("_urdmsr", "Reads a model-specific register from a program", "Czyta z programu rejestr specyficzny dla modelu (MSR)")
    put("_uwrmsr", "Writes a model-specific register from a program", "Zapisuje z programu rejestr specyficzny dla modelu (MSR)")
    put("_xsusldtrk", "Suspends tracking of reads inside a transaction", "Wstrzymuje śledzenie odczytów w transakcji")
    put("_xresldtrk", "Resumes tracking of reads inside a transaction", "Wznawia śledzenie odczytów w transakcji")
    return x


EXACT = _exact()


def describe(name):
    """(English, Polish) or None."""
    if name in EXACT:
        return EXACT[name]
    if name.startswith("_m_") and name[3:] in _M:
        return describe(_M[name[3:]])
    return vector(name)


# ---- categories, in the words and order of Intel's Intrinsics Guide ---------------------------
CATEGORIES = {
    "app": ("Application-Targeted", "Dla konkretnych zastosowań"), "arith": ("Arithmetic", "Arytmetyka"),
    "bits": ("Bit Manipulation", "Operacje na bitach"), "cast": ("Cast", "Rzutowanie"), "cmp": ("Compare", "Porównania"),
    "cvt": ("Convert", "Konwersje"), "crypto": ("Cryptography", "Kryptografia"),
    "elem": ("Elementary Math Functions", "Funkcje elementarne"), "general": ("General Support", "Funkcje ogólne"),
    "load": ("Load", "Odczyt z pamięci"), "logic": ("Logical", "Logiczne"), "mask": ("Mask", "Maski"),
    "misc": ("Miscellaneous", "Różne"), "move": ("Move", "Przenoszenie"), "os": ("OS-Targeted", "Dla systemu operacyjnego"),
    "random": ("Random", "Liczby losowe"), "set": ("Set", "Ustawianie wartości"), "shift": ("Shift", "Przesunięcia"),
    "special": ("Special Math Functions", "Specjalne funkcje matematyczne"), "store": ("Store", "Zapis do pamięci"),
    "string": ("String Compare", "Porównywanie tekstu"), "swizzle": ("Swizzle", "Przestawianie elementów"),
}

# the first rule that matches the name (without width and mask prefix) decides
CATEGORY_RULES = [
    ("string", r"^cmp[ei]str"),
    ("crypto", r"aes|sha(1|256|512)|^sm[34]|clmul|gf2p8|encodekey|loadiwkey"),
    ("random", r"rdrand|rdseed"),
    ("mask", r"^_k|^_cvtmask|^_cvtu(32|64)_mask|^_load_mask|^_store_mask|^k(and|andn|or|xor|xnor|not|mov|ortest|unpack)|int2mask|mask2int|^movm_|^movepi(8|16|32|64)($|_mask)"),
    ("cast", r"^cast|^zext|^_cast"),
    ("os", r"xsave|xrstor|fxsave|fxrstor|xgetbv|xsetbv|fsbase|gsbase|pkru|invpcid|wbinvd|wbnoinvd|_encl|ssp|ssbsy|^_wrss|^_wruss|enqcmd|msr|rdpmc|lwp|hreset|pconfig|clui|stui|testui|senduipi"),
    ("general", r"_tile_zero|csr|^_MM_(GET|SET)_|fence|pause|clflush|clwb|cldemote|prefetch|cpuid|rdtsc|rdpid|rdpru|readeflags|writeeflags|aperf|mperf|zeroall|zeroupper|^empty$|^_m_empty|serialize|monitor|mwait|umonitor|umwait|tpause|^_x(begin|end|abort|test|susldtrk|resldtrk)|ptwrite|clzero|^_?_tile_(release|loadconfig|storeconfig)"),
    ("app", r"crc32|cmpccxadd|^_a(add|and|or|xor)_"),
    ("load", r"^load|lddqu|^stream_load|gather|^expandloadu|^maskload|^_loadbe|movrs|^_?_tile_(stream_)?load|^bcstne|^broadcast_(ss|sd|ps|pd)$|^cvtne[eo]"),
    ("store", r"^store|^stream|^compressstoreu|scatter|^maskstore|maskmove|_storeu_|^_storebe|movdir|directstore|^_?_tile_stored"),
    ("cvt", r"^cvt|^_cvt|^_m_(from|to)_"),
    ("cmp", r"cmp|comi|^com(eq|neq|lt|le|gt|ge|true|false)?_|^test|fpclass|2intersect|^conflict"),
    ("bits", r"lzcnt|popcnt|tzcnt|bextr|_bls|_blc|_bls|t1mskc|tzmsk|bzhi|pdep|pext|bit_scan|bsf|bsr|bswap|bittest|multishift|bitshuffle|andn_u|^_pop|extracti?_si64|inserti?_si64|^_mm_tzcnt"),
    ("shift", r"sll|srl|sra|shl|shr|^sha_|rol|ror|rot"),
    ("logic", r"^cmov_|^(and|andnot|or|xor|ternarylogic)_|^_m_p(and|andn|or|xor)$"),
    ("set", r"^setr?(1|4)?(_|$)|^set_?p[sd]1|^setzero|^undefined"),
    ("elem", r"^(sqrt|rsqrt|rsqrt14|rcp|rcp14)_"),
    ("special", r"^(floor|ceil|round|roundscale|reduce|getexp|getmant|fixupimm|range|scalef|frcz)_(?!(add|mul|min|max|and|or)_)"),
    ("arith", r"^(add|adds|sub|subs|mul|div|abs|min|max|avg|sign|hadd|hadds|hsub|hsubs|addsub|madd|maddubs|maddsub|msub|msubadd|fmadd|fmsub|fnmadd|fnmsub|fmaddsub|fmsubadd|nmacc|nmsub|macc\w*|maccd|maccsd|maddd|maddsd|haddw|haddd|haddq|hsubw|hsubd|hsubq|mulhi|mulhrs|mullo|mullox|madd52(lo|hi)|sad|dbsad|mpsadbw|dp|dp[bw]\w+|reduce_(add|mul|min|max)|f?c?mul|fc?madd|conj)(_|$)|^_(addcarry|addcarryx|subborrow|mulx)_|^_?_tile_(dp|cmm)"),
    ("logic", r"^reduce_(and|or)_"),
    ("move", r"^mov(e|pi64|epi64)?_|^move"),
    ("swizzle", r"shuffle|unpack|permut|^perm_|blend|insert|extract|broadcast|alignr|compress|expand|movehdup|moveldup|movedup|movehl|movelh|bsll|bsrl"),
]


def category(name):
    """The key of CATEGORIES for a function."""
    if name.startswith("_m_") and name[3:] in _M:
        return category(_M[name[3:]])
    body = re.sub(r"^_mm(256|512)?_(maskz_|mask3_|mask2_|mask_|mmask_)?", "", name)
    for key, rule in CATEGORY_RULES:
        if re.search(rule, body):
            return key
    return "misc"
